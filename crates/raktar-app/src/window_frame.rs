//! GPUI window frame overlay using the pure Linux frame rules. Spec 08 B74, B75, A5 and A39.

use gpui::prelude::*;
use gpui::{
    AnyElement, App, Bounds, CursorStyle, Decorations, Div, Global, InteractiveElement,
    IntoElement, MouseButton, ParentElement, Pixels, PlatformDisplay, ResizeEdge, Stateful, Styled,
    TitlebarOptions, Window, WindowBackgroundAppearance, WindowBounds, WindowDecorations,
    WindowOptions, div, point, px, rgb, size,
};

use crate::texts::APP_ID;
use crate::theme::{
    TRAFFIC_LIGHT_INSET_X, TRAFFIC_LIGHT_INSET_Y, Theme, WINDOW_MIN_HEIGHT, WINDOW_MIN_WIDTH,
};
use crate::top_bar_rule::TopBarPlatform;
use crate::window_frame_rule::{
    FRAME_BORDER_WIDTH, FrameDecorations, FrameTiling, ResizeCursor, ResizeFrame, TargetOs,
    WindowButtonsLayout, WindowResizeEdge, WindowSystem, default_window_buttons_layout,
    resize_cursor, resize_frame, runtime_window_system, window_buttons_layout,
};
use crate::window_placement::{
    Placement, PlacementMode, Rect, SavedPlacement, WindowBoundsKind, initial_placement_for_mode,
};

pub const WINDOW_FRAME_OVERLAY_ID: &str = "window-frame-overlay";
pub const RESIZE_TOP_ID: &str = "window-resize-top";
pub const RESIZE_BOTTOM_ID: &str = "window-resize-bottom";
pub const RESIZE_LEFT_ID: &str = "window-resize-left";
pub const RESIZE_RIGHT_ID: &str = "window-resize-right";
pub const RESIZE_TOP_LEFT_ID: &str = "window-resize-top-left";
pub const RESIZE_TOP_RIGHT_ID: &str = "window-resize-top-right";
pub const RESIZE_BOTTOM_LEFT_ID: &str = "window-resize-bottom-left";
pub const RESIZE_BOTTOM_RIGHT_ID: &str = "window-resize-bottom-right";

const RESIZE_TOP_LEFT_SIDE_ID: &str = "window-resize-top-left-side";
const RESIZE_TOP_RIGHT_SIDE_ID: &str = "window-resize-top-right-side";
const RESIZE_BOTTOM_LEFT_SIDE_ID: &str = "window-resize-bottom-left-side";
const RESIZE_BOTTOM_RIGHT_SIDE_ID: &str = "window-resize-bottom-right-side";
const ZERO_PX: f32 = 0.0;

struct WindowSystemOverride(Option<WindowSystem>);

impl Global for WindowSystemOverride {}

/// Override the detected window system in tests so Linux X11 and Wayland paths run on any host.
pub fn set_window_system_override(cx: &mut App, system: Option<WindowSystem>) {
    cx.set_global(WindowSystemOverride(system));
    cx.refresh_windows();
}

/// Convert GPUI decorations and tiling state to the pure frame type.
pub fn frame_decorations_of(decorations: Decorations) -> FrameDecorations {
    match decorations {
        Decorations::Server => FrameDecorations::Server,
        Decorations::Client { tiling } => FrameDecorations::Client {
            tiling: FrameTiling {
                top: tiling.top,
                left: tiling.left,
                right: tiling.right,
                bottom: tiling.bottom,
            },
        },
    }
}

/// Resolve the active window system, allowing tests to override the compositor.
pub fn window_system_for_app(cx: &App) -> Option<WindowSystem> {
    if let Some(override_state) = cx.try_global::<WindowSystemOverride>()
        && let Some(system) = override_state.0
    {
        return Some(system);
    }
    runtime_window_system(TargetOs::current(), cx.compositor_name())
}

/// Choose the placement mode for the active window system. Spec 08 B76.
pub fn placement_mode_for_app(cx: &App) -> PlacementMode {
    match window_system_for_app(cx) {
        Some(WindowSystem::Wayland) => PlacementMode::SizeOnly,
        _ => PlacementMode::PositionAndSize,
    }
}

/// Whether the active platform needs normal bounds preserved across maximize events.
pub fn preserves_normal_bounds_on_maximize(cx: &App) -> bool {
    window_system_for_app(cx) == Some(WindowSystem::X11)
}

/// Whether X11 must map the saved normal bounds first and call zoom_window after reveal.
pub fn defer_x11_maximize_for_app(cx: &App, maximized: bool) -> bool {
    maximized && window_system_for_app(cx) == Some(WindowSystem::X11)
}

pub(crate) fn is_windows_window_system(cx: &App) -> bool {
    window_system_for_app(cx) == Some(WindowSystem::Windows)
}

pub(crate) fn top_bar_platform_for_app(cx: &App) -> TopBarPlatform {
    match window_system_for_app(cx) {
        Some(WindowSystem::Windows) => TopBarPlatform::Windows,
        Some(WindowSystem::MacOs) => TopBarPlatform::MacOs,
        Some(WindowSystem::X11 | WindowSystem::Wayland) => TopBarPlatform::Linux,
        None => TopBarPlatform::current(),
    }
}

/// Resolve initial window placement against the connected displays.
pub fn resolve_initial_placement(
    cx: &App,
    mode: PlacementMode,
    saved: Option<SavedPlacement>,
) -> Placement {
    let displays: Vec<Rect> = cx
        .displays()
        .iter()
        .filter_map(|display| display_rect(display.as_ref()))
        .collect();
    let primary = cx.primary_display();
    let main_display = primary.as_ref().and_then(|d| display_rect(d.as_ref()));
    let free_area = primary
        .as_ref()
        .and_then(|d| free_area_rect_from_bounds(d.visible_bounds()));
    initial_placement_for_mode(mode, free_area, main_display, saved, &displays)
}

pub fn bounds_from_placement(placement: Placement) -> Bounds<Pixels> {
    Bounds::new(
        point(px(placement.x as f32), px(placement.y as f32)),
        size(px(placement.width as f32), px(placement.height as f32)),
    )
}

pub fn main_window_options(
    placement: Placement,
    title: String,
    defer_x11_maximize: bool,
) -> WindowOptions {
    let bounds = bounds_from_placement(placement);
    let window_bounds = if placement.maximized && !defer_x11_maximize {
        WindowBounds::Maximized(bounds)
    } else {
        WindowBounds::Windowed(bounds)
    };
    WindowOptions {
        window_bounds: Some(window_bounds),
        titlebar: Some(TitlebarOptions {
            title: Some(title.into()),
            appears_transparent: true,
            traffic_light_position: Some(point(
                px(TRAFFIC_LIGHT_INSET_X),
                px(TRAFFIC_LIGHT_INSET_Y),
            )),
        }),
        show: false,
        window_min_size: Some(size(
            px(WINDOW_MIN_WIDTH as f32),
            px(WINDOW_MIN_HEIGHT as f32),
        )),
        window_background: WindowBackgroundAppearance::Opaque,
        window_decorations: Some(WindowDecorations::Client),
        app_id: Some(APP_ID.to_string()),
        ..Default::default()
    }
}

pub(crate) fn window_bounds_of(window: &Window) -> (Rect, bool) {
    let (rect, kind) = window_bounds_state(window);
    (rect, kind == WindowBoundsKind::Maximized)
}

pub fn window_bounds_state(window: &Window) -> (Rect, WindowBoundsKind) {
    let bounds = window.window_bounds();
    let rect = window_rect(match bounds {
        WindowBounds::Windowed(bounds)
        | WindowBounds::Maximized(bounds)
        | WindowBounds::Fullscreen(bounds) => bounds,
    });
    let kind = window_bounds_kind(bounds, window.is_fullscreen(), window.is_visible());
    (rect, kind)
}

fn window_bounds_kind(
    bounds: WindowBounds,
    is_fullscreen: bool,
    is_visible: bool,
) -> WindowBoundsKind {
    // Check fullscreen and visibility because X11 reports Windowed while fullscreen or hidden.
    if is_fullscreen || matches!(bounds, WindowBounds::Fullscreen(_)) {
        WindowBoundsKind::Fullscreen
    } else if matches!(bounds, WindowBounds::Maximized(_)) {
        WindowBoundsKind::Maximized
    } else if !is_visible {
        WindowBoundsKind::Fullscreen
    } else {
        WindowBoundsKind::Normal
    }
}

fn window_rect(bounds: Bounds<Pixels>) -> Rect {
    Rect {
        x: bounds.origin.x.as_f32().round() as i32,
        y: bounds.origin.y.as_f32().round() as i32,
        width: bounds.size.width.as_f32().round() as i32,
        height: bounds.size.height.as_f32().round() as i32,
    }
}

fn display_rect(display: &dyn PlatformDisplay) -> Option<Rect> {
    display_rect_from_bounds(display.bounds())
}

pub fn display_rect_from_bounds(bounds: Bounds<Pixels>) -> Option<Rect> {
    let (x, y, w, h) = finite_bounds(bounds)?;
    let width = w.round() as i32;
    let height = h.round() as i32;
    (width > 0 && height > 0).then_some(Rect {
        x: x.round() as i32,
        y: y.round() as i32,
        width,
        height,
    })
}

pub fn free_area_rect_from_bounds(bounds: Bounds<Pixels>) -> Option<Rect> {
    let (x, y, w, h) = finite_bounds(bounds)?;
    let left = x.ceil() as i32;
    let top = y.ceil() as i32;
    let right = (x + w).floor() as i32;
    let bottom = (y + h).floor() as i32;
    let width = right.saturating_sub(left);
    let height = bottom.saturating_sub(top);
    (width > 0 && height > 0).then_some(Rect {
        x: left,
        y: top,
        width,
        height,
    })
}

fn finite_bounds(bounds: Bounds<Pixels>) -> Option<(f32, f32, f32, f32)> {
    let x = bounds.origin.x.as_f32();
    let y = bounds.origin.y.as_f32();
    let w = bounds.size.width.as_f32();
    let h = bounds.size.height.as_f32();
    (x.is_finite() && y.is_finite() && w.is_finite() && h.is_finite()).then_some((x, y, w, h))
}

/// Resolve the top bar button layout for the given window.
pub fn buttons_layout_for_window(window: &Window, cx: &App) -> WindowButtonsLayout {
    match window_system_for_app(cx) {
        Some(system) => {
            window_buttons_layout(system, frame_decorations_of(window.window_decorations()))
        }
        None => default_window_buttons_layout(TargetOs::current()),
    }
}

/// Compute the active resize frame for the given window.
pub fn resize_frame_for_window(window: &Window, cx: &App) -> ResizeFrame {
    let Some(system) = window_system_for_app(cx) else {
        return ResizeFrame::NONE;
    };
    resize_frame(
        system,
        frame_decorations_of(window.window_decorations()),
        window.is_maximized(),
        window.is_fullscreen(),
    )
}

/// Start a native window resize along the chosen edge or corner.
pub fn start_window_resize(edge: WindowResizeEdge, window: &mut Window) {
    let gpui_edge = match edge {
        WindowResizeEdge::Top => ResizeEdge::Top,
        WindowResizeEdge::TopRight => ResizeEdge::TopRight,
        WindowResizeEdge::Right => ResizeEdge::Right,
        WindowResizeEdge::BottomRight => ResizeEdge::BottomRight,
        WindowResizeEdge::Bottom => ResizeEdge::Bottom,
        WindowResizeEdge::BottomLeft => ResizeEdge::BottomLeft,
        WindowResizeEdge::Left => ResizeEdge::Left,
        WindowResizeEdge::TopLeft => ResizeEdge::TopLeft,
    };
    window.start_window_resize(gpui_edge);
}

/// Paint the 1 px border and 4 px inner resize handles on top of the window without shifting layout.
pub fn with_resize_overlay(
    inner: impl IntoElement,
    theme: &Theme,
    frame: ResizeFrame,
    on_resize: impl Fn(WindowResizeEdge, &mut Window) + Clone + 'static,
) -> AnyElement {
    if !frame.has_any_edge() {
        return inner.into_any_element();
    }
    let border = div()
        .id(WINDOW_FRAME_OVERLAY_ID)
        .debug_selector(|| WINDOW_FRAME_OVERLAY_ID.to_string())
        .absolute()
        .inset_0()
        .border_color(rgb(theme.palette.border))
        .when(frame.top, |d| d.border_t(px(FRAME_BORDER_WIDTH)))
        .when(frame.bottom, |d| d.border_b(px(FRAME_BORDER_WIDTH)))
        .when(frame.left, |d| d.border_l(px(FRAME_BORDER_WIDTH)))
        .when(frame.right, |d| d.border_r(px(FRAME_BORDER_WIDTH)));
    let overlay = add_straight_edges(border, frame, on_resize.clone());
    let overlay = add_corners(overlay, frame, on_resize);
    div()
        .relative()
        .size_full()
        .child(inner)
        .child(overlay)
        .into_any_element()
}

fn add_straight_edges(
    outer: Stateful<Div>,
    frame: ResizeFrame,
    on_resize: impl Fn(WindowResizeEdge, &mut Window) + Clone + 'static,
) -> Stateful<Div> {
    let outer = add_horizontal_edges(outer, frame, on_resize.clone());
    add_vertical_edges(outer, frame, on_resize)
}

fn add_horizontal_edges(
    mut outer: Stateful<Div>,
    frame: ResizeFrame,
    on_resize: impl Fn(WindowResizeEdge, &mut Window) + Clone + 'static,
) -> Stateful<Div> {
    let edge = px(frame.edge_width);
    let left_pad = edge_pad(frame.left, frame.corner_width);
    let right_pad = edge_pad(frame.right, frame.corner_width);
    if frame.top {
        outer = outer.child(
            resize_handle_base(RESIZE_TOP_ID, WindowResizeEdge::Top, on_resize.clone())
                .top(px(ZERO_PX))
                .left(left_pad)
                .right(right_pad)
                .h(edge),
        );
    }
    if frame.bottom {
        outer = outer.child(
            resize_handle_base(RESIZE_BOTTOM_ID, WindowResizeEdge::Bottom, on_resize)
                .bottom(px(ZERO_PX))
                .left(left_pad)
                .right(right_pad)
                .h(edge),
        );
    }
    outer
}

fn add_vertical_edges(
    mut outer: Stateful<Div>,
    frame: ResizeFrame,
    on_resize: impl Fn(WindowResizeEdge, &mut Window) + Clone + 'static,
) -> Stateful<Div> {
    let edge = px(frame.edge_width);
    let top_pad = edge_pad(frame.top, frame.corner_width);
    let bottom_pad = edge_pad(frame.bottom, frame.corner_width);
    if frame.left {
        outer = outer.child(
            resize_handle_base(RESIZE_LEFT_ID, WindowResizeEdge::Left, on_resize.clone())
                .left(px(ZERO_PX))
                .top(top_pad)
                .bottom(bottom_pad)
                .w(edge),
        );
    }
    if frame.right {
        outer = outer.child(
            resize_handle_base(RESIZE_RIGHT_ID, WindowResizeEdge::Right, on_resize)
                .right(px(ZERO_PX))
                .top(top_pad)
                .bottom(bottom_pad)
                .w(edge),
        );
    }
    outer
}

fn edge_pad(adjacent_active: bool, corner_width: f32) -> Pixels {
    px(if adjacent_active {
        corner_width
    } else {
        ZERO_PX
    })
}

struct CornerSpec {
    active: bool,
    main_id: &'static str,
    side_id: &'static str,
    edge: WindowResizeEdge,
    is_top: bool,
    is_left: bool,
}

fn add_corners(
    mut outer: Stateful<Div>,
    frame: ResizeFrame,
    on_resize: impl Fn(WindowResizeEdge, &mut Window) + Clone + 'static,
) -> Stateful<Div> {
    let corners = [
        CornerSpec {
            active: frame.top && frame.left,
            main_id: RESIZE_TOP_LEFT_ID,
            side_id: RESIZE_TOP_LEFT_SIDE_ID,
            edge: WindowResizeEdge::TopLeft,
            is_top: true,
            is_left: true,
        },
        CornerSpec {
            active: frame.top && frame.right,
            main_id: RESIZE_TOP_RIGHT_ID,
            side_id: RESIZE_TOP_RIGHT_SIDE_ID,
            edge: WindowResizeEdge::TopRight,
            is_top: true,
            is_left: false,
        },
        CornerSpec {
            active: frame.bottom && frame.left,
            main_id: RESIZE_BOTTOM_LEFT_ID,
            side_id: RESIZE_BOTTOM_LEFT_SIDE_ID,
            edge: WindowResizeEdge::BottomLeft,
            is_top: false,
            is_left: true,
        },
        CornerSpec {
            active: frame.bottom && frame.right,
            main_id: RESIZE_BOTTOM_RIGHT_ID,
            side_id: RESIZE_BOTTOM_RIGHT_SIDE_ID,
            edge: WindowResizeEdge::BottomRight,
            is_top: false,
            is_left: false,
        },
    ];
    for spec in corners {
        if spec.active {
            let (horizontal, vertical) = corner_legs(spec, frame, on_resize.clone());
            outer = outer.child(horizontal).child(vertical);
        }
    }
    outer
}

fn corner_legs(
    spec: CornerSpec,
    frame: ResizeFrame,
    on_resize: impl Fn(WindowResizeEdge, &mut Window) + Clone + 'static,
) -> (Stateful<Div>, Stateful<Div>) {
    let edge_px = px(frame.edge_width);
    let corner_px = px(frame.corner_width);
    let leg_height = px((frame.corner_width - frame.edge_width).max(ZERO_PX));
    let mut horizontal = resize_handle_base(spec.main_id, spec.edge, on_resize.clone())
        .w(corner_px)
        .h(edge_px);
    let mut vertical = resize_handle_base(spec.side_id, spec.edge, on_resize)
        .w(edge_px)
        .h(leg_height);
    if spec.is_top {
        horizontal = horizontal.top(px(ZERO_PX));
        vertical = vertical.top(edge_px);
    } else {
        horizontal = horizontal.bottom(px(ZERO_PX));
        vertical = vertical.bottom(edge_px);
    }
    if spec.is_left {
        horizontal = horizontal.left(px(ZERO_PX));
        vertical = vertical.left(px(ZERO_PX));
    } else {
        horizontal = horizontal.right(px(ZERO_PX));
        vertical = vertical.right(px(ZERO_PX));
    }
    (horizontal, vertical)
}

fn resize_handle_base(
    id: &'static str,
    edge: WindowResizeEdge,
    on_resize: impl Fn(WindowResizeEdge, &mut Window) + Clone + 'static,
) -> Stateful<Div> {
    div()
        .id(id)
        .debug_selector(move || id.to_string())
        .absolute()
        .block_mouse_except_scroll()
        .cursor(gpui_cursor_style(edge))
        .on_mouse_down(MouseButton::Left, move |_event, window, cx| {
            on_resize(edge, window);
            cx.stop_propagation();
        })
}

fn gpui_cursor_style(edge: WindowResizeEdge) -> CursorStyle {
    match resize_cursor(edge) {
        ResizeCursor::UpDown => CursorStyle::ResizeUpDown,
        ResizeCursor::LeftRight => CursorStyle::ResizeLeftRight,
        ResizeCursor::UpLeftDownRight => CursorStyle::ResizeUpLeftDownRight,
        ResizeCursor::UpRightDownLeft => CursorStyle::ResizeUpRightDownLeft,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_finite_display_bounds_count_as_no_display() {
        let nan_bounds = Bounds::new(point(px(f32::NAN), px(0.0)), size(px(1920.0), px(1080.0)));
        let inf_bounds = Bounds::new(point(px(0.0), px(0.0)), size(px(f32::INFINITY), px(1080.0)));
        let zero_bounds = Bounds::new(point(px(0.0), px(0.0)), size(px(0.0), px(1080.0)));
        assert_eq!(display_rect_from_bounds(nan_bounds), None);
        assert_eq!(display_rect_from_bounds(inf_bounds), None);
        assert_eq!(display_rect_from_bounds(zero_bounds), None);
        assert_eq!(free_area_rect_from_bounds(nan_bounds), None);
        assert_eq!(free_area_rect_from_bounds(inf_bounds), None);
    }

    #[test]
    fn hidden_x11_window_keeps_settled_state_like_fullscreen() {
        let b = Bounds::new(point(px(0.0), px(0.0)), size(px(1280.0), px(800.0)));
        assert_eq!(
            window_bounds_kind(WindowBounds::Windowed(b), false, false),
            WindowBoundsKind::Fullscreen
        );
        assert_eq!(
            window_bounds_kind(WindowBounds::Windowed(b), true, true),
            WindowBoundsKind::Fullscreen
        );
        assert_eq!(
            window_bounds_kind(WindowBounds::Maximized(b), false, false),
            WindowBoundsKind::Maximized
        );
        assert_eq!(
            window_bounds_kind(WindowBounds::Windowed(b), false, true),
            WindowBoundsKind::Normal
        );
    }
}
