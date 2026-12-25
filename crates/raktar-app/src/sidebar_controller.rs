//! Main window wiring for the sidebar frame, overlay, focus and shortcut.

use std::rc::Rc;

use gpui::{
    AnyElement, App, ClickEvent, Context, Div, Entity, FocusHandle, InteractiveElement,
    IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, ParentElement,
    StatefulInteractiveElement, Styled, Window, div, px, rgb,
};

use crate::a11y_label::as_accessible_label;
use crate::app_lifecycle::set_sidebar_open;
use crate::control_look::window_focus_origin;
use crate::main_window::{MainWindow, main_content_area};
use crate::open_parts_state::{CloseHandler, OpenPartsState, handle_escape_key};
use crate::shortcuts::Platform;
use crate::sidebar_frame::{ControlPlace, SidebarFrame, SidebarMode};
use crate::sidebar_view::{
    SidebarControlProps, ToggleSidebar, render_sidebar_control, render_sidebar_overlay,
    render_sidebar_panel, render_sidebar_settings_control,
};
use crate::theme::{TOP_BAR_TEXT_SIZE, Theme};
use crate::thread_rename_model::RenameTarget;
use crate::top_bar::{
    TOP_BAR_THREAD_TITLE_ID, TopBarFocus, TopBarMiddle, main_window_top_bar_actions,
    render_top_bar_for_platform, top_bar_drag_watcher,
};
use crate::window_frame::{
    buttons_layout_for_window, start_window_resize, top_bar_platform_for_app, with_resize_overlay,
};
use crate::window_frame_rule::{ResizeFrame, WindowResizeEdge};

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
        if !self.sidebar_toggle_allowed(cx) {
            return;
        }
        let overlay_before = self.frame.overlay_open();
        let (next, saved) = self.frame.clone().toggle();
        self.frame = next;
        if let Some(open) = saved {
            persist_sidebar_open(open, cx);
        }
        self.sync_overlay_change(overlay_before, false, window, cx);
        if self.frame.view().sidebar == SidebarMode::Nothing {
            self.cancel_sidebar_scroll_drag(cx);
        }
        cx.notify();
    }

    pub(crate) fn close_sidebar_overlay_silently(&mut self, cx: &mut Context<Self>) {
        if !self.frame.overlay_open() {
            return;
        }
        let (next, _) = self.frame.clone().close_overlay();
        self.frame = next;
        self.cancel_sidebar_scroll_drag(cx);
        self.open_parts
            .update(cx, |state, _| state.close(OVERLAY_PART_ID));
    }

    pub fn close_overlay_for_navigation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.frame.overlay_open() {
            return;
        }
        let (next, _) = self.frame.clone().close_overlay();
        self.frame = next;
        self.cancel_sidebar_scroll_drag(cx);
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
        if !self.sidebar_toggle_allowed(cx) {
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
        if self.handle_main_window_tab(event, window, cx) {
            cx.stop_propagation();
            return;
        }
        if self.handle_scrolled_out_rename_escape(event, window, cx) {
            cx.stop_propagation();
            return;
        }
        if handle_escape_key(&self.open_parts, event, window, cx) {
            cx.stop_propagation();
            return;
        }
        if self.handle_app_shortcut_key(event, window, cx) {
            cx.stop_propagation();
            return;
        }
        if self.handle_unfocused_composer_key(event, window, cx) {
            cx.stop_propagation();
        }
    }

    pub(crate) fn on_overlay_outside_press(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.clear_top_bar_title_press();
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
        if self.frame.view().sidebar == SidebarMode::Nothing {
            self.cancel_sidebar_scroll_drag(cx);
        }
        cx.notify();
    }

    pub(crate) fn render_top_bar_with_control(
        &self,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let origin = window_focus_origin(window, cx);
        let buttons = buttons_layout_for_window(window, cx);
        let leading =
            self.top_bar_leading_control(theme, origin, buttons.reserve_macos_traffic_lights, cx);
        let focus = TopBarFocus {
            minimize: &self.minimize_focus,
            maximize: &self.maximize_focus,
            close: &self.close_focus,
            origin,
        };
        let overlay_open = self.top_bar_overlay_open();
        let top_content = self.top_bar_content(cx);
        let title_slot =
            self.render_top_bar_thread_title_slot(theme, &top_content, overlay_open, cx);
        let actions =
            main_window_top_bar_actions(overlay_open, Rc::clone(&self.internals.top_bar_drag));
        render_top_bar_for_platform(
            top_bar_platform_for_app(cx),
            theme,
            buttons.show_own_buttons,
            &focus,
            leading,
            TopBarMiddle {
                content: &top_content,
                title_slot,
            },
            actions,
        )
    }

    pub(crate) fn top_bar_overlay_open(&self) -> bool {
        self.frame.overlay_open()
    }

    pub fn set_window_move_hook(&mut self, hook: impl Fn(&mut Window) + 'static) {
        self.internals.window_move_hook = Some(Rc::new(hook));
    }

    pub fn set_window_resize_hook(
        &mut self,
        hook: impl Fn(WindowResizeEdge, &mut Window) + 'static,
    ) {
        self.internals.window_resize_hook = Some(Rc::new(hook));
    }

    pub(crate) fn top_bar_drag_watcher(&self, cx: &Context<Self>) -> AnyElement {
        let weak = cx.weak_entity();
        let move_hook = self.internals.window_move_hook.clone();
        top_bar_drag_watcher(
            Rc::clone(&self.internals.top_bar_drag),
            move |cx| {
                weak.read_with(cx, |view, _| view.top_bar_overlay_open())
                    .unwrap_or(true)
            },
            move |window| {
                if let Some(hook) = move_hook.as_ref() {
                    hook(window);
                } else {
                    window.start_window_move();
                }
            },
        )
    }

    pub(crate) fn apply_resize_overlay(
        &self,
        layered: impl IntoElement,
        theme: &Theme,
        frame: ResizeFrame,
    ) -> AnyElement {
        let resize_hook = self.internals.window_resize_hook.clone();
        with_resize_overlay(layered, theme, frame, move |edge, window| {
            if let Some(hook) = resize_hook.as_ref() {
                hook(edge, window);
            } else {
                start_window_resize(edge, window);
            }
        })
    }

    fn top_bar_leading_control(
        &self,
        theme: &Theme,
        origin: crate::control_look_rule::FocusOrigin,
        reserve_macos_traffic_lights: bool,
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
            SidebarControlProps {
                theme,
                view: &view,
                platform,
                chord: chord.as_ref(),
                focus: &self.sidebar_toggle_focus,
                origin,
                reserve_macos_traffic_lights,
            },
            click,
        )
        .into_any_element()
    }

    fn render_top_bar_thread_title_slot(
        &self,
        theme: &Theme,
        content: &crate::route_view::TopBarContent,
        overlay_open: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if let Some(field) = self.render_top_bar_rename_field(cx) {
            return Some(field);
        }
        let thread_id = self.current_thread_id()?;
        let title = content.thread_title.as_deref()?;
        let label = title.to_string();
        let mut element = as_accessible_label(
            div()
                .id(TOP_BAR_THREAD_TITLE_ID)
                .accessibility_id(TOP_BAR_THREAD_TITLE_ID)
                .debug_selector(|| TOP_BAR_THREAD_TITLE_ID.to_string()),
            label.clone(),
        )
        .flex()
        .items_center()
        .h_full()
        .min_w(px(0.0))
        .truncate()
        .text_size(px(TOP_BAR_TEXT_SIZE))
        .text_color(rgb(theme.palette.foreground))
        .child(label);
        if !overlay_open {
            element = element
                .occlude()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, event: &MouseDownEvent, _, cx| {
                        this.arm_top_bar_title_press(event.click_count);
                        cx.stop_propagation();
                    }),
                )
                .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                    if !event.is_keyboard()
                        && event.click_count() >= 2
                        && this.take_top_bar_title_double_click()
                    {
                        this.start_thread_rename(&thread_id, RenameTarget::TopBar, window, cx);
                    }
                }));
        }
        Some(element.into_any_element())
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
                let panel = render_sidebar_panel(theme, list, settings)
                    .on_key_down(cx.listener(MainWindow::on_sidebar_scroll_key_down));
                row.child(panel).child(content)
            }
            SidebarMode::Overlay => {
                let close_press =
                    cx.listener(|this: &mut MainWindow, _: &MouseDownEvent, window, cx| {
                        this.on_overlay_outside_press(window, cx);
                    });
                let list = self.render_sidebar_content(theme, window, cx);
                let settings = self.sidebar_settings_control(theme, window, cx);
                let overlay = render_sidebar_overlay(
                    theme,
                    &self.sidebar_overlay_focus,
                    list,
                    close_press,
                    settings,
                )
                .on_key_down(cx.listener(MainWindow::on_sidebar_scroll_key_down));
                row.child(content).child(overlay)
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
            self.cancel_sidebar_scroll_drag(cx);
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
            self.cancel_sidebar_scroll_drag(cx);
            self.overlay_focus_return
                .restore_or(&self.sidebar_toggle_focus, window, cx);
            cx.notify();
        }
    }
}

fn persist_sidebar_open(open: bool, cx: &mut Context<MainWindow>) {
    set_sidebar_open(cx, open);
}
