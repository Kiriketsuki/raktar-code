//! Pure rules for top bar double click actions. Spec 08 B71 and A37.

pub const TOP_BAR_DOUBLE_CLICK_COUNT: usize = 2;
/// Pointer drag distance before a Linux top bar press starts a native window move.
pub const TOP_BAR_DRAG_THRESHOLD: f32 = 2.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TopBarPlatform {
    Windows,
    MacOs,
    Linux,
}

impl TopBarPlatform {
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TopBarDoubleClickAction {
    /// Windows handles WM_NCLBUTTONDBLCLK on HTCAPTION itself.
    SystemHandled,
    /// macOS runs the system double click action on title bars.
    MacOsTitlebarAction,
    /// Linux toggles the maximized state through GPUI.
    ZoomWindow,
}

/// Decide what a click on the top bar drag strip does.
pub const fn top_bar_double_click_action(
    platform: TopBarPlatform,
    click_count: usize,
    on_free_space: bool,
    overlay_open: bool,
) -> Option<TopBarDoubleClickAction> {
    if !on_free_space || overlay_open || click_count != TOP_BAR_DOUBLE_CLICK_COUNT {
        return None;
    }
    let action = match platform {
        TopBarPlatform::Windows => TopBarDoubleClickAction::SystemHandled,
        TopBarPlatform::MacOs => TopBarDoubleClickAction::MacOsTitlebarAction,
        TopBarPlatform::Linux => TopBarDoubleClickAction::ZoomWindow,
    };
    Some(action)
}

/// Decide whether a single top bar press starts a move right away or waits for pointer drag.
pub const fn starts_window_move_on_press(platform: TopBarPlatform) -> bool {
    !matches!(platform, TopBarPlatform::Linux)
}

/// Decide whether pointer movement from a top bar press crosses the drag threshold.
pub fn exceeds_window_drag_threshold(dx: f32, dy: f32) -> bool {
    dx.abs() >= TOP_BAR_DRAG_THRESHOLD || dy.abs() >= TOP_BAR_DRAG_THRESHOLD
}

/// Per-window pointer press state for starting Linux top bar moves on drag.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct TopBarDragState {
    press_origin: Option<(f32, f32)>,
}

impl TopBarDragState {
    pub const fn new() -> Self {
        Self { press_origin: None }
    }

    pub fn clear(&mut self) {
        self.press_origin = None;
    }

    pub fn begin(&mut self, x: f32, y: f32) {
        self.press_origin = Some((x, y));
    }

    pub const fn is_armed(&self) -> bool {
        self.press_origin.is_some()
    }

    pub fn check_move(&mut self, x: f32, y: f32, left_pressed: bool, overlay_open: bool) -> bool {
        if overlay_open || !left_pressed {
            self.press_origin = None;
            return false;
        }
        let Some((ox, oy)) = self.press_origin else {
            return false;
        };
        if exceeds_window_drag_threshold(x - ox, y - oy) {
            self.press_origin = None;
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn b71_a37_double_click_on_free_space_maps_per_platform() {
        assert_eq!(
            top_bar_double_click_action(TopBarPlatform::Windows, 2, true, false),
            Some(TopBarDoubleClickAction::SystemHandled)
        );
        assert_eq!(
            top_bar_double_click_action(TopBarPlatform::MacOs, 2, true, false),
            Some(TopBarDoubleClickAction::MacOsTitlebarAction)
        );
        assert_eq!(
            top_bar_double_click_action(TopBarPlatform::Linux, 2, true, false),
            Some(TopBarDoubleClickAction::ZoomWindow)
        );
    }

    #[test]
    fn b71_non_double_clicks_do_nothing() {
        for platform in [
            TopBarPlatform::Windows,
            TopBarPlatform::MacOs,
            TopBarPlatform::Linux,
        ] {
            for count in [0, 1, 3] {
                assert_eq!(
                    top_bar_double_click_action(platform, count, true, false),
                    None
                );
            }
        }
    }

    #[test]
    fn b71_controls_and_open_overlay_ignore_double_click() {
        for platform in [
            TopBarPlatform::Windows,
            TopBarPlatform::MacOs,
            TopBarPlatform::Linux,
        ] {
            assert_eq!(
                top_bar_double_click_action(platform, TOP_BAR_DOUBLE_CLICK_COUNT, false, false),
                None
            );
            assert_eq!(
                top_bar_double_click_action(platform, TOP_BAR_DOUBLE_CLICK_COUNT, true, true),
                None
            );
            assert_eq!(
                top_bar_double_click_action(platform, TOP_BAR_DOUBLE_CLICK_COUNT, false, true),
                None
            );
        }
    }

    #[test]
    fn b71_linux_waits_for_drag_threshold_before_starting_window_move() {
        assert!(starts_window_move_on_press(TopBarPlatform::Windows));
        assert!(starts_window_move_on_press(TopBarPlatform::MacOs));
        assert!(!starts_window_move_on_press(TopBarPlatform::Linux));
        assert!(!exceeds_window_drag_threshold(0.0, 0.0));
        assert!(!exceeds_window_drag_threshold(1.9, -1.9));
        assert!(exceeds_window_drag_threshold(TOP_BAR_DRAG_THRESHOLD, 0.0));
        assert!(exceeds_window_drag_threshold(0.0, -TOP_BAR_DRAG_THRESHOLD));

        let mut state = TopBarDragState::new();
        state.begin(100.0, 18.0);
        assert!(state.is_armed());
        assert!(!state.check_move(101.0, 18.0, true, false));
        assert!(state.is_armed());
        assert!(state.check_move(100.0, 40.0, true, false));
        assert!(!state.is_armed());

        state.begin(100.0, 18.0);
        assert!(!state.check_move(120.0, 18.0, true, true));
        assert!(!state.is_armed());
        assert!(!state.check_move(140.0, 18.0, true, false));
    }
}
