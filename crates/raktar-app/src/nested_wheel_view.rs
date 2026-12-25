//! GPUI wheel wiring for horizontal scroll boxes in the timeline.

use gpui::{
    App, Div, InteractiveElement, ScrollEvent, ScrollHandle, Stateful, StatefulInteractiveElement,
    Window,
};

use crate::nested_wheel_rule::horizontal_box_stops_wheel;

/// Restricts a horizontal scroll box to its axis and stops horizontal wheel events when it overflows.
pub(crate) fn apply_horizontal_wheel(
    element: Stateful<Div>,
    handle: &ScrollHandle,
) -> Stateful<Div> {
    let scroll = handle.clone();
    element
        .restrict_scroll_to_axis()
        .track_scroll(handle)
        .on_scroll(
            move |event: &ScrollEvent, window: &mut Window, cx: &mut App| {
                let delta = event.delta.pixel_delta(window.line_height());
                if horizontal_box_stops_wheel(
                    delta.x.as_f32(),
                    delta.y.as_f32(),
                    scroll.max_offset().x.as_f32(),
                ) {
                    cx.stop_propagation();
                }
            },
        )
}
