//! Pure remembered row height table, single-step timeline drag and follow rules.

use std::collections::HashMap;

use crate::scroll_bar_model::{self, ScrollThumb};
use crate::theme::TIMELINE_ROW_HEIGHT_HINT;

/// Minimum pointer delta in logical pixels before a drag step runs.
pub const TIMELINE_DRAG_POINTER_EPSILON: f32 = 0.001;
/// Minimum thumb delta in logical pixels before a drag emits a target.
pub const TIMELINE_DRAG_OFFSET_EPSILON: f32 = 0.01;
/// Distance from a track end in logical pixels that snaps to start or end.
pub const TIMELINE_DRAG_END_EPSILON: f32 = 0.5;
/// Pixel tolerance used to detect exact top or bottom alignment.
pub const ROW_END_PIXEL_EPSILON: f32 = 0.5;
/// Minimum height change in logical pixels treated as a meaningful update.
pub const ROW_HEIGHT_CHANGE_EPSILON: f32 = 0.5;

const PLACE_EPSILON: f32 = 0.5;
const FRACTION_DENOM_EPSILON: f32 = 1e-6;

fn sanitize_non_negative(value: f32) -> f32 {
    if value.is_finite() {
        value.max(0.0)
    } else {
        0.0
    }
}

/// Bar geometry computed purely from remembered row heights and average estimates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BarPlace {
    pub part_height: f32,
    pub content_height: f32,
    pub offset: f32,
    pub y: f32,
    pub total: f32,
    pub fraction: f32,
}

impl BarPlace {
    pub fn hidden(part_height: f32) -> Self {
        let part = sanitize_non_negative(part_height);
        Self {
            part_height: part,
            content_height: part,
            offset: 0.0,
            y: 0.0,
            total: 0.0,
            fraction: 0.0,
        }
    }
}

/// Remembers measured heights by stable row id and estimates unseen rows by average.
#[derive(Debug, Clone, Default)]
pub struct RowHeightTable {
    ids: Vec<String>,
    slots: Vec<Option<f32>>,
    known: HashMap<String, f32>,
    known_sum: f64,
    known_count: usize,
}

impl RowHeightTable {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn clear(&mut self) {
        self.ids.clear();
        self.slots.clear();
        self.known.clear();
        self.known_sum = 0.0;
        self.known_count = 0;
    }

    pub fn len(&self) -> usize {
        self.ids.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    /// Replaces the ordered list of row ids while keeping remembered heights for surviving ids.
    pub fn sync_ids(&mut self, next_ids: Vec<String>) {
        let mut next_known = HashMap::with_capacity(self.known.len().min(next_ids.len()));
        let mut slots = Vec::with_capacity(next_ids.len());
        let mut known_sum = 0.0_f64;
        let mut known_count = 0_usize;
        for id in &next_ids {
            let height = self.known.get(id).copied();
            if let Some(value) = height {
                next_known.insert(id.clone(), value);
                known_sum += f64::from(value);
                known_count = known_count.saturating_add(1);
            }
            slots.push(height);
        }
        self.ids = next_ids;
        self.slots = slots;
        self.known = next_known;
        self.known_sum = known_sum;
        self.known_count = known_count;
    }

    /// Records the measured height of a drawn row. Returns true when the table changed.
    pub fn record_height(&mut self, index: usize, height: f32) -> bool {
        if !height.is_finite() || height <= 0.0 || index >= self.ids.len() {
            return false;
        }
        let previous = self.slots[index];
        if let Some(old) = previous {
            if (old - height).abs() <= ROW_HEIGHT_CHANGE_EPSILON {
                return false;
            }
            self.known_sum += f64::from(height) - f64::from(old);
        } else {
            self.known_sum += f64::from(height);
            self.known_count = self.known_count.saturating_add(1);
        }
        self.slots[index] = Some(height);
        self.known.insert(self.ids[index].clone(), height);
        true
    }

    pub fn average_height(&self) -> f32 {
        if self.known_count > 0 {
            (self.known_sum / self.known_count as f64) as f32
        } else {
            TIMELINE_ROW_HEIGHT_HINT
        }
    }

    pub fn known_height(&self, index: usize) -> Option<f32> {
        self.slots.get(index).copied().flatten()
    }

    pub fn effective_height(&self, index: usize) -> f32 {
        self.known_height(index)
            .unwrap_or_else(|| self.average_height())
    }

    pub fn total_height(&self) -> f32 {
        let unknown = self.ids.len().saturating_sub(self.known_count);
        (self.known_sum + unknown as f64 * f64::from(self.average_height())) as f32
    }

    pub fn prefix_sums(&self) -> Vec<f32> {
        let avg = self.average_height();
        let mut prefix = Vec::with_capacity(self.slots.len().saturating_add(1));
        let mut acc = 0.0_f64;
        prefix.push(0.0);
        for slot in &self.slots {
            acc += f64::from(slot.unwrap_or(avg));
            prefix.push(acc as f32);
        }
        prefix
    }

    pub fn y_at(
        &self,
        top_index: usize,
        top_offset_px: f32,
        top_measured_height: Option<f32>,
    ) -> f32 {
        let avg = self.average_height();
        let clamped_top = top_index.min(self.slots.len());
        let mut above = 0.0_f64;
        for slot in &self.slots[..clamped_top] {
            above += f64::from(slot.unwrap_or(avg));
        }
        if clamped_top < self.slots.len() {
            let offset = sanitize_non_negative(top_offset_px);
            let real_h = top_measured_height
                .filter(|h| h.is_finite() && *h > 0.0)
                .or_else(|| self.known_height(clamped_top))
                .unwrap_or(avg);
            let eff_h = self.effective_height(clamped_top);
            let part = (offset / real_h).clamp(0.0, 1.0);
            above += f64::from(part * eff_h);
        }
        above as f32
    }

    pub fn bar_place(
        &self,
        part_height: f32,
        top_index: usize,
        top_offset_px: f32,
        top_measured_height: Option<f32>,
        last_ends_in_view: bool,
    ) -> BarPlace {
        let part = sanitize_non_negative(part_height);
        if part <= 0.0 || self.ids.is_empty() {
            return BarPlace::hidden(part);
        }
        let sum_all = self.total_height();
        let total = (sum_all - part).max(0.0);
        if total <= PLACE_EPSILON {
            return BarPlace::hidden(part);
        }
        let offset = sanitize_non_negative(top_offset_px);
        let at_start = top_index == 0 && offset <= ROW_END_PIXEL_EPSILON;
        let at_end = top_index >= self.ids.len() || last_ends_in_view;
        let y = if at_start {
            0.0
        } else if at_end {
            total
        } else {
            self.y_at(top_index, offset, top_measured_height)
                .clamp(0.0, total)
        };
        let fraction = if at_start {
            0.0
        } else if at_end {
            1.0
        } else {
            (y / total).clamp(0.0, 1.0)
        };
        BarPlace {
            part_height: part,
            content_height: sum_all,
            offset: fraction * total,
            y,
            total,
            fraction,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TimelineDragTarget {
    Start,
    End,
    Offset { item_ix: usize, offset_in_item: f32 },
}

/// Reason for a non-wheel scroll action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PersonScrollKind {
    MovedUp,
    MovedDown,
    AtTop,
    AtEnd,
    JumpToEnd,
    GoToStart,
}

/// Maps a drag target and move direction to a scroll kind.
pub const fn drag_target_scroll_kind(
    target: TimelineDragTarget,
    moved_down: bool,
) -> PersonScrollKind {
    match target {
        TimelineDragTarget::Start => PersonScrollKind::AtTop,
        TimelineDragTarget::End => PersonScrollKind::AtEnd,
        TimelineDragTarget::Offset { .. } => {
            if moved_down {
                PersonScrollKind::MovedDown
            } else {
                PersonScrollKind::MovedUp
            }
        }
    }
}

/// Follow and history checks that wait until after layout for a person scroll.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PendingPersonScroll {
    pub decide_follow: bool,
    pub stop_follow_now: bool,
    pub check_older_history: bool,
}

/// Maps a non-wheel person scroll kind into its post-layout decision flags.
pub const fn pending_scroll_for_kind(
    kind: PersonScrollKind,
    is_following: bool,
) -> PendingPersonScroll {
    match kind {
        PersonScrollKind::JumpToEnd => PendingPersonScroll {
            decide_follow: false,
            stop_follow_now: false,
            check_older_history: false,
        },
        PersonScrollKind::GoToStart => PendingPersonScroll {
            decide_follow: false,
            stop_follow_now: true,
            check_older_history: false,
        },
        PersonScrollKind::MovedUp | PersonScrollKind::AtTop => PendingPersonScroll {
            decide_follow: !is_following,
            stop_follow_now: is_following,
            check_older_history: true,
        },
        PersonScrollKind::MovedDown | PersonScrollKind::AtEnd => PendingPersonScroll {
            decide_follow: true,
            stop_follow_now: false,
            check_older_history: false,
        },
    }
}

/// Drag state holding a frozen height table snapshot for monotonic single-step mapping.
#[derive(Debug, Clone)]
pub struct TimelineDragModel {
    part_height: f32,
    thumb_height: f32,
    travel: f32,
    grab: f32,
    thumb_top: f32,
    last_pointer_y: f32,
    prefix: Vec<f32>,
    total: f32,
    y0: f32,
    w0: f32,
    pending_correction: Option<(usize, f32)>,
    upper_rearm_needed: bool,
}

impl TimelineDragModel {
    pub fn begin_thumb_grab(
        table: &RowHeightTable,
        place: BarPlace,
        pointer_y: f32,
    ) -> Option<Self> {
        let thumb = scroll_bar_model::thumb(place.part_height, place.content_height, place.offset)?;
        if !pointer_y.is_finite() {
            return None;
        }
        let clamped_y = pointer_y.clamp(0.0, place.part_height);
        if !thumb.contains(clamped_y) {
            return None;
        }
        let travel = (place.part_height - thumb.height).max(0.0);
        let grab = (clamped_y - thumb.top).clamp(0.0, thumb.height);
        let prefix = table.prefix_sums();
        let total = (prefix.last().copied().unwrap_or(0.0) - place.part_height).max(0.0);
        let w0 = if travel > 0.0 {
            (thumb.top / travel).clamp(0.0, 1.0)
        } else {
            0.0
        };
        Some(Self {
            part_height: place.part_height,
            thumb_height: thumb.height,
            travel,
            grab,
            thumb_top: thumb.top,
            last_pointer_y: pointer_y,
            prefix,
            total,
            y0: place.y.clamp(0.0, total),
            w0,
            pending_correction: None,
            upper_rearm_needed: false,
        })
    }

    pub fn move_pointer(
        &mut self,
        pointer_y: f32,
        live_table: &RowHeightTable,
    ) -> Option<(TimelineDragTarget, bool)> {
        if !pointer_y.is_finite() {
            return None;
        }
        if (pointer_y - self.last_pointer_y).abs() <= TIMELINE_DRAG_POINTER_EPSILON {
            return None;
        }
        self.last_pointer_y = pointer_y;
        let clamped_y = pointer_y.clamp(0.0, self.part_height);
        let next_top = (clamped_y - self.grab).clamp(0.0, self.travel);
        if (next_top - self.thumb_top).abs() <= TIMELINE_DRAG_OFFSET_EPSILON {
            return None;
        }
        let moved_down = next_top > self.thumb_top;
        self.thumb_top = next_top;
        self.pending_correction = None;
        let target = self.target_for_thumb_top(next_top, live_table);
        Some((target, moved_down))
    }

    fn target_for_thumb_top(
        &mut self,
        thumb_top: f32,
        live_table: &RowHeightTable,
    ) -> TimelineDragTarget {
        if thumb_top <= TIMELINE_DRAG_END_EPSILON {
            return TimelineDragTarget::Start;
        }
        if self.travel > 0.0 && thumb_top >= self.travel - TIMELINE_DRAG_END_EPSILON {
            return TimelineDragTarget::End;
        }
        let n = self.prefix.len().saturating_sub(1);
        if n == 0 || self.total <= 0.0 {
            return TimelineDragTarget::Start;
        }
        let w = if self.travel > 0.0 {
            (thumb_top / self.travel).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let y = self.y_for_fraction(w);
        let row = self
            .prefix
            .partition_point(|&value| value <= y)
            .saturating_sub(1)
            .min(n.saturating_sub(1));
        let frozen_h = (self.prefix[row + 1] - self.prefix[row]).max(1.0);
        let part = ((y - self.prefix[row]) / frozen_h).clamp(0.0, 1.0);
        let offset_in_item = match live_table.known_height(row) {
            Some(real_h) => part * real_h,
            None => {
                self.pending_correction = Some((row, part));
                part * frozen_h
            }
        };
        TimelineDragTarget::Offset {
            item_ix: row,
            offset_in_item,
        }
    }

    fn y_for_fraction(&self, w: f32) -> f32 {
        let raw = if w > self.w0 {
            let denom = (1.0 - self.w0).max(FRACTION_DENOM_EPSILON);
            self.y0 + (w - self.w0) / denom * (self.total - self.y0).max(0.0)
        } else if w < self.w0 {
            let denom = self.w0.max(FRACTION_DENOM_EPSILON);
            self.y0 * (w / denom)
        } else {
            self.y0
        };
        raw.clamp(0.0, self.total)
    }

    /// Consumes the one-time correction for a row that had no remembered height on drag move.
    pub fn take_pending_correction(&mut self) -> Option<(usize, f32)> {
        self.pending_correction.take()
    }

    pub fn clear_pending_correction(&mut self) {
        self.pending_correction = None;
    }

    /// Rebuilds the drag table and anchors y0 and w0 to the current place without moving the view.
    pub fn reanchor(&mut self, table: &RowHeightTable, place_now: BarPlace) {
        self.prefix = table.prefix_sums();
        self.total = (self.prefix.last().copied().unwrap_or(0.0) - self.part_height).max(0.0);
        self.y0 = place_now.y.clamp(0.0, self.total);
        self.w0 = if self.travel > 0.0 {
            (self.thumb_top / self.travel).clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.pending_correction = None;
    }

    pub const fn thumb(&self) -> ScrollThumb {
        ScrollThumb {
            top: self.thumb_top,
            height: self.thumb_height,
        }
    }

    pub const fn part_height(&self) -> f32 {
        self.part_height
    }

    /// Observes post-layout distance from top to re-arm upper-band auto-loading.
    pub fn observe_top_distance(&mut self, distance_from_top: f32, band: f32) {
        if !distance_from_top.is_nan() && band.is_finite() && band > 0.0 && distance_from_top > band
        {
            self.upper_rearm_needed = false;
        }
    }

    /// Allows one older history load per entry into the upper load band.
    pub fn should_auto_load_at(&mut self, distance_from_top: f32, band: f32) -> bool {
        if distance_from_top.is_nan() || !band.is_finite() || band <= 0.0 {
            return false;
        }
        if distance_from_top > band {
            self.upper_rearm_needed = false;
            return false;
        }
        if self.upper_rearm_needed {
            return false;
        }
        self.upper_rearm_needed = true;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::SCROLL_THUMB_MIN_HEIGHT;

    const PART: f32 = 500.0;
    const OVERDRAW: f32 = 48.0;
    const TRACK_STEPS: usize = 440;

    struct SimList {
        heights: Vec<f32>,
        prefix: Vec<f32>,
        table: RowHeightTable,
        y: f32,
    }

    impl SimList {
        fn new(heights: Vec<f32>) -> Self {
            let mut prefix = Vec::with_capacity(heights.len() + 1);
            prefix.push(0.0);
            for &h in &heights {
                prefix.push(prefix.last().copied().unwrap_or(0.0) + h);
            }
            let mut table = RowHeightTable::new();
            table.sync_ids((0..heights.len()).map(|i| format!("r{i}")).collect());
            let mut sim = Self {
                heights,
                prefix,
                table,
                y: 0.0,
            };
            sim.see();
            sim
        }

        fn max_y(&self) -> f32 {
            (self.prefix[self.heights.len()] - PART).max(0.0)
        }

        fn see(&mut self) {
            let start = self
                .prefix
                .partition_point(|&v| v <= (self.y - OVERDRAW).max(0.0))
                .saturating_sub(1);
            let mut i = start;
            while i < self.heights.len() && self.prefix[i] < self.y + PART + OVERDRAW {
                self.table.record_height(i, self.heights[i]);
                i += 1;
            }
        }

        fn go(&mut self, next_y: f32) {
            self.y = next_y.clamp(0.0, self.max_y());
            self.see();
        }

        fn place(&self) -> BarPlace {
            let n = self.heights.len();
            let top_ix = self
                .prefix
                .partition_point(|&v| v <= self.y)
                .saturating_sub(1)
                .min(n.saturating_sub(1));
            let offset = (self.y - self.prefix[top_ix]).max(0.0);
            let at_end = self.y >= self.max_y() - ROW_END_PIXEL_EPSILON;
            self.table
                .bar_place(PART, top_ix, offset, Some(self.heights[top_ix]), at_end)
        }

        fn apply(&mut self, target: TimelineDragTarget, drag: &mut TimelineDragModel) {
            match target {
                TimelineDragTarget::Start => self.go(0.0),
                TimelineDragTarget::End => self.go(self.max_y()),
                TimelineDragTarget::Offset {
                    item_ix,
                    offset_in_item,
                } => {
                    let ix = item_ix.min(self.heights.len().saturating_sub(1));
                    self.go(self.prefix[ix] + offset_in_item.min(self.heights[ix]));
                    if let Some((row, part)) = drag.take_pending_correction()
                        && let Some(real_h) = self.table.known_height(row)
                    {
                        self.go(self.prefix[row] + (part * real_h).min(self.heights[row]));
                    }
                }
            }
        }
    }

    fn mixed_heights(count: usize, choices: &[f32]) -> Vec<f32> {
        let mut seed = 1_u64;
        (0..count)
            .map(|_| {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                choices[((seed >> 33) as usize) % choices.len()]
            })
            .collect()
    }

    fn sweep_drag(heights: Vec<f32>, from_end: bool) -> (f32, usize) {
        let mut sim = SimList::new(heights);
        if from_end {
            sim.go(sim.max_y());
        }
        let start_place = sim.place();
        let thumb = scroll_bar_model::thumb(
            start_place.part_height,
            start_place.content_height,
            start_place.offset,
        )
        .expect("thumb");
        let grab_y = thumb.top + thumb.height / 2.0;
        let travel = (PART - thumb.height).max(0.0);
        let mut drag =
            TimelineDragModel::begin_thumb_grab(&sim.table, start_place, grab_y).expect("grab");
        let mut prev_y = sim.y;
        let mut max_back = 0.0_f32;
        let mut seen = vec![false; sim.heights.len()];
        let dir = if from_end { -1.0 } else { 1.0 };
        for step in 0..=TRACK_STEPS {
            let frac = if from_end {
                (TRACK_STEPS - step) as f32 / TRACK_STEPS as f32
            } else {
                step as f32 / TRACK_STEPS as f32
            };
            let pointer_y = frac * travel + thumb.height / 2.0;
            if let Some((target, _)) = drag.move_pointer(pointer_y, &sim.table) {
                sim.apply(target, &mut drag);
            }
            let delta = (sim.y - prev_y) * dir;
            if delta < 0.0 {
                max_back = max_back.max(-delta);
            }
            prev_y = sim.y;
            let first = sim
                .prefix
                .partition_point(|&v| v <= sim.y)
                .saturating_sub(1);
            let mut ix = first;
            while ix < sim.heights.len() && sim.prefix[ix] < sim.y + PART {
                seen[ix] = true;
                ix += 1;
            }
        }
        let seen_count = seen.into_iter().filter(|&v| v).count();
        (max_back, seen_count)
    }

    #[test]
    fn table_remembers_prunes_hides_fit_rows_and_shows_single_giant_row() {
        let mut table = RowHeightTable::new();
        table.sync_ids(vec!["a".into(), "b".into()]);
        table.record_height(0, 60.0);
        table.record_height(1, 60.0);
        let fit = table.bar_place(PART, 0, 0.0, Some(60.0), true);
        assert_eq!(fit.total, 0.0);
        assert!(scroll_bar_model::thumb(fit.part_height, fit.content_height, fit.offset).is_none());

        table.sync_ids(vec!["giant".into()]);
        table.record_height(0, 10_000.0);
        let giant_end = table.bar_place(PART, 1, 0.0, None, true);
        assert_eq!(giant_end.fraction, 1.0);
        let thumb = scroll_bar_model::thumb(
            giant_end.part_height,
            giant_end.content_height,
            giant_end.offset,
        )
        .expect("giant thumb");
        assert!(thumb.height >= SCROLL_THUMB_MIN_HEIGHT);
        assert!((thumb.top + thumb.height - PART).abs() < 0.01);
    }

    #[test]
    fn sim4_lists_drag_monotonically_and_reach_rows() {
        let mut nine_short_giant = vec![50.0; 9];
        nine_short_giant.push(10_000.0);
        let mut giant_nine_short = vec![10_000.0];
        giant_nine_short.extend(vec![50.0; 9]);
        let mut twenty_ten = vec![25.0; 20];
        twenty_ten.extend(vec![400.0; 10]);
        let mut hundred_giant = mixed_heights(100, &[30.0, 60.0, 400.0]);
        hundred_giant.push(10_000.0);
        hundred_giant.extend(mixed_heights(100, &[30.0, 60.0, 400.0]));

        let cases: [(&str, Vec<f32>, bool); 8] = [
            ("240 even", vec![50.0; 240], true),
            ("9x50+1x10000", nine_short_giant, true),
            ("10000+9x50", giant_nine_short, true),
            ("20x25+10x400", twenty_ten, true),
            ("3 rows 1 giant", vec![60.0, 10_000.0, 60.0], true),
            ("2 giants", vec![10_000.0, 10_000.0], true),
            ("100+giant+100", hundred_giant, true),
            (
                "10k mixed",
                mixed_heights(10_000, &[30.0, 60.0, 120.0, 400.0]),
                false,
            ),
        ];
        for (name, heights, check_all_seen) in cases {
            let count = heights.len();
            for from_end in [false, true] {
                let (max_back, seen) = sweep_drag(heights.clone(), from_end);
                assert!(
                    max_back <= PART * 2.0,
                    "{name} from_end={from_end}: large backward jump {max_back}"
                );
                if check_all_seen {
                    assert!(
                        seen * 10 >= count * 9,
                        "{name} from_end={from_end}: saw {seen}/{count}"
                    );
                }
            }
        }
    }

    #[test]
    fn reanchor_and_pageup_share_match_table_estimates() {
        let mut sim = SimList::new(vec![50.0; 240]);
        sim.go(sim.max_y());
        let f0 = sim.place().fraction;
        sim.go(sim.y - 450.0);
        let f1 = sim.place().fraction;
        let moved_track = (f0 - f1) * TRACK_STEPS as f32;
        let true_track = 450.0 / sim.max_y() * TRACK_STEPS as f32;
        assert!((moved_track - true_track).abs() <= 1.0);

        let place = sim.place();
        let thumb = scroll_bar_model::thumb(place.part_height, place.content_height, place.offset)
            .expect("thumb");
        let mut drag =
            TimelineDragModel::begin_thumb_grab(&sim.table, place, thumb.top + thumb.height / 2.0)
                .expect("grab");
        let thumb_before = drag.thumb();
        sim.table
            .sync_ids((0..260).map(|i| format!("r{i}")).collect());
        drag.reanchor(&sim.table, sim.place());
        assert_eq!(drag.thumb(), thumb_before);
    }

    #[test]
    fn pending_scroll_flags_match_follow_and_history_rules() {
        assert_eq!(
            pending_scroll_for_kind(PersonScrollKind::MovedUp, true),
            PendingPersonScroll {
                decide_follow: false,
                stop_follow_now: true,
                check_older_history: true,
            }
        );
        assert_eq!(
            pending_scroll_for_kind(PersonScrollKind::MovedUp, false),
            PendingPersonScroll {
                decide_follow: true,
                stop_follow_now: false,
                check_older_history: true,
            }
        );
        assert_eq!(
            pending_scroll_for_kind(PersonScrollKind::AtEnd, false),
            PendingPersonScroll {
                decide_follow: true,
                stop_follow_now: false,
                check_older_history: false,
            }
        );
        assert_eq!(
            pending_scroll_for_kind(PersonScrollKind::MovedDown, false),
            PendingPersonScroll {
                decide_follow: true,
                stop_follow_now: false,
                check_older_history: false,
            }
        );
    }
}
