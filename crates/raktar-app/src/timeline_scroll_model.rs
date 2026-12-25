//! Pure row-based timeline scroll bar geometry, drag mapping and key step rules.

use crate::scroll_bar_model::{self, ScrollBarDrag, ScrollThumb};
use crate::theme::TIMELINE_ROW_HEIGHT_HINT;

/// Minimum pointer delta in logical pixels before a drag step runs.
pub const TIMELINE_DRAG_POINTER_EPSILON: f32 = 0.001;
/// Minimum offset delta in logical pixels before a drag emits a target.
pub const TIMELINE_DRAG_OFFSET_EPSILON: f32 = 0.01;
/// Distance from a drag boundary that snaps to top or end.
pub const TIMELINE_DRAG_END_EPSILON: f32 = 0.5;
/// Pixel tolerance used to detect exact top or bottom alignment.
pub const ROW_END_PIXEL_EPSILON: f32 = 0.5;
/// Lower bound on visible row fraction so very tall single rows stay finite.
const MIN_VISIBLE_ROWS: f32 = 1e-4;
/// Minimum scrollable row span before showing the scroll bar.
const ROW_SCROLL_EPSILON: f32 = 1e-4;

/// Measured visible row slice used to compute row-based scroll metrics.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RowScrollSnapshot {
    pub part_height: f32,
    pub row_count: usize,
    pub top_index: usize,
    pub top_offset_px: f32,
    pub top_row_height_px: f32,
    pub visible_rows: f32,
    pub at_end: bool,
    pub all_rows_visible: bool,
}

/// Row-based scroll metrics mapped into ScrollBarView's homogeneous units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RowScrollGeometry {
    pub part_height: f32,
    pub content_height: f32,
    pub offset: f32,
    pub scrollable_rows: f32,
    pub rows_above: f32,
    pub position: f32,
}

impl RowScrollGeometry {
    fn hidden(part_height: f32) -> Self {
        Self {
            part_height,
            content_height: part_height,
            offset: 0.0,
            scrollable_rows: 0.0,
            rows_above: 0.0,
            position: 0.0,
        }
    }
}

/// Computes thumb position and length purely from row counts and visible bounds.
pub fn row_scroll_geometry(snapshot: RowScrollSnapshot) -> RowScrollGeometry {
    let part = sanitize_non_negative(snapshot.part_height);
    if part <= 0.0 || snapshot.row_count == 0 || snapshot.all_rows_visible {
        return RowScrollGeometry::hidden(part);
    }
    let all_rows = snapshot.row_count as f32;
    let raw_visible = if snapshot.visible_rows.is_finite() && snapshot.visible_rows > 0.0 {
        snapshot.visible_rows
    } else {
        1.0
    };
    let visible_rows = raw_visible.clamp(MIN_VISIBLE_ROWS, all_rows);
    let scrollable_rows = (all_rows - visible_rows).max(0.0);
    if scrollable_rows <= ROW_SCROLL_EPSILON {
        return RowScrollGeometry::hidden(part);
    }
    let top_offset = sanitize_non_negative(snapshot.top_offset_px);
    let top_part = row_fraction_above(
        snapshot.top_index,
        snapshot.row_count,
        top_offset,
        snapshot.top_row_height_px,
    );
    let at_start = snapshot.top_index == 0 && top_offset <= ROW_END_PIXEL_EPSILON;
    let at_end = snapshot.at_end || snapshot.top_index >= snapshot.row_count;
    let rows_above = if at_start {
        0.0
    } else if at_end {
        scrollable_rows
    } else {
        (snapshot.top_index as f32 + top_part).clamp(0.0, scrollable_rows)
    };
    let position = if at_start {
        0.0
    } else if at_end {
        1.0
    } else {
        (rows_above / scrollable_rows).clamp(0.0, 1.0)
    };
    let content_height = part * (all_rows / visible_rows);
    let max_offset = (content_height - part).max(0.0);
    RowScrollGeometry {
        part_height: part,
        content_height,
        offset: position * max_offset,
        scrollable_rows,
        rows_above,
        position,
    }
}

fn sanitize_non_negative(value: f32) -> f32 {
    if value.is_finite() {
        value.max(0.0)
    } else {
        0.0
    }
}

fn row_fraction_above(top_index: usize, row_count: usize, offset_px: f32, row_height: f32) -> f32 {
    if top_index >= row_count || !row_height.is_finite() || row_height <= 0.0 {
        return 0.0;
    }
    (offset_px / row_height).clamp(0.0, 1.0)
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

/// Target produced by a keyboard scroll step.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum KeyScrollTarget {
    Offset { item_ix: usize, offset_in_item: f32 },
    End,
}

/// Computes the average positive height of currently measured visible rows.
pub fn average_row_height(measured_visible: &[(usize, f32)]) -> f32 {
    let mut total = 0.0_f64;
    let mut count = 0_usize;
    for &(_, height) in measured_visible {
        if height.is_finite() && height > 0.0 {
            total += f64::from(height);
            count = count.saturating_add(1);
        }
    }
    if count == 0 {
        TIMELINE_ROW_HEIGHT_HINT
    } else {
        (total / count as f64) as f32
    }
}

/// Steps upward by pixel distance without relying on unmeasured SumTree heights.
pub fn step_scroll_up(
    top_index: usize,
    top_offset_px: f32,
    up_px: f32,
    avg_row_height: f32,
) -> KeyScrollTarget {
    let offset = sanitize_non_negative(top_offset_px);
    let up = sanitize_non_negative(up_px);
    if offset >= up {
        return KeyScrollTarget::Offset {
            item_ix: top_index,
            offset_in_item: (offset - up).max(0.0),
        };
    }
    if top_index == 0 {
        return KeyScrollTarget::Offset {
            item_ix: 0,
            offset_in_item: 0.0,
        };
    }
    let row_h = if avg_row_height.is_finite() && avg_row_height > 0.0 {
        avg_row_height
    } else {
        TIMELINE_ROW_HEIGHT_HINT
    };
    let remaining = up - offset;
    let target = (top_index as f32 - remaining / row_h).max(0.0);
    KeyScrollTarget::Offset {
        item_ix: target.floor() as usize,
        offset_in_item: 0.0,
    }
}

/// Steps downward across measured visible rows, then by average row height.
pub fn step_scroll_down(
    row_count: usize,
    top_index: usize,
    top_offset_px: f32,
    down_px: f32,
    measured_visible: &[(usize, f32)],
    avg_row_height: f32,
) -> KeyScrollTarget {
    if row_count == 0 || top_index >= row_count {
        return KeyScrollTarget::End;
    }
    let mut remaining = sanitize_non_negative(down_px);
    let offset = sanitize_non_negative(top_offset_px);
    let mut next_ix = top_index;
    for &(ix, height) in measured_visible {
        if ix < top_index || !height.is_finite() || height <= 0.0 {
            continue;
        }
        let start_in_item = if ix == top_index { offset } else { 0.0 };
        let left = (height - start_in_item).max(0.0);
        if remaining < left {
            return KeyScrollTarget::Offset {
                item_ix: ix,
                offset_in_item: start_in_item + remaining,
            };
        }
        remaining -= left;
        next_ix = ix.saturating_add(1);
    }
    if next_ix >= row_count {
        return KeyScrollTarget::End;
    }
    let row_h = if avg_row_height.is_finite() && avg_row_height > 0.0 {
        avg_row_height
    } else {
        TIMELINE_ROW_HEIGHT_HINT
    };
    let extra_rows = (remaining / row_h).floor().max(0.0) as usize;
    let target_ix = next_ix.saturating_add(extra_rows);
    if target_ix >= row_count {
        KeyScrollTarget::End
    } else {
        KeyScrollTarget::Offset {
            item_ix: target_ix,
            offset_in_item: 0.0,
        }
    }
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
    pub fn begin_thumb_grab(geometry: RowScrollGeometry, pointer_y: f32) -> Option<Self> {
        let drag = ScrollBarDrag::grab(
            geometry.part_height,
            geometry.content_height,
            geometry.offset,
            pointer_y,
        )?;
        let start_max = (geometry.content_height - geometry.part_height).max(0.0);
        Some(Self {
            drag,
            start_max,
            start_scrollable_rows: geometry.scrollable_rows.max(0.0),
            current_offset: clamp_offset(geometry.offset, start_max),
            last_pointer_y: pointer_y,
            prepended_entries: 0,
            upper_rearm_needed: false,
        })
    }

    pub fn begin_track_press(
        geometry: RowScrollGeometry,
        pointer_y: f32,
    ) -> Option<(Self, TimelineDragTarget)> {
        let offset = scroll_bar_model::offset_for_track_press(
            geometry.part_height,
            geometry.content_height,
            pointer_y,
        )?;
        let drag = ScrollBarDrag::after_track_press(
            geometry.part_height,
            geometry.content_height,
            offset,
            pointer_y,
        )?;
        let start_max = (geometry.content_height - geometry.part_height).max(0.0);
        let current_offset = clamp_offset(offset, start_max);
        let state = Self {
            drag,
            start_max,
            start_scrollable_rows: geometry.scrollable_rows.max(0.0),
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

    fn snap(
        row_count: usize,
        top_index: usize,
        top_offset_px: f32,
        top_row_height_px: f32,
        visible_rows: f32,
        at_end: bool,
        all_rows_visible: bool,
    ) -> RowScrollSnapshot {
        RowScrollSnapshot {
            part_height: PART,
            row_count,
            top_index,
            top_offset_px,
            top_row_height_px,
            visible_rows,
            at_end,
            all_rows_visible,
        }
    }

    #[test]
    fn row_geometry_hides_when_all_rows_fit_and_hits_exact_ends() {
        let hidden = row_scroll_geometry(snap(3, 0, 0.0, 60.0, 3.0, true, true));
        assert_eq!(hidden.content_height, PART);
        assert!(
            scroll_bar_model::thumb(hidden.part_height, hidden.content_height, hidden.offset)
                .is_none()
        );

        let start = row_scroll_geometry(snap(240, 0, 0.0, 64.0, 7.8, false, false));
        assert_eq!(start.position, 0.0);
        let end = row_scroll_geometry(snap(240, 232, 12.8, 64.0, 7.8, true, false));
        assert_eq!(end.position, 1.0);
        let thumb_end = scroll_bar_model::thumb(end.part_height, end.content_height, end.offset)
            .expect("thumb at end");
        assert!(thumb_end.height >= SCROLL_THUMB_MIN_HEIGHT);
        assert!((thumb_end.top + thumb_end.height - PART).abs() < 0.01);
    }

    #[test]
    fn row_geometry_handles_three_rows_with_twenty_screen_middle_row() {
        let top = row_scroll_geometry(snap(3, 0, 0.0, 60.0, 1.044, false, false));
        let mid_early = row_scroll_geometry(snap(3, 1, 2_000.0, 10_000.0, 0.05, false, false));
        let mid_late = row_scroll_geometry(snap(3, 1, 8_000.0, 10_000.0, 0.05, false, false));
        let end = row_scroll_geometry(snap(3, 1, 9_560.0, 10_000.0, 1.044, true, false));
        assert_eq!(top.position, 0.0);
        assert!(mid_early.position > top.position);
        assert!(mid_late.position > mid_early.position);
        assert!(end.position > mid_late.position);
        assert_eq!(end.position, 1.0);
    }

    #[test]
    fn drag_keeps_thumb_under_pointer_and_shifts_rows_on_prepend() {
        let geom = row_scroll_geometry(snap(10_000, 9_993, 0.0, 70.0, 7.0, true, false));
        let thumb = scroll_bar_model::thumb(geom.part_height, geom.content_height, geom.offset)
            .expect("thumb");
        let mut drag = TimelineDragModel::begin_thumb_grab(geom, thumb.top + thumb.height / 2.0)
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
        assert!((thumb_mid.top + thumb_mid.height / 2.0 - PART / 2.0).abs() < 0.01);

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
        let geom = row_scroll_geometry(snap(40, 20, 0.0, 60.0, 8.0, false, false));
        let thumb = scroll_bar_model::thumb(geom.part_height, geom.content_height, geom.offset)
            .expect("thumb");
        let mut drag = TimelineDragModel::begin_thumb_grab(geom, thumb.top + thumb.height / 2.0)
            .expect("grab");
        assert!(drag.should_auto_load_at(10.0, 96.0));
        assert!(!drag.should_auto_load_at(40.0, 96.0));
        assert!(!drag.should_auto_load_at(120.0, 96.0));
        assert!(drag.should_auto_load_at(0.0, 96.0));
        assert!(!drag.should_auto_load_at(f32::INFINITY, 96.0));
        assert!(drag.should_auto_load_at(0.0, 96.0));
    }

    #[test]
    fn step_scroll_up_and_down_handle_tall_and_unmeasured_rows() {
        assert_eq!(
            step_scroll_up(1, 5_000.0, 480.0, 10_000.0),
            KeyScrollTarget::Offset {
                item_ix: 1,
                offset_in_item: 4_520.0,
            }
        );
        assert_eq!(
            step_scroll_up(9_993, 20.0, 490.0, 70.0),
            KeyScrollTarget::Offset {
                item_ix: 9_986,
                offset_in_item: 0.0,
            }
        );
        assert_eq!(
            step_scroll_down(3, 1, 5_000.0, 480.0, &[(1, 10_000.0)], 10_000.0),
            KeyScrollTarget::Offset {
                item_ix: 1,
                offset_in_item: 5_480.0,
            }
        );
        assert_eq!(
            step_scroll_down(10, 8, 10.0, 480.0, &[(8, 60.0), (9, 60.0)], 60.0),
            KeyScrollTarget::End
        );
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
