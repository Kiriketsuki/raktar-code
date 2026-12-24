//! Main window wiring for the sidebar frame, overlay, focus and shortcut.

use gpui::{
    AnyElement, App, ClickEvent, Context, Div, Entity, FocusHandle, IntoElement, KeyBinding,
    KeyDownEvent, MouseDownEvent, ParentElement, Styled, Window, div, px,
};

use crate::app_lifecycle::set_sidebar_open;
use crate::main_window::{MainWindow, main_content_area};
use crate::open_parts_state::{CloseHandler, OpenPartsState, handle_escape_key};
use crate::shortcuts::{Platform, chord_keybinding_text, effective_sidebar_toggle_chord};
use crate::sidebar_frame::{ControlPlace, SidebarFrame, SidebarMode};
use crate::sidebar_view::{
    ToggleSidebar, render_sidebar_control, render_sidebar_overlay, render_sidebar_panel,
    render_sidebar_settings_control,
};
use crate::theme::Theme;
use crate::top_bar::{TopBarFocus, render_top_bar, render_top_bar_content};

const OVERLAY_PART_ID: &str = "sidebar-overlay";

pub(crate) fn bind_sidebar_shortcut(cx: &mut App) -> Result<(), String> {
    let already_bound = cx
        .key_bindings()
        .borrow()
        .bindings_for_action(&ToggleSidebar)
        .next()
        .is_some();
    if already_bound {
        return Ok(());
    }
    let chord = effective_sidebar_toggle_chord(None);
    let text = chord_keybinding_text(&chord, Platform::current());
    let binding = match KeyBinding::load(&text, Box::new(ToggleSidebar), None, false, None, cx) {
        Ok(binding) => binding,
        Err(error) => return Err(error.to_string()),
    };
    cx.bind_keys([binding]);
    Ok(())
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
        let overlay_before = self.frame.overlay_open();
        let (next, saved) = self.frame.clone().toggle();
        self.frame = next;
        if let Some(open) = saved {
            persist_sidebar_open(open, cx);
        }
        self.sync_overlay_change(overlay_before, window, cx);
        cx.notify();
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
        self.toggle_sidebar(window, cx);
    }

    pub(crate) fn on_root_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.keystroke.key.as_str() == "tab" {
            cx.stop_propagation();
            if event.keystroke.modifiers.shift {
                window.focus_prev(cx);
            } else {
                window.focus_next(cx);
            }
            return;
        }
        if handle_escape_key(&self.open_parts, event, window, cx) {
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
        self.sync_overlay_change(overlay_before, window, cx);
        cx.notify();
    }

    pub(crate) fn render_top_bar_with_control(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let view = self.frame.view();
        let leading: AnyElement = if view.control == ControlPlace::TopBarLeft {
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
                click,
            )
            .into_any_element()
        } else {
            div().into_any_element()
        };
        let focus = TopBarFocus {
            minimize: &self.minimize_focus,
            maximize: &self.maximize_focus,
            close: &self.close_focus,
        };
        let start_move = !self.frame.overlay_open();
        render_top_bar(
            theme,
            cfg!(not(target_os = "macos")),
            &focus,
            leading,
            render_top_bar_content(theme, &self.view.top_bar()),
            move |window| {
                if start_move {
                    window.start_window_move();
                }
            },
        )
    }

    pub(crate) fn render_frame_content(
        &self,
        theme: &Theme,
        main_area: Div,
        cx: &mut Context<Self>,
    ) -> Div {
        let content = main_content_area(main_area);
        self.render_frame_content_with(theme, content, cx)
    }

    pub(crate) fn render_frame_content_flush(
        &self,
        theme: &Theme,
        main_area: Div,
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
        self.render_frame_content_with(theme, content, cx)
    }

    fn render_frame_content_with(
        &self,
        theme: &Theme,
        content: Div,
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
                let settings = self.sidebar_settings_control(theme, cx);
                row.child(render_sidebar_panel(theme, settings))
                    .child(content)
            }
            SidebarMode::Overlay => {
                let close_press =
                    cx.listener(|this: &mut MainWindow, _: &MouseDownEvent, window, cx| {
                        this.on_overlay_outside_press(window, cx);
                    });
                let settings = self.sidebar_settings_control(theme, cx);
                row.child(content).child(render_sidebar_overlay(
                    theme,
                    &self.sidebar_overlay_focus,
                    close_press,
                    settings,
                ))
            }
            SidebarMode::Nothing => row.child(content),
        }
    }

    fn sidebar_settings_control(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let click = cx.listener(|this: &mut MainWindow, _: &ClickEvent, window, cx| {
            this.on_sidebar_settings_click(window, cx);
        });
        render_sidebar_settings_control(theme, &self.settings_ui.sidebar_focus, click)
    }

    fn sync_overlay_change(
        &mut self,
        overlay_before: bool,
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
            self.overlay_focus_return
                .restore_or(&self.sidebar_toggle_focus, window, cx);
        }
    }

    fn open_overlay_part(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
