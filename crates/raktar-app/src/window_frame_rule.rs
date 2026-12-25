//! Pure rules for Linux window buttons and inner resize edges. Spec 08 B74, B75, A5 and A39.

pub const RESIZE_EDGE_WIDTH: f32 = 4.0;
pub const RESIZE_CORNER_WIDTH: f32 = 12.0;
pub const FRAME_BORDER_WIDTH: f32 = 1.0;

const NO_EDGE: f32 = 0.0;
const HALF_FACTOR: f32 = 0.5;
const COMPOSITOR_X11: &str = "X11";
const COMPOSITOR_WAYLAND: &str = "Wayland";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowSystem {
    Windows,
    MacOs,
    X11,
    Wayland,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetOs {
    Windows,
    MacOs,
    Linux,
}

impl TargetOs {
    pub const fn current() -> Self {
        if cfg!(target_os = "windows") {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::MacOs
        } else {
            Self::Linux
        }
    }
}

/// Resolve the active window system from the OS and compositor name.
pub fn runtime_window_system(os: TargetOs, compositor_name: &str) -> Option<WindowSystem> {
    match os {
        TargetOs::Windows => Some(WindowSystem::Windows),
        TargetOs::MacOs => Some(WindowSystem::MacOs),
        TargetOs::Linux => match compositor_name {
            COMPOSITOR_X11 => Some(WindowSystem::X11),
            COMPOSITOR_WAYLAND => Some(WindowSystem::Wayland),
            _ => None,
        },
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FrameTiling {
    pub top: bool,
    pub left: bool,
    pub right: bool,
    pub bottom: bool,
}

impl FrameTiling {
    pub const fn tiled() -> Self {
        Self {
            top: true,
            left: true,
            right: true,
            bottom: true,
        }
    }

    pub const fn is_all_tiled(&self) -> bool {
        self.top && self.left && self.right && self.bottom
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameDecorations {
    Server,
    Client { tiling: FrameTiling },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowButtonsLayout {
    pub show_own_buttons: bool,
    pub reserve_button_space: bool,
    pub reserve_macos_traffic_lights: bool,
}

const OWN_BUTTONS_LAYOUT: WindowButtonsLayout = WindowButtonsLayout {
    show_own_buttons: true,
    reserve_button_space: true,
    reserve_macos_traffic_lights: false,
};

const MACOS_BUTTONS_LAYOUT: WindowButtonsLayout = WindowButtonsLayout {
    show_own_buttons: false,
    reserve_button_space: false,
    reserve_macos_traffic_lights: true,
};

const NO_BUTTONS_LAYOUT: WindowButtonsLayout = WindowButtonsLayout {
    show_own_buttons: false,
    reserve_button_space: false,
    reserve_macos_traffic_lights: false,
};

/// Decide which window buttons show and what space the top bar reserves.
pub const fn window_buttons_layout(
    system: WindowSystem,
    decorations: FrameDecorations,
) -> WindowButtonsLayout {
    match (system, decorations) {
        (WindowSystem::MacOs, _) => MACOS_BUTTONS_LAYOUT,
        (WindowSystem::X11, FrameDecorations::Server) => NO_BUTTONS_LAYOUT,
        (WindowSystem::Windows, _)
        | (WindowSystem::X11, FrameDecorations::Client { .. })
        | (WindowSystem::Wayland, _) => OWN_BUTTONS_LAYOUT,
    }
}

/// Fallback button layout when no runtime compositor name is present.
pub const fn default_window_buttons_layout(os: TargetOs) -> WindowButtonsLayout {
    match os {
        TargetOs::MacOs => MACOS_BUTTONS_LAYOUT,
        TargetOs::Windows | TargetOs::Linux => OWN_BUTTONS_LAYOUT,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResizeFrameKind {
    None,
    Overlay,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResizeFrame {
    pub kind: ResizeFrameKind,
    pub edge_width: f32,
    pub corner_width: f32,
    pub top: bool,
    pub bottom: bool,
    pub left: bool,
    pub right: bool,
}

impl ResizeFrame {
    pub const NONE: Self = Self {
        kind: ResizeFrameKind::None,
        edge_width: NO_EDGE,
        corner_width: NO_EDGE,
        top: false,
        bottom: false,
        left: false,
        right: false,
    };

    pub const fn has_any_edge(&self) -> bool {
        self.top || self.bottom || self.left || self.right
    }
}

/// Compute the inner resize overlay for Linux windows that draw their own buttons.
pub const fn resize_frame(
    system: WindowSystem,
    decorations: FrameDecorations,
    maximized: bool,
    fullscreen: bool,
) -> ResizeFrame {
    if maximized || fullscreen {
        return ResizeFrame::NONE;
    }
    match (system, decorations) {
        (WindowSystem::Windows | WindowSystem::MacOs, _)
        | (WindowSystem::X11, FrameDecorations::Server) => ResizeFrame::NONE,
        (WindowSystem::X11 | WindowSystem::Wayland, FrameDecorations::Client { tiling }) => {
            if tiling.is_all_tiled() {
                ResizeFrame::NONE
            } else {
                ResizeFrame {
                    kind: ResizeFrameKind::Overlay,
                    edge_width: RESIZE_EDGE_WIDTH,
                    corner_width: RESIZE_CORNER_WIDTH,
                    top: !tiling.top,
                    bottom: !tiling.bottom,
                    left: !tiling.left,
                    right: !tiling.right,
                }
            }
        }
        (WindowSystem::Wayland, FrameDecorations::Server) => ResizeFrame {
            kind: ResizeFrameKind::Overlay,
            edge_width: RESIZE_EDGE_WIDTH,
            corner_width: RESIZE_CORNER_WIDTH,
            top: true,
            bottom: true,
            left: true,
            right: true,
        },
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowResizeEdge {
    Top,
    TopRight,
    Right,
    BottomRight,
    Bottom,
    BottomLeft,
    Left,
    TopLeft,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResizeCursor {
    UpDown,
    LeftRight,
    UpLeftDownRight,
    UpRightDownLeft,
}

/// Map each resize edge or corner to its matching pointer cursor shape.
pub const fn resize_cursor(edge: WindowResizeEdge) -> ResizeCursor {
    match edge {
        WindowResizeEdge::Top | WindowResizeEdge::Bottom => ResizeCursor::UpDown,
        WindowResizeEdge::Left | WindowResizeEdge::Right => ResizeCursor::LeftRight,
        WindowResizeEdge::TopLeft | WindowResizeEdge::BottomRight => ResizeCursor::UpLeftDownRight,
        WindowResizeEdge::TopRight | WindowResizeEdge::BottomLeft => ResizeCursor::UpRightDownLeft,
    }
}

/// Find the resize edge at a window point, leaving the inner content area free.
pub fn resize_edge_at(
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    frame: ResizeFrame,
) -> Option<WindowResizeEdge> {
    if !frame.has_any_edge() || frame.edge_width <= NO_EDGE {
        return None;
    }
    if !x.is_finite() || !y.is_finite() || !width.is_finite() || !height.is_finite() {
        return None;
    }
    if width <= NO_EDGE
        || height <= NO_EDGE
        || x < NO_EDGE
        || y < NO_EDGE
        || x > width
        || y > height
    {
        return None;
    }
    let edge = frame
        .edge_width
        .min(width * HALF_FACTOR)
        .min(height * HALF_FACTOR);
    let corner = frame
        .corner_width
        .max(edge)
        .min(width * HALF_FACTOR)
        .min(height * HALF_FACTOR);
    match_resize_edge(x, y, width, height, frame, edge, corner)
}

fn match_resize_edge(
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    frame: ResizeFrame,
    edge: f32,
    corner: f32,
) -> Option<WindowResizeEdge> {
    let on_top = frame.top && y < edge;
    let on_bottom = frame.bottom && y >= height - edge;
    let on_left = frame.left && x < edge;
    let on_right = frame.right && x >= width - edge;
    if !on_top && !on_bottom && !on_left && !on_right {
        return None;
    }
    let near_top = frame.top && y < corner;
    let near_bottom = frame.bottom && y >= height - corner;
    let near_left = frame.left && x < corner;
    let near_right = frame.right && x >= width - corner;
    match (on_top, on_bottom, on_left, on_right) {
        (true, _, _, _) if near_left => Some(WindowResizeEdge::TopLeft),
        (true, _, _, _) if near_right => Some(WindowResizeEdge::TopRight),
        (true, _, _, _) => Some(WindowResizeEdge::Top),
        (_, true, _, _) if near_left => Some(WindowResizeEdge::BottomLeft),
        (_, true, _, _) if near_right => Some(WindowResizeEdge::BottomRight),
        (_, true, _, _) => Some(WindowResizeEdge::Bottom),
        (_, _, true, _) if near_top => Some(WindowResizeEdge::TopLeft),
        (_, _, true, _) if near_bottom => Some(WindowResizeEdge::BottomLeft),
        (_, _, true, _) => Some(WindowResizeEdge::Left),
        (_, _, _, true) if near_top => Some(WindowResizeEdge::TopRight),
        (_, _, _, true) if near_bottom => Some(WindowResizeEdge::BottomRight),
        (_, _, _, true) => Some(WindowResizeEdge::Right),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const UNTILE: FrameDecorations = FrameDecorations::Client {
        tiling: FrameTiling {
            top: false,
            left: false,
            right: false,
            bottom: false,
        },
    };

    #[test]
    fn b74_window_buttons_follow_system_and_decorations() {
        assert_eq!(
            window_buttons_layout(WindowSystem::X11, FrameDecorations::Server),
            NO_BUTTONS_LAYOUT
        );
        assert_eq!(
            window_buttons_layout(WindowSystem::X11, UNTILE),
            OWN_BUTTONS_LAYOUT
        );
        assert_eq!(
            window_buttons_layout(WindowSystem::Wayland, FrameDecorations::Server),
            OWN_BUTTONS_LAYOUT
        );
        assert_eq!(
            window_buttons_layout(WindowSystem::Wayland, UNTILE),
            OWN_BUTTONS_LAYOUT
        );
        assert_eq!(
            window_buttons_layout(WindowSystem::Windows, FrameDecorations::Server),
            OWN_BUTTONS_LAYOUT
        );
        assert_eq!(
            window_buttons_layout(WindowSystem::MacOs, FrameDecorations::Server),
            MACOS_BUTTONS_LAYOUT
        );
    }

    #[test]
    fn b74_runtime_window_system_maps_compositors_and_defaults() {
        assert_eq!(
            runtime_window_system(TargetOs::Linux, "X11"),
            Some(WindowSystem::X11)
        );
        assert_eq!(
            runtime_window_system(TargetOs::Linux, "Wayland"),
            Some(WindowSystem::Wayland)
        );
        assert_eq!(runtime_window_system(TargetOs::Linux, ""), None);
        assert_eq!(
            runtime_window_system(TargetOs::Windows, ""),
            Some(WindowSystem::Windows)
        );
        assert_eq!(
            runtime_window_system(TargetOs::MacOs, ""),
            Some(WindowSystem::MacOs)
        );
        assert_eq!(
            default_window_buttons_layout(TargetOs::Linux),
            OWN_BUTTONS_LAYOUT
        );
        assert_eq!(
            default_window_buttons_layout(TargetOs::MacOs),
            MACOS_BUTTONS_LAYOUT
        );
    }

    #[test]
    fn b75_resize_frame_disables_edges_when_maximized_fullscreen_or_tiled() {
        assert_eq!(
            resize_frame(WindowSystem::Windows, UNTILE, false, false),
            ResizeFrame::NONE
        );
        assert_eq!(
            resize_frame(WindowSystem::MacOs, UNTILE, false, false),
            ResizeFrame::NONE
        );
        assert_eq!(
            resize_frame(WindowSystem::X11, FrameDecorations::Server, false, false),
            ResizeFrame::NONE
        );
        assert_eq!(
            resize_frame(WindowSystem::X11, UNTILE, true, false),
            ResizeFrame::NONE
        );
        assert_eq!(
            resize_frame(WindowSystem::X11, UNTILE, false, true),
            ResizeFrame::NONE
        );
        assert_eq!(
            resize_frame(WindowSystem::Wayland, FrameDecorations::Server, false, true),
            ResizeFrame::NONE
        );
        let tiled = FrameDecorations::Client {
            tiling: FrameTiling::tiled(),
        };
        assert_eq!(
            resize_frame(WindowSystem::Wayland, tiled, false, false),
            ResizeFrame::NONE
        );
    }

    #[test]
    fn b75_resize_frame_enables_overlay_on_untiled_edges_only() {
        let partial = FrameDecorations::Client {
            tiling: FrameTiling {
                top: true,
                right: true,
                left: false,
                bottom: false,
            },
        };
        let frame = resize_frame(WindowSystem::X11, partial, false, false);
        assert_eq!(frame.kind, ResizeFrameKind::Overlay);
        assert_eq!(frame.edge_width, RESIZE_EDGE_WIDTH);
        assert_eq!(frame.corner_width, RESIZE_CORNER_WIDTH);
        assert!(!frame.top && !frame.right && frame.left && frame.bottom);

        let wl_server = resize_frame(
            WindowSystem::Wayland,
            FrameDecorations::Server,
            false,
            false,
        );
        assert_eq!(wl_server.kind, ResizeFrameKind::Overlay);
        assert!(wl_server.top && wl_server.bottom && wl_server.left && wl_server.right);
    }

    #[test]
    fn b75_a39_resize_edge_at_maps_edges_corners_and_leaves_inner_content_free() {
        let frame = resize_frame(WindowSystem::X11, UNTILE, false, false);
        assert_eq!(
            resize_edge_at(1.0, 1.0, 800.0, 600.0, frame),
            Some(WindowResizeEdge::TopLeft)
        );
        assert_eq!(
            resize_edge_at(799.0, 1.0, 800.0, 600.0, frame),
            Some(WindowResizeEdge::TopRight)
        );
        assert_eq!(
            resize_edge_at(1.0, 599.0, 800.0, 600.0, frame),
            Some(WindowResizeEdge::BottomLeft)
        );
        assert_eq!(
            resize_edge_at(799.0, 599.0, 800.0, 600.0, frame),
            Some(WindowResizeEdge::BottomRight)
        );
        assert_eq!(
            resize_edge_at(400.0, 2.0, 800.0, 600.0, frame),
            Some(WindowResizeEdge::Top)
        );
        assert_eq!(
            resize_edge_at(400.0, 598.0, 800.0, 600.0, frame),
            Some(WindowResizeEdge::Bottom)
        );
        assert_eq!(
            resize_edge_at(2.0, 300.0, 800.0, 600.0, frame),
            Some(WindowResizeEdge::Left)
        );
        assert_eq!(
            resize_edge_at(798.0, 300.0, 800.0, 600.0, frame),
            Some(WindowResizeEdge::Right)
        );
        assert_eq!(resize_edge_at(795.0, 300.0, 800.0, 600.0, frame), None);
        assert_eq!(resize_edge_at(f32::NAN, 2.0, 800.0, 600.0, frame), None);
    }

    #[test]
    fn b75_resize_cursor_matches_every_edge() {
        assert_eq!(resize_cursor(WindowResizeEdge::Top), ResizeCursor::UpDown);
        assert_eq!(
            resize_cursor(WindowResizeEdge::Bottom),
            ResizeCursor::UpDown
        );
        assert_eq!(
            resize_cursor(WindowResizeEdge::Left),
            ResizeCursor::LeftRight
        );
        assert_eq!(
            resize_cursor(WindowResizeEdge::Right),
            ResizeCursor::LeftRight
        );
        assert_eq!(
            resize_cursor(WindowResizeEdge::TopLeft),
            ResizeCursor::UpLeftDownRight
        );
        assert_eq!(
            resize_cursor(WindowResizeEdge::BottomRight),
            ResizeCursor::UpLeftDownRight
        );
        assert_eq!(
            resize_cursor(WindowResizeEdge::TopRight),
            ResizeCursor::UpRightDownLeft
        );
        assert_eq!(
            resize_cursor(WindowResizeEdge::BottomLeft),
            ResizeCursor::UpRightDownLeft
        );
    }
}
