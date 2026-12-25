//! Pure wheel routing rules for nested scrollable parts in the timeline.

/// Target chosen for one wheel event over a one-axis horizontal scroll box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WheelTarget {
    /// The nested box takes the wheel event and stops it from bubbling.
    NestedBox,
    /// The wheel event passes through to the enclosing scroll container.
    OuterContainer,
}

const MIN_OVERFLOW: f32 = 0.0;
const MIN_DELTA: f32 = 0.0;

/// Decides whether a horizontal scroll box takes one wheel event.
///
/// The box takes the event only when it overflows sideways and the sideways
/// part of the delta is strictly larger than the vertical part.
pub fn horizontal_box_wheel_target(delta_x: f32, delta_y: f32, max_offset_x: f32) -> WheelTarget {
    if !delta_x.is_finite() || !delta_y.is_finite() || !max_offset_x.is_finite() {
        return WheelTarget::OuterContainer;
    }
    if max_offset_x <= MIN_OVERFLOW {
        return WheelTarget::OuterContainer;
    }
    let abs_x = delta_x.abs();
    let abs_y = delta_y.abs();
    if abs_x > MIN_DELTA && abs_x > abs_y {
        WheelTarget::NestedBox
    } else {
        WheelTarget::OuterContainer
    }
}

/// Returns true when a horizontal scroll box must stop wheel propagation.
pub fn horizontal_box_stops_wheel(delta_x: f32, delta_y: f32, max_offset_x: f32) -> bool {
    horizontal_box_wheel_target(delta_x, delta_y, max_offset_x) == WheelTarget::NestedBox
}

#[cfg(test)]
mod tests {
    use super::*;

    const OVERFLOW_PX: f32 = 240.0;

    #[test]
    fn b66_vertical_wheel_passes_through_horizontal_box() {
        assert_eq!(
            horizontal_box_wheel_target(0.0, -60.0, OVERFLOW_PX),
            WheelTarget::OuterContainer
        );
        assert_eq!(
            horizontal_box_wheel_target(0.0, 60.0, OVERFLOW_PX),
            WheelTarget::OuterContainer
        );
        assert!(!horizontal_box_stops_wheel(0.0, -60.0, OVERFLOW_PX));
    }

    #[test]
    fn b66_sideways_wheel_stays_in_overflowing_horizontal_box() {
        assert_eq!(
            horizontal_box_wheel_target(-60.0, 0.0, OVERFLOW_PX),
            WheelTarget::NestedBox
        );
        assert_eq!(
            horizontal_box_wheel_target(60.0, 0.0, OVERFLOW_PX),
            WheelTarget::NestedBox
        );
        assert!(horizontal_box_stops_wheel(-60.0, 0.0, OVERFLOW_PX));
    }

    #[test]
    fn b66_slanted_wheel_follows_larger_axis_per_event() {
        assert_eq!(
            horizontal_box_wheel_target(-8.0, -32.0, OVERFLOW_PX),
            WheelTarget::OuterContainer
        );
        assert_eq!(
            horizontal_box_wheel_target(-32.0, -8.0, OVERFLOW_PX),
            WheelTarget::NestedBox
        );
        assert_eq!(
            horizontal_box_wheel_target(-20.0, -20.0, OVERFLOW_PX),
            WheelTarget::OuterContainer
        );
    }

    #[test]
    fn b66_non_overflowing_box_passes_every_wheel_through() {
        assert_eq!(
            horizontal_box_wheel_target(-60.0, 0.0, 0.0),
            WheelTarget::OuterContainer
        );
        assert_eq!(
            horizontal_box_wheel_target(60.0, 0.0, -4.0),
            WheelTarget::OuterContainer
        );
        assert!(!horizontal_box_stops_wheel(-60.0, 0.0, 0.0));
    }

    #[test]
    fn b66_zero_and_non_finite_inputs_pass_through() {
        assert!(!horizontal_box_stops_wheel(0.0, 0.0, OVERFLOW_PX));
        assert!(!horizontal_box_stops_wheel(f32::NAN, 0.0, OVERFLOW_PX));
        assert!(!horizontal_box_stops_wheel(
            -60.0,
            f32::INFINITY,
            OVERFLOW_PX
        ));
        assert!(!horizontal_box_stops_wheel(-60.0, 0.0, f32::NAN));
    }
}
