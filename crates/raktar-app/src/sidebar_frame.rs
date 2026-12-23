//! Pure sidebar frame model of spec 08 B21 to B25, B52, B53 and spec 14.

use crate::theme::SIDEBAR_DOCK_MIN_WIDTH;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SidebarMode {
    Nothing,
    Docked,
    Overlay,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlPlace {
    TopBarLeft,
    Hidden,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SidebarFrameView {
    pub sidebar: SidebarMode,
    pub control: ControlPlace,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SidebarFrame {
    width: i32,
    saved_open: bool,
    overlay_open: bool,
    has_sidebar: bool,
}

impl SidebarFrame {
    pub fn new(width: i32, saved_open: bool, has_sidebar: bool) -> Self {
        Self {
            width,
            saved_open,
            overlay_open: false,
            has_sidebar,
        }
    }

    pub fn width(&self) -> i32 {
        self.width
    }

    pub fn saved_open(&self) -> bool {
        self.saved_open
    }

    pub fn overlay_open(&self) -> bool {
        self.overlay_open
    }

    pub fn has_sidebar(&self) -> bool {
        self.has_sidebar
    }

    pub fn is_wide(&self) -> bool {
        self.width >= SIDEBAR_DOCK_MIN_WIDTH
    }

    pub fn view(&self) -> SidebarFrameView {
        let sidebar = if !self.has_sidebar {
            SidebarMode::Nothing
        } else if self.is_wide() {
            if self.saved_open {
                SidebarMode::Docked
            } else {
                SidebarMode::Nothing
            }
        } else if self.overlay_open {
            SidebarMode::Overlay
        } else {
            SidebarMode::Nothing
        };
        let control = if !self.has_sidebar || self.overlay_open {
            ControlPlace::Hidden
        } else {
            ControlPlace::TopBarLeft
        };
        SidebarFrameView { sidebar, control }
    }

    /// Toggle the frame. The value is the new saved state for a wide window only.
    pub fn toggle(self) -> (Self, Option<bool>) {
        if !self.has_sidebar {
            return (self, None);
        }
        if self.is_wide() {
            let saved_open = !self.saved_open;
            (
                Self {
                    saved_open,
                    overlay_open: false,
                    ..self
                },
                Some(saved_open),
            )
        } else {
            (
                Self {
                    overlay_open: !self.overlay_open,
                    ..self
                },
                None,
            )
        }
    }

    /// Apply a new window width. Crossing 768 pixels closes the overlay.
    pub fn resized(self, width: i32) -> Self {
        let next = Self { width, ..self };
        if next.is_wide() || !next.has_sidebar {
            Self {
                overlay_open: false,
                ..next
            }
        } else {
            next
        }
    }

    pub fn set_has_sidebar(self, has_sidebar: bool) -> Self {
        if has_sidebar {
            Self {
                has_sidebar: true,
                ..self
            }
        } else {
            Self {
                has_sidebar: false,
                overlay_open: false,
                ..self
            }
        }
    }

    pub fn close_overlay(self) -> (Self, bool) {
        if !self.overlay_open {
            return (self, false);
        }
        (
            Self {
                overlay_open: false,
                ..self
            },
            true,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(width: i32, saved_open: bool) -> SidebarFrame {
        SidebarFrame::new(width, saved_open, true)
    }

    #[test]
    fn b23_b24_a13_defaults_follow_width_and_saved_choice() {
        assert_eq!(
            frame(1100, true).view(),
            SidebarFrameView {
                sidebar: SidebarMode::Docked,
                control: ControlPlace::TopBarLeft,
            }
        );
        assert_eq!(frame(768, true).view().sidebar, SidebarMode::Docked);
        assert_eq!(frame(767, true).view().sidebar, SidebarMode::Nothing);
        assert!(!frame(767, true).overlay_open());
        assert_eq!(frame(1100, false).view().sidebar, SidebarMode::Nothing);
        assert_eq!(frame(1100, false).view().control, ControlPlace::TopBarLeft);
        assert_eq!(frame(700, true).view().sidebar, SidebarMode::Nothing);
        assert_eq!(frame(700, true).view().control, ControlPlace::TopBarLeft);
    }

    #[test]
    fn b25_e14_a14_no_sidebar_means_no_control_and_no_effect() {
        let screen = SidebarFrame::new(1100, true, false);
        assert_eq!(
            screen.view(),
            SidebarFrameView {
                sidebar: SidebarMode::Nothing,
                control: ControlPlace::Hidden,
            }
        );
        let (next, saved) = screen.clone().toggle();
        assert_eq!(next, screen);
        assert_eq!(saved, None);
        assert_eq!(
            SidebarFrame::new(600, true, false).view().control,
            ControlPlace::Hidden
        );
    }

    #[test]
    fn b22_b23_b24_spec14_toggle_saves_only_in_a_wide_window() {
        let (closed, saved) = frame(1100, true).toggle();
        assert_eq!(saved, Some(false));
        assert!(!closed.saved_open());
        assert_eq!(closed.view().sidebar, SidebarMode::Nothing);
        assert_eq!(closed.view().control, ControlPlace::TopBarLeft);
        let (opened, saved) = closed.toggle();
        assert_eq!(saved, Some(true));
        assert_eq!(opened.view().sidebar, SidebarMode::Docked);

        let (overlay, saved) = frame(700, true).toggle();
        assert_eq!(saved, None);
        assert!(overlay.overlay_open());
        assert!(overlay.saved_open());
        assert_eq!(
            overlay.view(),
            SidebarFrameView {
                sidebar: SidebarMode::Overlay,
                control: ControlPlace::Hidden,
            }
        );
        let (closed, saved) = overlay.toggle();
        assert_eq!(saved, None);
        assert!(!closed.overlay_open());
        assert_eq!(closed.view().control, ControlPlace::TopBarLeft);

        let (hidden_narrow, saved) = frame(700, false).toggle();
        assert_eq!(saved, None);
        assert!(hidden_narrow.overlay_open());
        assert!(!hidden_narrow.saved_open());
        assert_eq!(
            hidden_narrow.resized(1100).view().sidebar,
            SidebarMode::Nothing
        );
    }

    #[test]
    fn b23_b24_a13_resize_crosses_the_threshold_in_both_directions() {
        let open = frame(1100, true);
        let narrow = open.clone().resized(700);
        assert_eq!(narrow.view().sidebar, SidebarMode::Nothing);
        assert!(!narrow.overlay_open());
        assert_eq!(narrow.resized(1100).view().sidebar, SidebarMode::Docked);

        let closed = frame(1100, false);
        assert_eq!(
            closed.clone().resized(700).view().sidebar,
            SidebarMode::Nothing
        );
        assert_eq!(
            closed.resized(700).resized(1100).view().sidebar,
            SidebarMode::Nothing
        );

        let (overlay, _) = frame(700, true).toggle();
        let wide = overlay.clone().resized(1100);
        assert!(!wide.overlay_open());
        assert_eq!(wide.view().sidebar, SidebarMode::Docked);
        assert_eq!(wide.resized(700).view().sidebar, SidebarMode::Nothing);

        let (overlay, _) = frame(700, true).toggle();
        let still_narrow = overlay.resized(600);
        assert!(still_narrow.overlay_open());
        assert_eq!(still_narrow.view().sidebar, SidebarMode::Overlay);
        assert_eq!(still_narrow.view().control, ControlPlace::Hidden);

        let (overlay, _) = frame(700, false).toggle();
        let wide = overlay.resized(1100);
        assert!(!wide.overlay_open());
        assert_eq!(wide.view().sidebar, SidebarMode::Nothing);
    }

    #[test]
    fn b53_close_overlay_keeps_saved_state_and_no_sidebar_clears_overlay() {
        let (overlay, _) = frame(700, true).toggle();
        let (closed, changed) = overlay.close_overlay();
        assert!(changed);
        assert!(!closed.overlay_open());
        assert!(closed.saved_open());
        assert_eq!(closed.view().control, ControlPlace::TopBarLeft);
        let (same, changed) = closed.clone().close_overlay();
        assert!(!changed);
        assert_eq!(same, closed);

        let (overlay, _) = frame(700, true).toggle();
        let no_sidebar = overlay.set_has_sidebar(false);
        assert!(!no_sidebar.overlay_open());
        assert_eq!(
            no_sidebar.view(),
            SidebarFrameView {
                sidebar: SidebarMode::Nothing,
                control: ControlPlace::Hidden,
            }
        );
        let restored = no_sidebar.set_has_sidebar(true);
        assert!(restored.has_sidebar());
        assert!(!restored.overlay_open());
        assert_eq!(restored.view().sidebar, SidebarMode::Nothing);
    }
}
