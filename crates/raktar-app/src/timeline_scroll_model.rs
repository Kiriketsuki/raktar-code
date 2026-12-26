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
    known_sum_bit: Vec<f64>,
    known_count_bit: Vec<u32>,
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
        self.known_sum_bit.clear();
        self.known_count_bit.clear();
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
        let (sum_bit, count_bit) = build_bits(&slots);
        self.ids = next_ids;
        self.slots = slots;
        self.known = next_known;
        self.known_sum_bit = sum_bit;
        self.known_count_bit = count_bit;
        self.known_sum = known_sum;
        self.known_count = known_count;
    }

    /// Records the measured height of a drawn row. Returns true when the table changed.
    pub fn record_height(&mut self, index: usize, height: f32) -> bool {
        if !height.is_finite() || height < 0.0 {
            return false;
        }
        let (Some(slot), Some(id)) = (self.slots.get_mut(index), self.ids.get(index)) else {
            return false;
        };
        if let Some(old) = *slot {
            if (old - height).abs() <= ROW_HEIGHT_CHANGE_EPSILON {
                return false;
            }
            let delta = f64::from(height) - f64::from(old);
            self.known_sum += delta;
            bit_add(
                &mut self.known_sum_bit,
                &mut self.known_count_bit,
                index,
                delta,
                0,
            );
        } else {
            let delta = f64::from(height);
            self.known_sum += delta;
            self.known_count = self.known_count.saturating_add(1);
            bit_add(
                &mut self.known_sum_bit,
                &mut self.known_count_bit,
                index,
                delta,
                1,
            );
        }
        *slot = Some(height);
        self.known.insert(id.clone(), height);
        true
    }

    pub fn average_height(&self) -> f32 {
        if self.known_count > 0 && self.known_sum > 0.0 {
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
        let (known_above, known_count_above) =
            bit_sum(&self.known_sum_bit, &self.known_count_bit, clamped_top);
        let unknown_above = clamped_top.saturating_sub(known_count_above as usize);
        let mut above = known_above + unknown_above as f64 * f64::from(avg);
        if clamped_top < self.slots.len() {
            let offset = sanitize_non_negative(top_offset_px);
            let real_h = top_measured_height
                .filter(|h| h.is_finite() && *h > 0.0)
                .or_else(|| self.known_height(clamped_top).filter(|h| *h > 0.0))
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

impl PendingPersonScroll {
    /// Schedules only the post-layout top-distance check while dragging.
    pub const fn observe_top_only() -> Self {
        Self {
            decide_follow: false,
            stop_follow_now: false,
            check_older_history: false,
        }
    }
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
        PersonScrollKind::MovedDown => PendingPersonScroll {
            decide_follow: true,
            stop_follow_now: false,
            check_older_history: false,
        },
        // Dragging to the track end has distance 0 by definition, so follow is decided at once.
        PersonScrollKind::AtEnd => PendingPersonScroll {
            decide_follow: false,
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
        let target = self.target_for_thumb_top(next_top, moved_down, live_table);
        Some((target, moved_down))
    }

    fn target_for_thumb_top(
        &mut self,
        thumb_top: f32,
        moved_down: bool,
        live_table: &RowHeightTable,
    ) -> TimelineDragTarget {
        if !moved_down && thumb_top <= TIMELINE_DRAG_END_EPSILON {
            return TimelineDragTarget::Start;
        }
        if moved_down && self.travel > 0.0 && thumb_top >= self.travel - TIMELINE_DRAG_END_EPSILON {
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
        let row_start = self.prefix.get(row).copied().unwrap_or(0.0);
        let row_end = self
            .prefix
            .get(row.saturating_add(1))
            .copied()
            .unwrap_or(row_start);
        let frozen_h = (row_end - row_start).max(1.0);
        let part = ((y - row_start) / frozen_h).clamp(0.0, 1.0);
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

fn bit_add(sum_bit: &mut [f64], count_bit: &mut [u32], index: usize, sum: f64, count: u32) {
    let mut i = index.saturating_add(1);
    while let Some(s) = sum_bit.get_mut(i) {
        *s += sum;
        if let Some(c) = count_bit.get_mut(i) {
            *c = c.saturating_add(count);
        }
        i = i.saturating_add(i.isolate_lowest_one());
    }
}

fn bit_sum(sum_bit: &[f64], count_bit: &[u32], count: usize) -> (f64, u32) {
    let (mut sum, mut seen) = (0.0_f64, 0_u32);
    let mut i = count.min(sum_bit.len().saturating_sub(1));
    while i > 0 {
        sum += sum_bit.get(i).copied().unwrap_or(0.0);
        seen = seen.saturating_add(count_bit.get(i).copied().unwrap_or(0));
        i &= i.saturating_sub(1);
    }
    (sum, seen)
}

fn build_bits(slots: &[Option<f32>]) -> (Vec<f64>, Vec<u32>) {
    let size = slots.len().saturating_add(1);
    let (mut sum_bit, mut count_bit) = (vec![0.0_f64; size], vec![0_u32; size]);
    for (idx, slot) in slots.iter().enumerate() {
        if let Some(value) = *slot
            && let (Some(s), Some(c)) = (sum_bit.get_mut(idx + 1), count_bit.get_mut(idx + 1))
        {
            *s += f64::from(value);
            *c = c.saturating_add(1);
        }
    }
    for i in 1..=slots.len() {
        let parent = i.saturating_add(i.isolate_lowest_one());
        let (s, c) = (
            sum_bit.get(i).copied().unwrap_or(0.0),
            count_bit.get(i).copied().unwrap_or(0),
        );
        if let Some(ps) = sum_bit.get_mut(parent) {
            *ps += s;
        }
        if let Some(pc) = count_bit.get_mut(parent) {
            *pc = pc.saturating_add(c);
        }
    }
    (sum_bit, count_bit)
}

#[cfg(test)]
#[path = "timeline_scroll_model_tests.rs"]
mod tests;
