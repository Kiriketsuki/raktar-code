//! Main window wiring for the sidebar frame, overlay, focus and shortcut.

use gpui::{
    AnyElement, App, ClickEvent, Context, Div, Entity, FocusHandle, IntoElement, KeyDownEvent,
    MouseDownEvent, ParentElement, Styled, Window, div, px,
};

use crate::app_lifecycle::{fatal_shown, set_sidebar_open};
use crate::control_look::window_focus_origin;
use crate::main_window::{MainWindow, main_content_area};
use crate::open_parts_state::{CloseHandler, OpenPartsState, handle_escape_key};
use crate::shortcuts::Platform;
use crate::sidebar_frame::{ControlPlace, SidebarFrame, SidebarMode};
use crate::sidebar_view::{
    ToggleSidebar, render_sidebar_control, render_sidebar_overlay, render_sidebar_panel,
    render_sidebar_settings_control,
};
use crate::theme::Theme;
use crate::top_bar::{
    TopBarActions, TopBarFocus, apply_top_bar_double_click, render_top_bar_content,
    render_top_bar_for_platform,
};
use crate::top_bar_rule::TopBarPlatform;

const OVERLAY_PART_ID: &str = "sidebar-overlay";

pub(crate) fn bind_sidebar_shortcut(cx: &mut App) -> Result<(), String> {
    crate::environment_view::bind_default_shortcuts(cx)
}

impl MainWindow {
    pub fn sidebar_frame(&self) -> &SidebarFrame {
        &self.frame
    }

    pub fn open_parts(&self) -> &Entity<OpenPartsState> {
        &self.open_parts
    }

    pub fn sidebar_toggle_focus(&self) -> &FocusHandle {
        &self.sidebar_toggle_focus
    }

    pub fn sidebar_overlay_focus(&self) -> &FocusHandle {
        &self.sidebar_overlay_focus
    }

    pub(crate) fn set_app_shown(&mut self) {
        self.app_shown = true;
        if !self.frame.has_sidebar() {
            self.frame = self.frame.clone().set_has_sidebar(true);
        }
    }

    pub fn toggle_sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .open_parts
            .read_with(cx, |state, _| state.modal_is_open())
        {
            return;
        }
        let overlay_before = self.frame.overlay_open();
        let (next, saved) = self.frame.clone().toggle();
        self.frame = next;
        if let Some(open) = saved {
            persist_sidebar_open(open, cx);
        }
        self.sync_overlay_change(overlay_before, false, window, cx);
        cx.notify();
    }

    pub(crate) fn close_sidebar_overlay_silently(&mut self, cx: &mut Context<Self>) {
        if !self.frame.overlay_open() {
            return;
        }
        let (next, _) = self.frame.clone().close_overlay();
        self.frame = next;
        self.open_parts
            .update(cx, |state, _| state.close(OVERLAY_PART_ID));
    }

    pub fn close_overlay_for_navigation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.frame.overlay_open() {
            return;
        }
        let (next, _) = self.frame.clone().close_overlay();
        self.frame = next;
        self.open_parts
            .update(cx, |state, _| state.close(OVERLAY_PART_ID));
        self.overlay_focus_return
            .restore_or(&self.sidebar_toggle_focus, window, cx);
        cx.notify();
    }

    pub(crate) fn on_toggle_sidebar_action(
        &mut self,
        _: &ToggleSidebar,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.app_shown
            || fatal_shown(cx)
            || self
                .open_parts
                .read_with(cx, |state, _| state.modal_is_open())
        {
            return;
        }
        self.toggle_sidebar(window, cx);
    }

    pub(crate) fn on_root_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.handle_work_panel_shortcut_key(event, window, cx) {
            cx.stop_propagation();
            return;
        }
        if self.handle_main_window_tab(event, window, cx) {
            cx.stop_propagation();
            return;
        }
        if handle_escape_key(&self.open_parts, event, window, cx) {
            cx.stop_propagation();
            return;
        }
        if self.handle_stop_shortcut(event, window, cx) {
            cx.stop_propagation();
            return;
        }
        if self.handle_unfocused_composer_key(event, window, cx) {
            cx.stop_propagation();
        }
    }

    pub(crate) fn on_overlay_outside_press(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_overlay_for_navigation(window, cx);
    }

    pub(crate) fn resize_sidebar_frame(
        &mut self,
        width: i32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let before = self.frame.clone();
        let overlay_before = self.frame.overlay_open();
        self.frame = self.frame.clone().resized(width);
        if self.frame == before {
            return;
        }
        self.sync_overlay_change(overlay_before, true, window, cx);
        cx.notify();
    }

    pub(crate) fn render_top_bar_with_control(
        &self,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let origin = window_focus_origin(window, cx);
        let leading = self.top_bar_leading_control(theme, origin, cx);
        let focus = TopBarFocus {
            minimize: &self.minimize_focus,
            maximize: &self.maximize_focus,
            close: &self.close_focus,
            origin,
        };
        let overlay_open = self.frame.overlay_open();
        let start_move = !overlay_open;
        let actions = TopBarActions {
            overlay_open,
            drag_press: move |window: &mut Window| {
                if start_move {
                    window.start_window_move();
                }
            },
            double_click: move |action, window: &mut Window| {
                if start_move {
                    apply_top_bar_double_click(action, window);
                }
            },
        };
        render_top_bar_for_platform(
            TopBarPlatform::current(),
            theme,
            cfg!(not(target_os = "macos")),
            &focus,
            leading,
            render_top_bar_content(theme, &self.top_bar_content(cx), overlay_open),
            actions,
        )
    }

    fn top_bar_leading_control(
        &self,
        theme: &Theme,
        origin: crate::control_look_rule::FocusOrigin,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let view = self.frame.view();
        if view.control != ControlPlace::TopBarLeft {
            return div().into_any_element();
        }
        let platform = Platform::current();
        let chord = self.sidebar_shortcut_chord();
        let click = cx.listener(|this: &mut MainWindow, _: &ClickEvent, window, cx| {
            this.toggle_sidebar(window, cx);
        });
        render_sidebar_control(
            theme,
            &view,
            platform,
            &chord,
            &self.sidebar_toggle_focus,
            origin,
            click,
        )
        .into_any_element()
    }

    pub(crate) fn render_frame_content(
        &mut self,
        theme: &Theme,
        main_area: Div,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        if self.view.route().draft_id().is_some() {
            return self.render_frame_content_flush(theme, main_area, window, cx);
        }
        let content = main_content_area(main_area);
        self.render_frame_content_with(theme, content, window, cx)
    }

    pub(crate) fn render_frame_content_flush(
        &mut self,
        theme: &Theme,
        main_area: Div,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let content = div()
            .flex()
            .flex_col()
            .flex_1()
            .w_full()
            .h_full()
            .min_w(px(0.0))
            .child(main_area);
        self.render_frame_content_with(theme, content, window, cx)
    }

    fn render_frame_content_with(
        &mut self,
        theme: &Theme,
        content: Div,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let view = self.frame.view();
        let row = div()
            .relative()
            .flex()
            .flex_row()
            .flex_1()
            .w_full()
            .min_h(px(0.0));
        match view.sidebar {
            SidebarMode::Docked => {
                let list = self.render_sidebar_content(theme, window, cx);
                let settings = self.sidebar_settings_control(theme, window, cx);
                row.child(render_sidebar_panel(theme, list, settings))
                    .child(content)
            }
            SidebarMode::Overlay => {
                let close_press =
                    cx.listener(|this: &mut MainWindow, _: &MouseDownEvent, window, cx| {
                        this.on_overlay_outside_press(window, cx);
                    });
                let list = self.render_sidebar_content(theme, window, cx);
                let settings = self.sidebar_settings_control(theme, window, cx);
                row.child(content).child(render_sidebar_overlay(
                    theme,
                    &self.sidebar_overlay_focus,
                    list,
                    close_press,
                    settings,
                ))
            }
            SidebarMode::Nothing => row.child(content),
        }
    }

    fn sidebar_settings_control(
        &self,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let origin = window_focus_origin(window, cx);
        let click = cx.listener(|this: &mut MainWindow, _: &ClickEvent, window, cx| {
            this.on_sidebar_settings_click(window, cx);
        });
        render_sidebar_settings_control(theme, &self.settings_ui.sidebar_focus, origin, click)
    }

    fn sync_overlay_change(
        &mut self,
        overlay_before: bool,
        from_resize: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let overlay_after = self.frame.overlay_open();
        if overlay_before == overlay_after {
            return;
        }
        if overlay_after {
            self.open_overlay_part(window, cx);
        } else {
            self.open_parts
                .update(cx, |state, _| state.close(OVERLAY_PART_ID));
            if from_resize {
                self.overlay_focus_return.restore_after_resize(
                    &self.sidebar_toggle_focus,
                    window,
                    cx,
                );
            } else {
                self.overlay_focus_return
                    .restore_or(&self.sidebar_toggle_focus, window, cx);
            }
        }
    }

    fn open_overlay_part(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // In a narrow window only one overlay is open at a time (U3a).
        self.close_work_panel_overlay_silently(cx);
        self.overlay_focus_return.remember(window, cx);
        let weak = cx.entity().downgrade();
        let handler: CloseHandler = Box::new(move |window, cx| {
            let updated = weak.update(cx, |view, cx| view.close_overlay_from_state(window, cx));
            if updated.is_err() {
                // The window view is gone, so no overlay remains to close.
            }
        });
        self.open_parts.update(cx, |state, _| {
            state.open(OVERLAY_PART_ID.to_string(), handler)
        });
        window.focus(&self.sidebar_overlay_focus, cx);
    }

    fn close_overlay_from_state(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (next, changed) = self.frame.clone().close_overlay();
        self.frame = next;
        if changed {
            self.overlay_focus_return
                .restore_or(&self.sidebar_toggle_focus, window, cx);
            cx.notify();
        }
    }
}

fn persist_sidebar_open(open: bool, cx: &mut Context<MainWindow>) {
    set_sidebar_open(cx, open);
}
