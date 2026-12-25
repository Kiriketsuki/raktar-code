//! Pure rules for top bar double click actions. Spec 08 B71 and A37.

pub const TOP_BAR_DOUBLE_CLICK_COUNT: usize = 2;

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
}
