//! Pure row-based timeline scroll bar geometry, drag mapping and key step rules.

use crate::scroll_bar_model::{self, ScrollBarDrag, ScrollThumb};

/// Minimum pointer delta in logical pixels before a drag step runs.
pub const TIMELINE_DRAG_POINTER_EPSILON: f32 = 0.001;
/// Minimum offset delta in logical pixels before a drag emits a target.
pub const TIMELINE_DRAG_OFFSET_EPSILON: f32 = 0.01;
/// Distance from a drag boundary that snaps to top or end.
pub const TIMELINE_DRAG_END_EPSILON: f32 = 0.5;
/// Pixel tolerance used to detect exact top or bottom alignment.
pub const ROW_END_PIXEL_EPSILON: f32 = 0.5;
/// Lower bound on visible row share so very tall single rows stay finite.
const MIN_VISIBLE_SHARE: f32 = 1e-4;
/// Minimum above + below row span before showing the scroll bar.
const PLACE_EPSILON: f32 = 1e-4;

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
pub const fn follow_update_for_scroll(kind: PersonScrollKind) -> TimelineFollowUpdate {
    match kind {
        PersonScrollKind::JumpToEnd | PersonScrollKind::AtEnd => TimelineFollowUpdate::JumpToEnd,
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

fn clamp_offset(offset: f32, max: f32) -> f32 {
    if offset.is_nan() || offset <= 0.0 {
        0.0
    } else if offset >= max {
        max
    } else {
        offset
    }
}

fn target_for_offset(
    offset: f32,
    start_max: f32,
    start_scrollable_rows: f32,
    prepended_entries: usize,
) -> TimelineDragTarget {
    if offset <= TIMELINE_DRAG_END_EPSILON {
        return TimelineDragTarget::StartOfDrag { prepended_entries };
    }
    if start_max > 0.0 && offset >= start_max - TIMELINE_DRAG_END_EPSILON {
        return TimelineDragTarget::End;
    }
    let fraction = if start_max > 0.0 {
        (offset / start_max).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let row_pos = (prepended_entries as f32 + fraction * start_scrollable_rows).max(0.0);
    let floor = row_pos.floor();
    TimelineDragTarget::Row {
        item_ix: floor as usize,
        row_fraction: (row_pos - floor).clamp(0.0, 1.0),
    }
}

/// Drag state that keeps thumb geometry locked to drag start and maps to row positions.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimelineDragModel {
    drag: ScrollBarDrag,
    start_max: f32,
    start_scrollable_rows: f32,
    current_offset: f32,
    last_pointer_y: f32,
    prepended_entries: usize,
    upper_rearm_needed: bool,
}

impl TimelineDragModel {
    pub fn begin_thumb_grab(place: ViewPlace, pointer_y: f32) -> Option<Self> {
        let drag = ScrollBarDrag::grab(
            place.part_height,
            place.content_height,
            place.offset,
            pointer_y,
        )?;
        let start_max = (place.content_height - place.part_height).max(0.0);
        Some(Self {
            drag,
            start_max,
            start_scrollable_rows: place.scrollable_rows(),
            current_offset: clamp_offset(place.offset, start_max),
            last_pointer_y: pointer_y,
            prepended_entries: 0,
            upper_rearm_needed: false,
        })
    }

    pub fn begin_track_press(
        place: ViewPlace,
        pointer_y: f32,
    ) -> Option<(Self, TimelineDragTarget)> {
        let offset = scroll_bar_model::offset_for_track_press(
            place.part_height,
            place.content_height,
            pointer_y,
        )?;
        let drag = ScrollBarDrag::after_track_press(
            place.part_height,
            place.content_height,
            offset,
            pointer_y,
        )?;
        let start_max = (place.content_height - place.part_height).max(0.0);
        let current_offset = clamp_offset(offset, start_max);
        let state = Self {
            drag,
            start_max,
            start_scrollable_rows: place.scrollable_rows(),
            current_offset,
            last_pointer_y: pointer_y,
            prepended_entries: 0,
            upper_rearm_needed: false,
        };
        let target = target_for_offset(current_offset, start_max, state.start_scrollable_rows, 0);
        Some((state, target))
    }

    pub fn move_pointer(&mut self, pointer_y: f32) -> Option<(TimelineDragTarget, bool)> {
        if !pointer_y.is_finite() {
            return None;
        }
        if (pointer_y - self.last_pointer_y).abs() <= TIMELINE_DRAG_POINTER_EPSILON {
            return None;
        }
        self.last_pointer_y = pointer_y;
        let next_offset = self.drag.offset_for_pointer(pointer_y);
        if (next_offset - self.current_offset).abs() <= TIMELINE_DRAG_OFFSET_EPSILON {
            return None;
        }
        let moved_down = next_offset > self.current_offset;
        self.current_offset = next_offset;
        let target = target_for_offset(
            self.current_offset,
            self.start_max,
            self.start_scrollable_rows,
            self.prepended_entries,
        );
        Some((target, moved_down))
    }

    pub fn thumb(self) -> ScrollThumb {
        self.drag.thumb_at(self.current_offset)
    }

    pub const fn part_height(self) -> f32 {
        self.drag.part_height()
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
    }

    pub const fn current_offset(self) -> f32 {
        self.current_offset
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
    fn view_place_handles_three_rows_with_twenty_screen_middle_row() {
        let top = view_place_from_edges(PART, 3, 0.0, 1.044);
        let mid_early = view_place_from_edges(PART, 3, 1.20, 1.25);
        let mid_late = view_place_from_edges(PART, 3, 1.80, 1.85);
        let end = view_place_from_edges(PART, 3, 1.956, 3.0);
        assert_eq!(top.fraction, 0.0);
        assert!(mid_early.fraction > top.fraction);
        assert!(mid_late.fraction > mid_early.fraction);
        assert!(end.fraction > mid_late.fraction);
        assert_eq!(end.fraction, 1.0);
    }

    #[test]
    fn drag_keeps_thumb_under_pointer_and_shifts_rows_on_prepend() {
        let place = view_place_from_edges(PART, 10_000, 9_993.0, 10_000.0);
        let thumb = scroll_bar_model::thumb(place.part_height, place.content_height, place.offset)
            .expect("thumb");
        let mut drag = TimelineDragModel::begin_thumb_grab(place, thumb.top + thumb.height / 2.0)
            .expect("grab");
        let (mid_target, moved_down) = drag.move_pointer(PART / 2.0).expect("move middle");
        assert!(!moved_down);
        match mid_target {
            TimelineDragTarget::Row { item_ix, .. } => {
                assert!((4_500..=5_500).contains(&item_ix), "item_ix={item_ix}");
            }
            other => panic!("expected row target, got {other:?}"),
        }
        let thumb_mid = drag.thumb();

        drag.note_prepended(25);
        assert_eq!(drag.thumb(), thumb_mid);
        let (top_target, _) = drag.move_pointer(0.0).expect("move top");
        assert_eq!(
            top_target,
            TimelineDragTarget::StartOfDrag {
                prepended_entries: 25
            }
        );
        let (end_target, moved_down_end) = drag.move_pointer(PART).expect("move end");
        assert!(moved_down_end);
        assert_eq!(end_target, TimelineDragTarget::End);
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
            follow_update_for_scroll(PersonScrollKind::JumpToEnd),
            TimelineFollowUpdate::JumpToEnd
        );
        assert_eq!(
            follow_update_for_scroll(PersonScrollKind::AtEnd),
            TimelineFollowUpdate::JumpToEnd
        );
        for kind in [
            PersonScrollKind::MovedUp,
            PersonScrollKind::AtTop,
            PersonScrollKind::GoToStart,
        ] {
            assert_eq!(
                follow_update_for_scroll(kind),
                TimelineFollowUpdate::StopFollow
            );
        }
        assert_eq!(
            follow_update_for_scroll(PersonScrollKind::MovedDown),
            TimelineFollowUpdate::DeferAfterLayout
        );
    }
}
