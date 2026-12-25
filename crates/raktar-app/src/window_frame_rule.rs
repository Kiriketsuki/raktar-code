//! Pure rules for Linux window buttons and resize edges. Spec 08 B74, B75, A5 and A39.

pub const CLIENT_RESIZE_INSET: f32 = 8.0;
pub const CLIENT_RESIZE_CORNER: f32 = 16.0;
pub const WAYLAND_SERVER_RESIZE_EDGE: f32 = 4.0;
pub const WAYLAND_SERVER_RESIZE_CORNER: f32 = 12.0;
pub const CLIENT_FRAME_BORDER_WIDTH: f32 = 1.0;

const NO_INSET: f32 = 0.0;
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
    ClientInset,
    WaylandServerFrame,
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
        edge_width: NO_INSET,
        corner_width: NO_INSET,
        top: false,
        bottom: false,
        left: false,
        right: false,
    };

    pub const fn has_any_edge(&self) -> bool {
        self.top || self.bottom || self.left || self.right
    }

    pub const fn top_inset(&self) -> f32 {
        if self.top { self.edge_width } else { NO_INSET }
    }

    pub const fn bottom_inset(&self) -> f32 {
        if self.bottom {
            self.edge_width
        } else {
            NO_INSET
        }
    }

    pub const fn left_inset(&self) -> f32 {
        if self.left { self.edge_width } else { NO_INSET }
    }

    pub const fn right_inset(&self) -> f32 {
        if self.right {
            self.edge_width
        } else {
            NO_INSET
        }
    }

    pub fn horizontal_inset(&self) -> f32 {
        self.left_inset() + self.right_inset()
    }

    pub fn vertical_inset(&self) -> f32 {
        self.top_inset() + self.bottom_inset()
    }

    pub fn content_horizontal_inset(&self) -> f32 {
        let borders = side_border(self.left) + side_border(self.right);
        self.horizontal_inset() + borders
    }

    pub fn content_vertical_inset(&self) -> f32 {
        let borders = side_border(self.top) + side_border(self.bottom);
        self.vertical_inset() + borders
    }

    pub const fn client_inset(&self) -> f32 {
        if matches!(self.kind, ResizeFrameKind::ClientInset) && self.has_any_edge() {
            self.edge_width
        } else {
            NO_INSET
        }
    }
}

const fn side_border(active: bool) -> f32 {
    if active {
        CLIENT_FRAME_BORDER_WIDTH
    } else {
        NO_INSET
    }
}

/// Compute the resize frame for Linux windows that draw their own buttons.
pub const fn resize_frame(
    system: WindowSystem,
    decorations: FrameDecorations,
    maximized: bool,
) -> ResizeFrame {
    if maximized {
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
                    kind: ResizeFrameKind::ClientInset,
                    edge_width: CLIENT_RESIZE_INSET,
                    corner_width: CLIENT_RESIZE_CORNER,
                    top: !tiling.top,
                    bottom: !tiling.bottom,
                    left: !tiling.left,
                    right: !tiling.right,
                }
            }
        }
        (WindowSystem::Wayland, FrameDecorations::Server) => ResizeFrame {
            kind: ResizeFrameKind::WaylandServerFrame,
            edge_width: WAYLAND_SERVER_RESIZE_EDGE,
            corner_width: WAYLAND_SERVER_RESIZE_CORNER,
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
    if !frame.has_any_edge() || frame.edge_width <= NO_INSET {
        return None;
    }
    if !x.is_finite() || !y.is_finite() || !width.is_finite() || !height.is_finite() {
        return None;
    }
    if width <= NO_INSET || height <= NO_INSET || x < NO_INSET || y < NO_INSET {
        return None;
    }
    if x >= width || y >= height {
        return None;
    }
    let inner_left = frame.left_inset();
    let inner_right = width - frame.right_inset();
    let inner_top = frame.top_inset();
    let inner_bottom = height - frame.bottom_inset();
    if x >= inner_left && x < inner_right && y >= inner_top && y < inner_bottom {
        return None;
    }
    let corner = frame
        .corner_width
        .min(width * HALF_FACTOR)
        .min(height * HALF_FACTOR);
    let in_top = frame.top && y < inner_top;
    let in_bottom = frame.bottom && y >= inner_bottom;
    let in_left = frame.left && x < inner_left;
    let in_right = frame.right && x >= inner_right;
    let near_left = x < corner;
    let near_right = x >= width - corner;
    let near_top = y < corner;
    let near_bottom = y >= height - corner;
    pick_corner(
        frame,
        (in_top, in_bottom, in_left, in_right),
        (near_top, near_bottom, near_left, near_right),
    )
    .or_else(|| pick_edge(in_top, in_bottom, in_left, in_right))
}

fn pick_corner(
    frame: ResizeFrame,
    edges: (bool, bool, bool, bool),
    corners: (bool, bool, bool, bool),
) -> Option<WindowResizeEdge> {
    let (in_top, in_bottom, in_left, in_right) = edges;
    let (near_top, near_bottom, near_left, near_right) = corners;
    if frame.top && frame.left && ((in_top && near_left) || (in_left && near_top)) {
        Some(WindowResizeEdge::TopLeft)
    } else if frame.top && frame.right && ((in_top && near_right) || (in_right && near_top)) {
        Some(WindowResizeEdge::TopRight)
    } else if frame.bottom && frame.left && ((in_bottom && near_left) || (in_left && near_bottom)) {
        Some(WindowResizeEdge::BottomLeft)
    } else if frame.bottom
        && frame.right
        && ((in_bottom && near_right) || (in_right && near_bottom))
    {
        Some(WindowResizeEdge::BottomRight)
    } else {
        None
    }
}

fn pick_edge(
    in_top: bool,
    in_bottom: bool,
    in_left: bool,
    in_right: bool,
) -> Option<WindowResizeEdge> {
    if in_top {
        Some(WindowResizeEdge::Top)
    } else if in_bottom {
        Some(WindowResizeEdge::Bottom)
    } else if in_left {
        Some(WindowResizeEdge::Left)
    } else if in_right {
        Some(WindowResizeEdge::Right)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client_untiled() -> FrameDecorations {
        FrameDecorations::Client {
            tiling: FrameTiling::default(),
        }
    }

    fn client_tiled() -> FrameDecorations {
        FrameDecorations::Client {
            tiling: FrameTiling::tiled(),
        }
    }

    #[test]
    fn b74_a5_window_buttons_layout_covers_all_systems_and_decorations() {
        let systems = [
            WindowSystem::Windows,
            WindowSystem::MacOs,
            WindowSystem::X11,
            WindowSystem::Wayland,
        ];
        for system in systems {
            for decorations in [FrameDecorations::Server, client_untiled()] {
                let layout = window_buttons_layout(system, decorations);
                match (system, decorations) {
                    (WindowSystem::X11, FrameDecorations::Server) => {
                        assert!(!layout.show_own_buttons);
                        assert!(!layout.reserve_button_space);
                        assert!(!layout.reserve_macos_traffic_lights);
                    }
                    (WindowSystem::MacOs, _) => {
                        assert!(!layout.show_own_buttons);
                        assert!(!layout.reserve_button_space);
                        assert!(layout.reserve_macos_traffic_lights);
                    }
                    (WindowSystem::Windows, _)
                    | (WindowSystem::X11, FrameDecorations::Client { .. })
                    | (WindowSystem::Wayland, _) => {
                        assert!(layout.show_own_buttons);
                        assert!(layout.reserve_button_space);
                        assert!(!layout.reserve_macos_traffic_lights);
                    }
                }
            }
        }
        assert_eq!(
            default_window_buttons_layout(TargetOs::MacOs),
            MACOS_BUTTONS_LAYOUT
        );
        assert_eq!(
            default_window_buttons_layout(TargetOs::Windows),
            OWN_BUTTONS_LAYOUT
        );
        assert_eq!(
            default_window_buttons_layout(TargetOs::Linux),
            OWN_BUTTONS_LAYOUT
        );
    }

    #[test]
    fn b75_a39_resize_frame_is_off_for_windows_macos_x11_server_and_maximized() {
        assert_eq!(
            resize_frame(WindowSystem::Windows, client_untiled(), false),
            ResizeFrame::NONE
        );
        assert_eq!(
            resize_frame(WindowSystem::Windows, FrameDecorations::Server, false),
            ResizeFrame::NONE
        );
        assert_eq!(
            resize_frame(WindowSystem::MacOs, client_untiled(), false),
            ResizeFrame::NONE
        );
        assert_eq!(
            resize_frame(WindowSystem::MacOs, FrameDecorations::Server, false),
            ResizeFrame::NONE
        );
        assert_eq!(
            resize_frame(WindowSystem::X11, FrameDecorations::Server, false),
            ResizeFrame::NONE
        );
        assert_eq!(
            resize_frame(WindowSystem::X11, client_untiled(), true),
            ResizeFrame::NONE
        );
        assert_eq!(
            resize_frame(WindowSystem::X11, client_tiled(), false),
            ResizeFrame::NONE
        );
        assert_eq!(
            resize_frame(WindowSystem::Wayland, client_tiled(), false),
            ResizeFrame::NONE
        );
        assert_eq!(
            resize_frame(WindowSystem::Wayland, client_untiled(), true),
            ResizeFrame::NONE
        );
        assert_eq!(
            resize_frame(WindowSystem::Wayland, FrameDecorations::Server, true),
            ResizeFrame::NONE
        );
    }

    #[test]
    fn b75_a39_resize_frame_enables_untiled_linux_edges_and_wayland_server() {
        let x11_client = resize_frame(WindowSystem::X11, client_untiled(), false);
        assert_eq!(x11_client.kind, ResizeFrameKind::ClientInset);
        assert_eq!(x11_client.edge_width, CLIENT_RESIZE_INSET);
        assert_eq!(x11_client.corner_width, CLIENT_RESIZE_CORNER);
        assert_eq!(x11_client.client_inset(), CLIENT_RESIZE_INSET);
        assert!(x11_client.top && x11_client.bottom && x11_client.left && x11_client.right);
        assert_eq!(
            resize_frame(WindowSystem::Wayland, client_untiled(), false),
            x11_client
        );

        let partial = FrameDecorations::Client {
            tiling: FrameTiling {
                top: false,
                left: true,
                right: false,
                bottom: true,
            },
        };
        let x11_partial = resize_frame(WindowSystem::X11, partial, false);
        assert_eq!(x11_partial.kind, ResizeFrameKind::ClientInset);
        assert!(x11_partial.top && !x11_partial.left && x11_partial.right && !x11_partial.bottom);
        assert_eq!(x11_partial.horizontal_inset(), CLIENT_RESIZE_INSET);
        assert_eq!(x11_partial.vertical_inset(), CLIENT_RESIZE_INSET);
        assert_eq!(
            x11_partial.content_horizontal_inset(),
            CLIENT_RESIZE_INSET + CLIENT_FRAME_BORDER_WIDTH
        );

        let wayland_server = resize_frame(WindowSystem::Wayland, FrameDecorations::Server, false);
        assert_eq!(wayland_server.kind, ResizeFrameKind::WaylandServerFrame);
        assert_eq!(wayland_server.edge_width, WAYLAND_SERVER_RESIZE_EDGE);
        assert_eq!(wayland_server.corner_width, WAYLAND_SERVER_RESIZE_CORNER);
        assert_eq!(wayland_server.client_inset(), 0.0);
        assert!(
            wayland_server.top
                && wayland_server.bottom
                && wayland_server.left
                && wayland_server.right
        );
    }

    #[test]
    fn b75_a39_resize_edge_at_identifies_all_four_edges_and_four_corners() {
        let (w, h) = (800.0, 600.0);
        let frame = resize_frame(WindowSystem::X11, client_untiled(), false);
        let cases = [
            ((400.0, 4.0), WindowResizeEdge::Top),
            ((16.0, 4.0), WindowResizeEdge::Top),
            ((400.0, h - 4.0), WindowResizeEdge::Bottom),
            ((4.0, 300.0), WindowResizeEdge::Left),
            ((w - 4.0, 300.0), WindowResizeEdge::Right),
            ((12.0, 4.0), WindowResizeEdge::TopLeft),
            ((4.0, 12.0), WindowResizeEdge::TopLeft),
            ((w - 12.0, 4.0), WindowResizeEdge::TopRight),
            ((w - 4.0, 12.0), WindowResizeEdge::TopRight),
            ((12.0, h - 4.0), WindowResizeEdge::BottomLeft),
            ((4.0, h - 12.0), WindowResizeEdge::BottomLeft),
            ((w - 12.0, h - 4.0), WindowResizeEdge::BottomRight),
            ((w - 4.0, h - 12.0), WindowResizeEdge::BottomRight),
        ];
        for ((x, y), expected) in cases {
            assert_eq!(
                resize_edge_at(x, y, w, h, frame),
                Some(expected),
                "point ({x}, {y})"
            );
        }
    }

    #[test]
    fn b75_a39_resize_edge_at_leaves_inner_content_tiled_and_maximized_free() {
        let (w, h) = (800.0, 600.0);
        let frame = resize_frame(WindowSystem::X11, client_untiled(), false);
        assert_eq!(
            resize_edge_at(w - CLIENT_RESIZE_INSET - 1.0, 300.0, w, h, frame),
            None
        );
        assert_eq!(
            resize_edge_at(CLIENT_RESIZE_INSET, CLIENT_RESIZE_INSET, w, h, frame),
            None
        );
        let tiled_left = resize_frame(
            WindowSystem::X11,
            FrameDecorations::Client {
                tiling: FrameTiling {
                    top: false,
                    left: true,
                    right: false,
                    bottom: false,
                },
            },
            false,
        );
        assert_eq!(resize_edge_at(2.0, 300.0, w, h, tiled_left), None);
        assert_eq!(
            resize_edge_at(2.0, 2.0, w, h, tiled_left),
            Some(WindowResizeEdge::Top)
        );
        let maximized = resize_frame(WindowSystem::Wayland, client_untiled(), true);
        assert_eq!(resize_edge_at(w - 1.0, 0.0, w, h, maximized), None);
        assert_eq!(resize_edge_at(f32::NAN, 0.0, w, h, frame), None);
        assert_eq!(resize_edge_at(w, 100.0, w, h, frame), None);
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

    #[test]
    fn b74_runtime_window_system_maps_compositor_names() {
        assert_eq!(
            runtime_window_system(TargetOs::Windows, ""),
            Some(WindowSystem::Windows)
        );
        assert_eq!(
            runtime_window_system(TargetOs::Windows, "X11"),
            Some(WindowSystem::Windows)
        );
        assert_eq!(
            runtime_window_system(TargetOs::MacOs, ""),
            Some(WindowSystem::MacOs)
        );
        assert_eq!(
            runtime_window_system(TargetOs::Linux, "X11"),
            Some(WindowSystem::X11)
        );
        assert_eq!(
            runtime_window_system(TargetOs::Linux, "Wayland"),
            Some(WindowSystem::Wayland)
        );
        assert_eq!(runtime_window_system(TargetOs::Linux, ""), None);
        assert_eq!(runtime_window_system(TargetOs::Linux, "unknown"), None);
    }
}
