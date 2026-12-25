//! Pure timeline scroll bar drag and person scroll rules.

use crate::scroll_bar_model::{self, ScrollBarDrag, ScrollThumb};
use crate::theme::{
    TIMELINE_MESSAGE_FOLD_HEIGHT, TIMELINE_ROW_HEIGHT_HINT, TIMELINE_TEXT_LINE_HEIGHT,
};

/// Minimum pointer delta in logical pixels before a drag step runs.
pub const TIMELINE_DRAG_POINTER_EPSILON: f32 = 0.001;
/// Minimum offset delta in logical pixels before a drag emits a target.
pub const TIMELINE_DRAG_OFFSET_EPSILON: f32 = 0.01;
/// Distance from a drag boundary that snaps to top or end.
pub const TIMELINE_DRAG_END_EPSILON: f32 = 0.5;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TimelineDragTarget {
    /// Upper end of the drag start content.
    /// When prepended entries is zero, this is item zero.
    StartOfDrag { prepended_entries: usize },
    /// Lower end that reaches the live end.
    End,
    /// Proportional position in [0, 1] across the post-prepend range.
    Fraction {
        fraction: f32,
        prepended_height: f32,
    },
}

/// Maps a drag fraction onto the live maximum scroll offset.
pub fn resolve_drag_pixel_offset(fraction: f32, prepended_height: f32, live_max: f32) -> f32 {
    let base = if prepended_height.is_finite() {
        prepended_height.max(0.0)
    } else {
        0.0
    };
    let live = if live_max.is_finite() {
        live_max.max(0.0)
    } else {
        0.0
    };
    let clamped = if fraction.is_finite() {
        fraction.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let span = (live - base).max(0.0);
    base + clamped * span
}

/// Estimates one uniform row height hint from sample row heights.
pub fn estimated_uniform_height(row_heights: impl Iterator<Item = f32>) -> f32 {
    let mut total = 0.0_f64;
    let mut count = 0_usize;
    for height in row_heights {
        if height.is_finite() && height > 0.0 {
            total +=
                f64::from(height.clamp(TIMELINE_TEXT_LINE_HEIGHT, TIMELINE_MESSAGE_FOLD_HEIGHT));
            count = count.saturating_add(1);
        }
    }
    if count == 0 {
        TIMELINE_ROW_HEIGHT_HINT
    } else {
        (total / count as f64) as f32
    }
}

/// Reason for a scroll update initiated by the person.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PersonScrollKind {
    Wheel,
    MovedUp,
    MovedDown,
    AtTop,
    AtEnd,
    JumpToEnd,
    GoToStart,
}

/// Follow update produced from a person scroll action.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TimelineFollowUpdate {
    JumpToEnd,
    PersonScrolled { distance_from_end: f32 },
}

fn sanitize_distance(distance: f32) -> f32 {
    if distance.is_nan() {
        f32::INFINITY
    } else if distance <= 0.0 {
        0.0
    } else {
        distance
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
    prepended_entries: usize,
    prepended_height: f32,
) -> TimelineDragTarget {
    if offset <= TIMELINE_DRAG_END_EPSILON {
        TimelineDragTarget::StartOfDrag { prepended_entries }
    } else if start_max > 0.0 && offset >= start_max - TIMELINE_DRAG_END_EPSILON {
        TimelineDragTarget::End
    } else {
        let fraction = if start_max > 0.0 {
            (offset / start_max).clamp(0.0, 1.0)
        } else {
            0.0
        };
        TimelineDragTarget::Fraction {
            fraction,
            prepended_height,
        }
    }
}

/// Maps a person scroll action into a follow state update.
pub fn follow_update_for_scroll(
    kind: PersonScrollKind,
    current_distance_from_end: f32,
) -> TimelineFollowUpdate {
    match kind {
        PersonScrollKind::JumpToEnd => TimelineFollowUpdate::JumpToEnd,
        PersonScrollKind::AtEnd => TimelineFollowUpdate::PersonScrolled {
            distance_from_end: 0.0,
        },
        PersonScrollKind::MovedUp | PersonScrollKind::AtTop | PersonScrollKind::GoToStart => {
            TimelineFollowUpdate::PersonScrolled {
                distance_from_end: f32::INFINITY,
            }
        }
        PersonScrollKind::Wheel | PersonScrollKind::MovedDown => {
            TimelineFollowUpdate::PersonScrolled {
                distance_from_end: sanitize_distance(current_distance_from_end),
            }
        }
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
        TimelineDragTarget::Fraction { .. } => {
            if moved_down {
                PersonScrollKind::MovedDown
            } else {
                PersonScrollKind::MovedUp
            }
        }
    }
}

/// Drag state that keeps thumb geometry locked to drag start.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimelineDragModel {
    drag: ScrollBarDrag,
    start_max: f32,
    current_offset: f32,
    last_pointer_y: f32,
    prepended_entries: usize,
    prepended_height: f32,
    upper_rearm_needed: bool,
}

impl TimelineDragModel {
    pub fn begin_thumb_grab(
        part_height: f32,
        content_height: f32,
        offset: f32,
        pointer_y: f32,
    ) -> Option<Self> {
        let drag = ScrollBarDrag::grab(part_height, content_height, offset, pointer_y)?;
        let start_max = (content_height - part_height).max(0.0);
        Some(Self {
            drag,
            start_max,
            current_offset: clamp_offset(offset, start_max),
            last_pointer_y: pointer_y,
            prepended_entries: 0,
            prepended_height: 0.0,
            upper_rearm_needed: false,
        })
    }

    pub fn begin_track_press(
        part_height: f32,
        content_height: f32,
        pointer_y: f32,
    ) -> Option<(Self, TimelineDragTarget)> {
        let offset =
            scroll_bar_model::offset_for_track_press(part_height, content_height, pointer_y)?;
        let drag =
            ScrollBarDrag::after_track_press(part_height, content_height, offset, pointer_y)?;
        let start_max = (content_height - part_height).max(0.0);
        let current_offset = clamp_offset(offset, start_max);
        let state = Self {
            drag,
            start_max,
            current_offset,
            last_pointer_y: pointer_y,
            prepended_entries: 0,
            prepended_height: 0.0,
            upper_rearm_needed: false,
        };
        let target = target_for_offset(current_offset, start_max, 0, 0.0);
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
            self.prepended_entries,
            self.prepended_height,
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
        if !distance_from_top.is_finite() || !band.is_finite() || band <= 0.0 {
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

    pub fn note_prepended(&mut self, added_entries: usize, added_height: f32) {
        self.prepended_entries = self.prepended_entries.saturating_add(added_entries);
        if added_height.is_finite() && added_height > 0.0 {
            self.prepended_height += added_height;
        }
    }

    pub const fn current_offset(self) -> f32 {
        self.current_offset
    }

    pub const fn prepended_entries(self) -> usize {
        self.prepended_entries
    }
}

/// Estimates distance from the live end when paint metrics may be missing.
pub fn distance_from_end_estimate(
    exact: Option<f32>,
    top_item_ix: usize,
    item_count: usize,
    viewport_height: f32,
    max_offset: f32,
    scroll_offset: f32,
) -> f32 {
    if item_count == 0 {
        return 0.0;
    }
    if let Some(distance) = exact.filter(|value| value.is_finite()) {
        return distance.max(0.0);
    }
    if top_item_ix >= item_count {
        return 0.0;
    }
    if !viewport_height.is_finite()
        || viewport_height <= 0.0
        || !max_offset.is_finite()
        || !scroll_offset.is_finite()
    {
        return f32::INFINITY;
    }
    (max_offset - scroll_offset).max(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::SCROLL_THUMB_MIN_HEIGHT;

    const SMALL_PART: f32 = 200.0;
    const SMALL_CONTENT: f32 = 1_000.0;
    const LARGE_PART: f32 = 600.0;
    const LARGE_CONTENT: f32 = 480_000.0;
    const LARGE_MAX: f32 = LARGE_CONTENT - LARGE_PART;

    #[test]
    fn constants_match_thresholds() {
        assert_eq!(TIMELINE_DRAG_POINTER_EPSILON, 0.001);
        assert_eq!(TIMELINE_DRAG_OFFSET_EPSILON, 0.01);
        assert_eq!(TIMELINE_DRAG_END_EPSILON, 0.5);
    }

    #[test]
    fn follow_update_for_end_and_up_kinds() {
        assert_eq!(
            follow_update_for_scroll(PersonScrollKind::JumpToEnd, 420.0),
            TimelineFollowUpdate::JumpToEnd
        );
        assert_eq!(
            follow_update_for_scroll(PersonScrollKind::JumpToEnd, f32::NAN),
            TimelineFollowUpdate::JumpToEnd
        );
        for distance in [420.0, f32::NAN] {
            assert_eq!(
                follow_update_for_scroll(PersonScrollKind::AtEnd, distance),
                TimelineFollowUpdate::PersonScrolled {
                    distance_from_end: 0.0,
                }
            );
        }
        for kind in [PersonScrollKind::MovedUp, PersonScrollKind::AtTop] {
            for distance in [0.0, 12.5, -5.0, f32::NAN, f32::INFINITY] {
                assert_eq!(
                    follow_update_for_scroll(kind, distance),
                    TimelineFollowUpdate::PersonScrolled {
                        distance_from_end: f32::INFINITY,
                    }
                );
            }
        }
    }

    #[test]
    fn follow_update_for_wheel_and_down_sanitizes_distance() {
        let cases = [
            (120.5, 120.5),
            (0.0, 0.0),
            (-12.0, 0.0),
            (-0.0, 0.0),
            (f32::NEG_INFINITY, 0.0),
            (f32::NAN, f32::INFINITY),
            (f32::INFINITY, f32::INFINITY),
        ];
        for kind in [PersonScrollKind::Wheel, PersonScrollKind::MovedDown] {
            for (input, expected) in cases {
                let update = follow_update_for_scroll(kind, input);
                assert_eq!(
                    update,
                    TimelineFollowUpdate::PersonScrolled {
                        distance_from_end: expected,
                    }
                );
                if expected == 0.0
                    && let TimelineFollowUpdate::PersonScrolled { distance_from_end } = update
                {
                    assert!(distance_from_end.is_sign_positive());
                }
            }
        }
    }

    #[test]
    fn auto_load_older_only_skips_end_actions() {
        assert!(!should_auto_load_older(PersonScrollKind::JumpToEnd));
        assert!(!should_auto_load_older(PersonScrollKind::AtEnd));
        assert!(should_auto_load_older(PersonScrollKind::Wheel));
        assert!(should_auto_load_older(PersonScrollKind::MovedUp));
        assert!(should_auto_load_older(PersonScrollKind::MovedDown));
        assert!(should_auto_load_older(PersonScrollKind::AtTop));
    }

    #[test]
    fn drag_target_scroll_kind_maps_targets_and_direction() {
        assert_eq!(
            drag_target_scroll_kind(
                TimelineDragTarget::StartOfDrag {
                    prepended_entries: 0
                },
                false
            ),
            PersonScrollKind::AtTop
        );
        assert_eq!(
            drag_target_scroll_kind(
                TimelineDragTarget::StartOfDrag {
                    prepended_entries: 12
                },
                true
            ),
            PersonScrollKind::AtTop
        );
        assert_eq!(
            drag_target_scroll_kind(TimelineDragTarget::End, true),
            PersonScrollKind::AtEnd
        );
        assert_eq!(
            drag_target_scroll_kind(TimelineDragTarget::End, false),
            PersonScrollKind::AtEnd
        );
        assert_eq!(
            drag_target_scroll_kind(
                TimelineDragTarget::Fraction {
                    fraction: 0.4,
                    prepended_height: 0.0
                },
                true
            ),
            PersonScrollKind::MovedDown
        );
        assert_eq!(
            drag_target_scroll_kind(
                TimelineDragTarget::Fraction {
                    fraction: 0.4,
                    prepended_height: 0.0
                },
                false
            ),
            PersonScrollKind::MovedUp
        );
    }

    #[test]
    fn thumb_grab_rejects_miss_and_short_content() {
        assert!(TimelineDragModel::begin_thumb_grab(SMALL_PART, SMALL_PART, 0.0, 10.0).is_none());
        assert!(
            TimelineDragModel::begin_thumb_grab(SMALL_PART, SMALL_CONTENT, 400.0, 10.0).is_none()
        );
        assert!(TimelineDragModel::begin_thumb_grab(0.0, SMALL_CONTENT, 0.0, 0.0).is_none());
        assert!(TimelineDragModel::begin_thumb_grab(SMALL_PART, f32::NAN, 0.0, 10.0).is_none());
    }

    #[test]
    fn thumb_grab_drags_and_clamps_without_repeating_edges() {
        let mut drag = TimelineDragModel::begin_thumb_grab(SMALL_PART, SMALL_CONTENT, 400.0, 93.0)
            .expect("grab");
        assert_eq!(drag.current_offset(), 400.0);
        assert_eq!(drag.prepended_entries(), 0);
        assert_eq!(
            drag.thumb(),
            ScrollThumb {
                top: 80.0,
                height: 40.0
            }
        );

        assert_eq!(drag.move_pointer(93.0), None);
        assert_eq!(
            drag.move_pointer(93.0 + TIMELINE_DRAG_POINTER_EPSILON / 2.0),
            None
        );
        assert_eq!(drag.move_pointer(93.0015), None);
        assert_eq!(drag.current_offset(), 400.0);
        assert_eq!(drag.move_pointer(f32::NAN), None);
        assert_eq!(drag.move_pointer(f32::INFINITY), None);
        assert_eq!(drag.move_pointer(f32::NEG_INFINITY), None);

        let top = drag.move_pointer(13.0).expect("move to top");
        assert_eq!(
            top,
            (
                TimelineDragTarget::StartOfDrag {
                    prepended_entries: 0
                },
                false
            )
        );
        assert_eq!(drag.current_offset(), 0.0);
        assert_eq!(drag.move_pointer(0.0), None);
        assert_eq!(drag.move_pointer(-100.0), None);
        assert_eq!(drag.move_pointer(10.0), None);

        let end = drag.move_pointer(173.0).expect("move to end");
        assert_eq!(end, (TimelineDragTarget::End, true));
        assert_eq!(drag.current_offset(), 800.0);
        assert_eq!(drag.move_pointer(210.0), None);
        assert_eq!(drag.move_pointer(500.0), None);
        assert_eq!(drag.move_pointer(180.0), None);
    }

    #[test]
    fn large_timeline_drags_to_top_middle_and_end() {
        let half_thumb = SCROLL_THUMB_MIN_HEIGHT / 2.0;
        let travel = LARGE_PART - SCROLL_THUMB_MIN_HEIGHT;
        let mut drag =
            TimelineDragModel::begin_thumb_grab(LARGE_PART, LARGE_CONTENT, 0.0, half_thumb)
                .expect("grab");
        assert_eq!(drag.thumb().height, SCROLL_THUMB_MIN_HEIGHT);

        let (mid_target, mid_down) = drag
            .move_pointer(half_thumb + travel / 2.0)
            .expect("move to middle");
        assert!(mid_down);
        assert_eq!(
            mid_target,
            TimelineDragTarget::Fraction {
                fraction: 0.5,
                prepended_height: 0.0
            }
        );

        let (end_target, end_down) = drag.move_pointer(half_thumb + travel).expect("move to end");
        assert!(end_down);
        assert_eq!(end_target, TimelineDragTarget::End);
        assert_eq!(drag.move_pointer(LARGE_PART + 40.0), None);

        let (top_target, top_down) = drag.move_pointer(half_thumb).expect("move to top");
        assert!(!top_down);
        assert_eq!(
            top_target,
            TimelineDragTarget::StartOfDrag {
                prepended_entries: 0
            }
        );
        assert_eq!(drag.move_pointer(-25.0), None);
    }

    #[test]
    fn track_press_handles_top_middle_end_and_short_content() {
        assert!(TimelineDragModel::begin_track_press(LARGE_PART, LARGE_PART, 50.0).is_none());

        let (top_drag, top_target) =
            TimelineDragModel::begin_track_press(LARGE_PART, LARGE_CONTENT, 0.0)
                .expect("top press");
        assert_eq!(
            top_target,
            TimelineDragTarget::StartOfDrag {
                prepended_entries: 0
            }
        );
        assert_eq!(top_drag.current_offset(), 0.0);

        let (mid_drag, mid_target) =
            TimelineDragModel::begin_track_press(LARGE_PART, LARGE_CONTENT, LARGE_PART / 2.0)
                .expect("mid press");
        assert_eq!(
            mid_target,
            TimelineDragTarget::Fraction {
                fraction: 0.5,
                prepended_height: 0.0
            }
        );
        assert_eq!(mid_drag.current_offset(), LARGE_MAX / 2.0);

        let (end_drag, end_target) =
            TimelineDragModel::begin_track_press(LARGE_PART, LARGE_CONTENT, LARGE_PART)
                .expect("end press");
        assert_eq!(end_target, TimelineDragTarget::End);
        assert_eq!(end_drag.current_offset(), LARGE_MAX);
    }

    #[test]
    fn note_prepended_keeps_thumb_locked_and_shifts_targets() {
        let mut drag = TimelineDragModel::begin_thumb_grab(SMALL_PART, SMALL_CONTENT, 400.0, 93.0)
            .expect("grab");
        let thumb_before = drag.thumb();

        drag.note_prepended(10, 500.0);
        assert_eq!(drag.prepended_entries(), 10);
        assert_eq!(drag.thumb(), thumb_before);

        drag.note_prepended(2, -100.0);
        drag.note_prepended(1, f32::NAN);
        drag.note_prepended(1, f32::INFINITY);
        drag.note_prepended(1, 0.0);
        assert_eq!(drag.prepended_entries(), 15);
        assert_eq!(drag.thumb(), thumb_before);

        let (mid_target, moved_down) = drag.move_pointer(109.0).expect("move down");
        assert!(moved_down);
        const OFFSET_TOLERANCE: f32 = 1e-3;
        assert!((drag.current_offset() - 480.0).abs() <= OFFSET_TOLERANCE);
        match mid_target {
            TimelineDragTarget::Fraction {
                fraction,
                prepended_height,
            } => {
                let offset = resolve_drag_pixel_offset(fraction, prepended_height, 1_300.0);
                assert!((offset - 980.0).abs() <= OFFSET_TOLERANCE);
            }
            other => panic!("expected fraction target, got {other:?}"),
        }
        assert_eq!(
            drag.thumb(),
            ScrollThumb {
                top: 96.0,
                height: 40.0
            }
        );

        let (top_target, top_down) = drag.move_pointer(13.0).expect("move to top");
        assert!(!top_down);
        assert_eq!(
            top_target,
            TimelineDragTarget::StartOfDrag {
                prepended_entries: 15
            }
        );

        let (end_target, end_down) = drag.move_pointer(173.0).expect("move to end");
        assert!(end_down);
        assert_eq!(end_target, TimelineDragTarget::End);

        drag.note_prepended(usize::MAX, 10.0);
        assert_eq!(drag.prepended_entries(), usize::MAX);
    }

    #[test]
    fn snap_epsilon_bounds_start_and_end_targets() {
        let mut drag = TimelineDragModel::begin_thumb_grab(SMALL_PART, SMALL_CONTENT, 400.0, 93.0)
            .expect("grab");
        let (near_top, top_down) = drag.move_pointer(13.05).expect("near top");
        assert!(!top_down);
        assert_eq!(
            near_top,
            TimelineDragTarget::StartOfDrag {
                prepended_entries: 0
            }
        );

        let (near_end, end_down) = drag.move_pointer(172.95).expect("near end");
        assert!(end_down);
        assert_eq!(near_end, TimelineDragTarget::End);
    }

    #[test]
    fn distance_from_end_uses_exact_empty_or_end() {
        assert_eq!(
            distance_from_end_estimate(Some(500.0), 0, 0, 0.0, f32::NAN, f32::NAN),
            0.0
        );
        assert_eq!(
            distance_from_end_estimate(Some(123.5), 2, 10, 0.0, f32::NAN, f32::NAN),
            123.5
        );
        assert_eq!(
            distance_from_end_estimate(Some(-15.0), 2, 10, 600.0, 1_000.0, 200.0),
            0.0
        );
        assert_eq!(
            distance_from_end_estimate(Some(f32::NAN), 10, 10, 0.0, 0.0, 0.0),
            0.0
        );
        assert_eq!(
            distance_from_end_estimate(None, 12, 10, 0.0, f32::NAN, f32::NAN),
            0.0
        );
    }

    #[test]
    fn distance_from_end_estimates_unmeasured_or_invalid() {
        assert_eq!(
            distance_from_end_estimate(None, 4, 10, 600.0, 1_000.0, 400.0),
            600.0
        );
        assert_eq!(
            distance_from_end_estimate(None, 4, 10, 600.0, 1_000.0, 1_200.0),
            0.0
        );
        assert_eq!(
            distance_from_end_estimate(None, 4, 10, 0.0, 1_000.0, 400.0),
            f32::INFINITY
        );
        assert_eq!(
            distance_from_end_estimate(None, 4, 10, -1.0, 1_000.0, 400.0),
            f32::INFINITY
        );
        assert_eq!(
            distance_from_end_estimate(Some(f32::INFINITY), 4, 10, f32::NAN, 1_000.0, 400.0),
            f32::INFINITY
        );
        assert_eq!(
            distance_from_end_estimate(None, 4, 10, 600.0, f32::NAN, 400.0),
            f32::INFINITY
        );
        assert_eq!(
            distance_from_end_estimate(None, 4, 10, 600.0, 1_000.0, f32::INFINITY),
            f32::INFINITY
        );
    }

    #[test]
    fn resolve_drag_pixel_offset_scales_with_live_max_and_prepends() {
        assert!((resolve_drag_pixel_offset(0.95, 0.0, 20_000.0) - 19_000.0).abs() < 1e-2);
        assert!((resolve_drag_pixel_offset(0.5, 500.0, 1_300.0) - 900.0).abs() < 1e-2);
        assert_eq!(resolve_drag_pixel_offset(f32::NAN, 0.0, 1_000.0), 0.0);
        assert_eq!(resolve_drag_pixel_offset(0.5, 800.0, 400.0), 800.0);
    }

    #[test]
    fn estimated_uniform_height_averages_clamped_rows_and_falls_back() {
        assert_eq!(
            estimated_uniform_height(std::iter::empty()),
            TIMELINE_ROW_HEIGHT_HINT
        );
        let avg = estimated_uniform_height([20.0, 140.0, 140.0].into_iter());
        assert!((avg - 100.0).abs() < 1e-2);
        let clamped = estimated_uniform_height([1.0, 9_999.0, f32::NAN].into_iter());
        let expected = (TIMELINE_TEXT_LINE_HEIGHT + TIMELINE_MESSAGE_FOLD_HEIGHT) / 2.0;
        assert!((clamped - expected).abs() < 1e-2);
    }

    #[test]
    fn upper_rearm_allows_one_load_per_reach() {
        let mut drag = TimelineDragModel::begin_thumb_grab(SMALL_PART, SMALL_CONTENT, 400.0, 93.0)
            .expect("grab");
        assert!(drag.should_auto_load_at(0.0, 96.0));
        assert!(!drag.should_auto_load_at(40.0, 96.0));
        assert!(!drag.should_auto_load_at(0.0, 96.0));
        assert!(!drag.should_auto_load_at(120.0, 96.0));
        assert!(drag.should_auto_load_at(10.0, 96.0));
    }
}
