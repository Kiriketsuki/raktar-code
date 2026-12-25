//! Pure row-based timeline scroll bar place, bracketed drag loop and follow rules.

use crate::scroll_bar_model::{self, ScrollThumb};

/// Minimum pointer delta in logical pixels before a drag step runs.
pub const TIMELINE_DRAG_POINTER_EPSILON: f32 = 0.001;
/// Minimum thumb delta in logical pixels before a drag emits a target.
pub const TIMELINE_DRAG_OFFSET_EPSILON: f32 = 0.01;
/// Distance from a track end in logical pixels that snaps to start or end.
pub const TIMELINE_DRAG_END_EPSILON: f32 = 0.5;
/// Pixel tolerance used to detect exact top or bottom alignment.
pub const ROW_END_PIXEL_EPSILON: f32 = 0.5;
/// Maximum post-layout correction steps for one pointer move during drag.
pub const TIMELINE_DRAG_MAX_SETTLE_STEPS: u8 = 16;
/// Minimum view pixel change before stopping drag settling early.
pub const TIMELINE_DRAG_MIN_VIEW_MOVE_PX: f32 = 1.0;

const MIN_VISIBLE_SHARE: f32 = 1e-4;
const PLACE_EPSILON: f32 = 1e-4;
const FRACTION_DENOM_EPSILON: f32 = 1e-6;

/// Row-based view place computed purely from top edge t, bottom edge b and count N.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewPlace {
    pub part_height: f32,
    pub row_count: usize,
    pub top: f32,
    pub bottom: f32,
    pub fraction: f32,
    pub visible_share: f32,
    pub content_height: f32,
    pub offset: f32,
    pub scrollable: bool,
}

impl ViewPlace {
    pub fn hidden(part_height: f32, row_count: usize) -> Self {
        let part = sanitize_non_negative(part_height);
        Self {
            part_height: part,
            row_count,
            top: 0.0,
            bottom: row_count as f32,
            fraction: 0.0,
            visible_share: 1.0,
            content_height: part,
            offset: 0.0,
            scrollable: false,
        }
    }

    pub fn scrollable_rows(self) -> f32 {
        (self.row_count as f32 - (self.bottom - self.top)).max(0.0)
    }
}

/// Computes thumb fraction above / (above + below) and length (b - t) / N.
pub fn view_place_from_edges(
    part_height: f32,
    row_count: usize,
    top_pos: f32,
    bottom_pos: f32,
) -> ViewPlace {
    let part = sanitize_non_negative(part_height);
    if part <= 0.0 || row_count == 0 {
        return ViewPlace::hidden(part, row_count);
    }
    let all_rows = row_count as f32;
    let t = sanitize_non_negative(top_pos).clamp(0.0, all_rows);
    let b = sanitize_non_negative(bottom_pos).clamp(t, all_rows);
    let above = t;
    let below = (all_rows - b).max(0.0);
    let outside = above + below;
    if outside <= PLACE_EPSILON {
        return ViewPlace::hidden(part, row_count);
    }
    let fraction = (above / outside).clamp(0.0, 1.0);
    let visible_share = ((b - t) / all_rows).clamp(MIN_VISIBLE_SHARE, 1.0);
    let content_height = part / visible_share;
    let max_offset = (content_height - part).max(0.0);
    ViewPlace {
        part_height: part,
        row_count,
        top: t,
        bottom: b,
        fraction,
        visible_share,
        content_height,
        offset: fraction * max_offset,
        scrollable: true,
    }
}

/// Resolves t and b from measured item bounds, scanning backward when top_index >= row_count.
pub fn view_place_from_bounds(
    part_height: f32,
    vp_top: f32,
    vp_bottom: f32,
    row_count: usize,
    top_index: usize,
    mut bounds_at: impl FnMut(usize) -> Option<(f32, f32)>,
) -> ViewPlace {
    let part = sanitize_non_negative(part_height);
    if part <= 0.0 || row_count == 0 {
        return ViewPlace::hidden(part, row_count);
    }
    let (earliest, latest) = if top_index >= row_count {
        scan_visible_backward(vp_top, row_count, &mut bounds_at)
    } else {
        scan_visible_forward(vp_bottom, row_count, top_index, &mut bounds_at)
    };
    let (Some(first), Some(last)) = (earliest, latest) else {
        return fallback_unpainted_place(part, row_count, top_index);
    };
    let t = top_edge_position(first, vp_top);
    let b = bottom_edge_position(last, vp_bottom, row_count);
    view_place_from_edges(part, row_count, t, b)
}

fn scan_visible_backward(
    vp_top: f32,
    row_count: usize,
    bounds_at: &mut impl FnMut(usize) -> Option<(f32, f32)>,
) -> (Option<(usize, f32, f32)>, Option<(usize, f32, f32)>) {
    let mut earliest = None;
    let mut latest = None;
    for ix in (0..row_count).rev() {
        let Some((row_top, row_bottom)) = bounds_at(ix) else {
            break;
        };
        if row_bottom <= vp_top && row_bottom > row_top {
            break;
        }
        if latest.is_none() {
            latest = Some((ix, row_top, row_bottom));
        }
        earliest = Some((ix, row_top, row_bottom));
    }
    (earliest, latest)
}

fn scan_visible_forward(
    vp_bottom: f32,
    row_count: usize,
    top_index: usize,
    bounds_at: &mut impl FnMut(usize) -> Option<(f32, f32)>,
) -> (Option<(usize, f32, f32)>, Option<(usize, f32, f32)>) {
    let mut earliest = None;
    let mut latest = None;
    for ix in top_index..row_count {
        let Some((row_top, row_bottom)) = bounds_at(ix) else {
            break;
        };
        if row_top >= vp_bottom && row_bottom > row_top {
            break;
        }
        if earliest.is_none() {
            earliest = Some((ix, row_top, row_bottom));
        }
        latest = Some((ix, row_top, row_bottom));
    }
    (earliest, latest)
}

fn fallback_unpainted_place(part_height: f32, row_count: usize, top_index: usize) -> ViewPlace {
    if top_index >= row_count {
        view_place_from_edges(
            part_height,
            row_count,
            row_count.saturating_sub(1) as f32,
            row_count as f32,
        )
    } else {
        view_place_from_edges(
            part_height,
            row_count,
            top_index as f32,
            top_index.saturating_add(1).min(row_count) as f32,
        )
    }
}

fn top_edge_position((ix, row_top, row_bottom): (usize, f32, f32), vp_top: f32) -> f32 {
    if ix == 0 && vp_top <= row_top + ROW_END_PIXEL_EPSILON {
        return 0.0;
    }
    let height = row_bottom - row_top;
    if height > 0.0 {
        ix as f32 + ((vp_top - row_top) / height).clamp(0.0, 1.0)
    } else {
        ix as f32
    }
}

fn bottom_edge_position(
    (ix, row_top, row_bottom): (usize, f32, f32),
    vp_bottom: f32,
    row_count: usize,
) -> f32 {
    if ix + 1 == row_count && row_bottom <= vp_bottom + ROW_END_PIXEL_EPSILON {
        return row_count as f32;
    }
    let height = row_bottom - row_top;
    if height > 0.0 {
        ix as f32 + ((vp_bottom - row_top) / height).clamp(0.0, 1.0)
    } else {
        (ix + 1) as f32
    }
}

fn sanitize_non_negative(value: f32) -> f32 {
    if value.is_finite() {
        value.max(0.0)
    } else {
        0.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TimelineDragTarget {
    /// Upper end of the drag start content.
    StartOfDrag { prepended_entries: usize },
    /// Lower end that reaches the live end.
    End,
    /// Target row index and fractional offset within that row in [0, 1).
    Row { item_ix: usize, row_fraction: f32 },
}

/// Reason for a scroll update initiated by key or scroll bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PersonScrollKind {
    MovedUp,
    MovedDown,
    AtTop,
    AtEnd,
    JumpToEnd,
    GoToStart,
}

/// Follow update produced from a non-wheel person scroll action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimelineFollowUpdate {
    JumpToEnd,
    StopFollow,
    DeferAfterLayout,
}

/// Maps a non-wheel person scroll action into its follow rule.
pub const fn follow_update_for_scroll(
    kind: PersonScrollKind,
    was_released_at_end: bool,
) -> TimelineFollowUpdate {
    match kind {
        PersonScrollKind::JumpToEnd | PersonScrollKind::AtEnd => TimelineFollowUpdate::JumpToEnd,
        PersonScrollKind::MovedUp if was_released_at_end => TimelineFollowUpdate::DeferAfterLayout,
        PersonScrollKind::MovedUp | PersonScrollKind::AtTop | PersonScrollKind::GoToStart => {
            TimelineFollowUpdate::StopFollow
        }
        PersonScrollKind::MovedDown => TimelineFollowUpdate::DeferAfterLayout,
    }
}

/// Reports whether a person scroll may load older history.
pub const fn should_auto_load_older(kind: PersonScrollKind) -> bool {
    !matches!(
        kind,
        PersonScrollKind::JumpToEnd | PersonScrollKind::AtEnd | PersonScrollKind::GoToStart
    )
}

/// Maps a drag target and move direction to a scroll kind.
pub const fn drag_target_scroll_kind(
    target: TimelineDragTarget,
    moved_down: bool,
) -> PersonScrollKind {
    match target {
        TimelineDragTarget::StartOfDrag { .. } => PersonScrollKind::AtTop,
        TimelineDragTarget::End => PersonScrollKind::AtEnd,
        TimelineDragTarget::Row { .. } => {
            if moved_down {
                PersonScrollKind::MovedDown
            } else {
                PersonScrollKind::MovedUp
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct DragBracket {
    lo: f32,
    hi: f32,
    steps: u8,
    moved_down: bool,
}

/// Closed-loop drag state that keeps thumb size locked and brackets real view place.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimelineDragModel {
    part_height: f32,
    thumb_height: f32,
    travel: f32,
    grab: f32,
    thumb_top: f32,
    wanted_fraction: f32,
    last_pointer_y: f32,
    prepended_entries: usize,
    upper_rearm_needed: bool,
    settle: Option<DragBracket>,
}

impl TimelineDragModel {
    pub fn begin_thumb_grab(place: ViewPlace, pointer_y: f32) -> Option<Self> {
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
        Some(Self {
            part_height: place.part_height,
            thumb_height: thumb.height,
            travel,
            grab,
            thumb_top: thumb.top,
            wanted_fraction: place.fraction,
            last_pointer_y: pointer_y,
            prepended_entries: 0,
            upper_rearm_needed: false,
            settle: None,
        })
    }

    pub fn move_pointer(
        &mut self,
        pointer_y: f32,
        place: ViewPlace,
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
        self.wanted_fraction = if self.travel > 0.0 {
            (next_top / self.travel).clamp(0.0, 1.0)
        } else {
            0.0
        };
        if next_top <= TIMELINE_DRAG_END_EPSILON {
            self.settle = None;
            return Some((
                TimelineDragTarget::StartOfDrag {
                    prepended_entries: self.prepended_entries,
                },
                moved_down,
            ));
        }
        if self.travel > 0.0 && next_top >= self.travel - TIMELINE_DRAG_END_EPSILON {
            self.settle = None;
            return Some((TimelineDragTarget::End, moved_down));
        }
        self.settle = Some(DragBracket {
            lo: 0.0,
            hi: place.row_count as f32,
            steps: 0,
            moved_down,
        });
        self.advance_bracket(place, false)
    }

    pub fn step_after_layout(
        &mut self,
        place: ViewPlace,
        view_moved_less_than_one_px: bool,
    ) -> Option<(TimelineDragTarget, bool)> {
        self.advance_bracket(place, view_moved_less_than_one_px)
    }

    fn advance_bracket(
        &mut self,
        place: ViewPlace,
        stopped_moving: bool,
    ) -> Option<(TimelineDragTarget, bool)> {
        let mut bracket = self.settle?;
        if stopped_moving || bracket.steps >= TIMELINE_DRAG_MAX_SETTLE_STEPS || place.row_count == 0
        {
            self.settle = None;
            return None;
        }
        let track_eps = if self.travel > 0.0 {
            1.0 / self.travel
        } else {
            1.0
        };
        let w = self.wanted_fraction;
        let f = place.fraction;
        if (f - w).abs() <= track_eps {
            self.settle = None;
            return None;
        }
        let n = place.row_count as f32;
        if f < w {
            bracket.lo = bracket.lo.max(place.top);
        } else {
            bracket.hi = bracket.hi.min(place.top);
        }
        let mut next_t = if w > f {
            let denom = (1.0 - f).max(FRACTION_DENOM_EPSILON);
            place.top + (w - f) / denom * (n - place.bottom).max(0.0)
        } else {
            let denom = f.max(FRACTION_DENOM_EPSILON);
            place.top * w / denom
        };
        if bracket.steps % 2 == 1 || !(next_t > bracket.lo && next_t < bracket.hi) {
            next_t = (bracket.lo + bracket.hi) * 0.5;
        }
        let clamped_t = next_t.clamp(0.0, n);
        bracket.steps = bracket.steps.saturating_add(1);
        self.settle = (bracket.steps < TIMELINE_DRAG_MAX_SETTLE_STEPS).then_some(bracket);
        let floor = clamped_t.floor();
        let target = if floor as usize >= place.row_count {
            TimelineDragTarget::End
        } else {
            TimelineDragTarget::Row {
                item_ix: floor as usize,
                row_fraction: (clamped_t - floor).clamp(0.0, 1.0),
            }
        };
        Some((target, bracket.moved_down))
    }

    pub const fn thumb(self) -> ScrollThumb {
        ScrollThumb {
            top: self.thumb_top,
            height: self.thumb_height,
        }
    }

    pub const fn part_height(self) -> f32 {
        self.part_height
    }

    pub const fn is_settling(self) -> bool {
        self.settle.is_some()
    }

    pub const fn is_at_start(self) -> bool {
        self.thumb_top <= TIMELINE_DRAG_END_EPSILON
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

    pub fn note_prepended(&mut self, added_entries: usize) {
        self.prepended_entries = self.prepended_entries.saturating_add(added_entries);
        if added_entries > 0 {
            self.settle = None;
        }
    }

    pub const fn prepended_entries(self) -> usize {
        self.prepended_entries
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::SCROLL_THUMB_MIN_HEIGHT;

    const PART: f32 = 500.0;
    const SIM_PART: f32 = 500.0;

    fn prefix_sums(heights: &[f32]) -> Vec<f32> {
        let mut p = Vec::with_capacity(heights.len() + 1);
        p.push(0.0);
        for &h in heights {
            p.push(p.last().copied().unwrap_or(0.0) + h);
        }
        p
    }

    fn sim_pos(prefix: &[f32], y: f32) -> f32 {
        let n = prefix.len() - 1;
        if y <= 0.0 {
            return 0.0;
        }
        let total = prefix[n];
        if y >= total {
            return n as f32;
        }
        let ix = prefix.partition_point(|&v| v <= y).saturating_sub(1);
        let h = prefix[ix + 1] - prefix[ix];
        ix as f32 + if h > 0.0 { (y - prefix[ix]) / h } else { 0.0 }
    }

    fn sim_place(prefix: &[f32], y: f32) -> ViewPlace {
        let n = prefix.len() - 1;
        let max_y = (prefix[n] - SIM_PART).max(0.0);
        let y = y.clamp(0.0, max_y);
        let t = sim_pos(prefix, y);
        let b = sim_pos(prefix, y + SIM_PART);
        view_place_from_edges(SIM_PART, n, t, b)
    }

    fn sim_apply(prefix: &[f32], target: TimelineDragTarget) -> f32 {
        let n = prefix.len() - 1;
        let max_y = (prefix[n] - SIM_PART).max(0.0);
        match target {
            TimelineDragTarget::StartOfDrag { prepended_entries } => {
                prefix[prepended_entries.min(n)].min(max_y)
            }
            TimelineDragTarget::End => max_y,
            TimelineDragTarget::Row {
                item_ix,
                row_fraction,
            } => {
                let ix = item_ix.min(n.saturating_sub(1));
                let y = prefix[ix] + row_fraction * (prefix[ix + 1] - prefix[ix]);
                y.clamp(0.0, max_y)
            }
        }
    }

    fn sim_drag_to(prefix: &[f32], start_y: f32, wanted_w: f32) -> (f32, u8) {
        let start_place = sim_place(prefix, start_y);
        let thumb = scroll_bar_model::thumb(
            start_place.part_height,
            start_place.content_height,
            start_place.offset,
        )
        .expect("thumb");
        let grab_y = thumb.top + thumb.height / 2.0;
        let mut drag = TimelineDragModel::begin_thumb_grab(start_place, grab_y).expect("grab");
        let travel = (SIM_PART - thumb.height).max(0.0);
        let pointer_y = wanted_w.clamp(0.0, 1.0) * travel + thumb.height / 2.0;
        let mut y = start_y;
        let Some((target, _)) = drag.move_pointer(pointer_y, start_place) else {
            return (y, 0);
        };
        let mut next_y = sim_apply(prefix, target);
        let mut steps = 1_u8;
        let mut moved_small = (next_y - y).abs() < TIMELINE_DRAG_MIN_VIEW_MOVE_PX;
        y = next_y;
        while drag.is_settling() {
            let place = sim_place(prefix, y);
            let Some((step_target, _)) = drag.step_after_layout(place, moved_small) else {
                break;
            };
            next_y = sim_apply(prefix, step_target);
            moved_small = (next_y - y).abs() < TIMELINE_DRAG_MIN_VIEW_MOVE_PX;
            y = next_y;
            steps = steps.saturating_add(1);
            assert!(
                steps <= TIMELINE_DRAG_MAX_SETTLE_STEPS,
                "exceeded max settle steps at w={wanted_w}, y={y}"
            );
        }
        (y, steps)
    }

    #[test]
    fn view_place_handles_fit_rows_single_tall_row_backward_scan_and_zero_last_row() {
        let two_fit = [(0.0, 60.0), (60.0, 120.0)];
        for top_ix in [0, 2] {
            let place =
                view_place_from_bounds(PART, 0.0, PART, 2, top_ix, |ix| two_fit.get(ix).copied());
            assert!(!place.scrollable, "top_ix={top_ix}");
            assert!(
                scroll_bar_model::thumb(place.part_height, place.content_height, place.offset)
                    .is_none()
            );
        }

        let one_giant = [(-9_500.0, PART)];
        for top_ix in [0, 1] {
            let place =
                view_place_from_bounds(PART, 0.0, PART, 1, top_ix, |ix| one_giant.get(ix).copied());
            assert!(place.scrollable, "top_ix={top_ix}");
            assert!((place.top - 0.95).abs() < 1e-4);
            assert_eq!(place.bottom, 1.0);
            assert_eq!(place.fraction, 1.0);
        }

        let zero_last = [(0.0, PART), (PART, PART)];
        let place = view_place_from_bounds(PART, 0.0, PART, 2, 0, |ix| zero_last.get(ix).copied());
        assert!(!place.scrollable);

        let start = view_place_from_edges(PART, 240, 0.0, 7.8);
        assert_eq!(start.fraction, 0.0);
        let end = view_place_from_edges(PART, 240, 232.2, 240.0);
        assert_eq!(end.fraction, 1.0);
        let thumb_end = scroll_bar_model::thumb(end.part_height, end.content_height, end.offset)
            .expect("thumb at end");
        assert!(thumb_end.height >= SCROLL_THUMB_MIN_HEIGHT);
        assert!((thumb_end.top + thumb_end.height - PART).abs() < 0.01);
    }

    #[test]
    fn bracketed_drag_settles_reaches_rows_and_stays_monotonic_across_variable_lists() {
        let mut nine_short_one_giant = vec![50.0; 9];
        nine_short_one_giant.push(10_000.0);

        let mut twenty_tiny_ten_tall = vec![25.0; 20];
        twenty_tiny_ten_tall.extend(vec![400.0; 10]);

        let choices = [30.0_f32, 60.0, 120.0, 400.0, 3_000.0];
        let mut seed = 1_u64;
        let ten_k_mixed: Vec<f32> = (0..10_000)
            .map(|_| {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                choices[((seed >> 33) as usize) % choices.len()]
            })
            .collect();

        let targets = [0.0_f32, 0.25, 0.5, 0.75, 0.99, 1.0];
        for (name, heights) in [
            ("9x50+1x10000", nine_short_one_giant.as_slice()),
            ("20x25+10x400", twenty_tiny_ten_tall.as_slice()),
            ("10000-mixed", ten_k_mixed.as_slice()),
        ] {
            let prefix = prefix_sums(heights);
            let max_y = (prefix[heights.len()] - SIM_PART).max(0.0);
            for start_y in [0.0, max_y / 3.0, max_y] {
                let mut prev_y = -1.0_f32;
                for w in targets {
                    let (y, steps) = sim_drag_to(&prefix, start_y, w);
                    assert!(
                        steps <= TIMELINE_DRAG_MAX_SETTLE_STEPS,
                        "{name} start={start_y} w={w}: steps={steps}"
                    );
                    assert!(
                        y >= prev_y - 1.0,
                        "{name} start={start_y} w={w} regressed: prev={prev_y}, y={y}"
                    );
                    prev_y = y;
                }
            }
            if heights.len() <= 30 {
                let mut reached = vec![false; heights.len()];
                for step in 0..=440 {
                    let (y, steps) = sim_drag_to(&prefix, 0.0, step as f32 / 440.0);
                    assert!(steps <= TIMELINE_DRAG_MAX_SETTLE_STEPS);
                    let first = sim_pos(&prefix, y).floor() as usize;
                    let last = (sim_pos(&prefix, y + SIM_PART).ceil() as usize).min(heights.len());
                    for flag in &mut reached[first..last] {
                        *flag = true;
                    }
                }
                assert!(
                    reached.iter().all(|&seen| seen),
                    "{name}: unreachable rows in sweep"
                );
            }
        }
    }

    #[test]
    fn upper_auto_load_rearms_only_after_leaving_band() {
        let place = view_place_from_edges(PART, 40, 20.0, 28.0);
        let thumb = scroll_bar_model::thumb(place.part_height, place.content_height, place.offset)
            .expect("thumb");
        let mut drag = TimelineDragModel::begin_thumb_grab(place, thumb.top + thumb.height / 2.0)
            .expect("grab");
        assert!(drag.should_auto_load_at(10.0, 96.0));
        assert!(!drag.should_auto_load_at(40.0, 96.0));
        assert!(!drag.should_auto_load_at(120.0, 96.0));
        assert!(drag.should_auto_load_at(0.0, 96.0));
        assert!(!drag.should_auto_load_at(f32::INFINITY, 96.0));
        assert!(drag.should_auto_load_at(0.0, 96.0));
    }

    #[test]
    fn follow_update_rules_match_spec() {
        assert_eq!(
            follow_update_for_scroll(PersonScrollKind::JumpToEnd, false),
            TimelineFollowUpdate::JumpToEnd
        );
        assert_eq!(
            follow_update_for_scroll(PersonScrollKind::AtEnd, true),
            TimelineFollowUpdate::JumpToEnd
        );
        assert_eq!(
            follow_update_for_scroll(PersonScrollKind::MovedUp, false),
            TimelineFollowUpdate::StopFollow
        );
        assert_eq!(
            follow_update_for_scroll(PersonScrollKind::MovedUp, true),
            TimelineFollowUpdate::DeferAfterLayout
        );
        assert_eq!(
            follow_update_for_scroll(PersonScrollKind::MovedDown, false),
            TimelineFollowUpdate::DeferAfterLayout
        );
    }
}
