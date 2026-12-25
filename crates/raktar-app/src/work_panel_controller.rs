//! Main window wiring for the work panel frame, overlay, focus and shortcuts.

use std::collections::BTreeMap;
use std::rc::Rc;

use gpui::{
    App, ClickEvent, Context, Div, FocusHandle, InteractiveElement, KeyBinding, KeyDownEvent,
    Keystroke, MouseDownEvent, ParentElement, ScrollHandle, Stateful, Styled, Window, div, px, rgb,
};

use crate::app_lifecycle::fatal_shown;
use crate::control_look::window_focus_origin;
use crate::focus_return::FocusReturn;
use crate::main_window::MainWindow;
use crate::open_parts_state::CloseHandler;
use crate::route_view::{Route, RouteContent, RouteResult};
use crate::shortcuts::{
    Platform, chord_keybinding_text, effective_close_panel_tab_chord,
    effective_work_panel_toggle_chord,
};
use crate::sidebar_frame::SidebarMode;
use crate::theme::{CONTROL_PADDING_X, Theme, WORK_PANEL_HEADER_HEIGHT};
use crate::work_panel_model::{
    WorkPanelFrameView, WorkPanelModel, WorkPanelPlacement, WorkPanelTab, WorkPanelTabKey,
    WorkPanelThreadKey, WorkPanelThreadState,
};

use crate::work_panel_view::{
    ClosePanelTab, ToggleWorkPanel, WORK_PANEL_CONVERSATION_ID, WORK_PANEL_HEADER_ID,
    WORK_PANEL_OVERLAY_ID, WorkPanelTabAction, WorkPanelTabFocus, WorkPanelTabHandlers,
    render_work_panel_overlay, render_work_panel_panel, render_work_panel_toggle,
};

const OVERLAY_PART_ID: &str = WORK_PANEL_OVERLAY_ID;

mod file_diff_controller;
mod file_preview_controller;
use file_diff_controller::FileDiffRuntime;
use file_preview_controller::FilePreviewRuntime;

pub(crate) struct WorkPanelRuntime {
    model: WorkPanelModel,
    pub(crate) toggle_focus: FocusHandle,
    pub(crate) panel_focus: FocusHandle,
    pub(crate) tab_focuses: BTreeMap<WorkPanelTabKey, WorkPanelTabFocus>,
    overlay_focus_return: FocusReturn,
    overlay_registered: bool,
    preview: FilePreviewRuntime,
    diff: FileDiffRuntime,
    tab_strip_scroll: ScrollHandle,
}

impl WorkPanelRuntime {
    pub(crate) fn new(cx: &mut Context<MainWindow>) -> Self {
        Self {
            model: WorkPanelModel::new(),
            toggle_focus: crate::control_look::control_focus_handle(cx),
            panel_focus: cx.focus_handle(),
            tab_focuses: BTreeMap::new(),
            overlay_focus_return: FocusReturn::new(),
            overlay_registered: false,
            preview: FilePreviewRuntime::new(),
            diff: FileDiffRuntime::new(),
            tab_strip_scroll: ScrollHandle::default(),
        }
    }

    fn ensure_tab_focuses(&mut self, cx: &mut Context<MainWindow>) {
        let keys = self.model.tab_keys();
        self.preview.ensure_for_keys(&keys, cx);
        for key in keys {
            self.tab_focuses.entry(key).or_insert_with(|| {
                let tab = crate::control_look::control_focus_handle(cx);
                let close = crate::control_look::control_focus_handle(cx);
                WorkPanelTabFocus { tab, close }
            });
        }
    }
}

pub(crate) fn bind_work_panel_shortcuts(cx: &mut App) -> Result<(), String> {
    bind_work_panel_toggle(cx)?;
    bind_close_panel_tab(cx)?;
    Ok(())
}

fn bind_work_panel_toggle(cx: &mut App) -> Result<(), String> {
    let already_bound = cx
        .key_bindings()
        .borrow()
        .bindings_for_action(&ToggleWorkPanel)
        .next()
        .is_some();
    if already_bound {
        return Ok(());
    }
    let Some(chord) = effective_work_panel_toggle_chord(None) else {
        return Ok(());
    };
    let text = chord_keybinding_text(&chord, Platform::current());
    let binding = match KeyBinding::load(&text, Box::new(ToggleWorkPanel), None, false, None, cx) {
        Ok(binding) => binding,
        Err(error) => return Err(error.to_string()),
    };
    cx.bind_keys([binding]);
    Ok(())
}

fn bind_close_panel_tab(cx: &mut App) -> Result<(), String> {
    let already_bound = cx
        .key_bindings()
        .borrow()
        .bindings_for_action(&ClosePanelTab)
        .next()
        .is_some();
    if already_bound {
        return Ok(());
    }
    let Some(chord) = effective_close_panel_tab_chord(None) else {
        return Ok(());
    };
    let text = chord_keybinding_text(&chord, Platform::current());
    let binding = match KeyBinding::load(&text, Box::new(ClosePanelTab), None, false, None, cx) {
        Ok(binding) => binding,
        Err(error) => return Err(error.to_string()),
    };
    cx.bind_keys([binding]);
    Ok(())
}

fn keystroke_matches_binding_text(keystroke: &Keystroke, text: &str) -> bool {
    let mut parts = text.split('-');
    let Some(key) = parts.next_back() else {
        return false;
    };
    let mut control = false;
    let mut alt = false;
    let mut shift = false;
    let mut platform = false;
    for part in parts {
        match part {
            "ctrl" => control = true,
            "alt" => alt = true,
            "shift" => shift = true,
            "cmd" | "super" | "win" => platform = true,
            _ => return false,
        }
    }
    let modifiers = &keystroke.modifiers;
    modifiers.control == control
        && modifiers.alt == alt
        && modifiers.shift == shift
        && modifiers.platform == platform
        && !modifiers.function
        && keystroke.key.eq_ignore_ascii_case(key)
}

impl MainWindow {
    pub fn current_work_panel_thread_key(&self) -> Option<WorkPanelThreadKey> {
        match self.route() {
            Route::Thread {
                environment_id,
                thread_id,
            } => Some(WorkPanelThreadKey::new(
                environment_id.as_str(),
                thread_id.as_str(),
            )),
            Route::Home | Route::Draft { .. } | Route::Unknown => None,
        }
    }

    pub fn current_work_panel_state(&self) -> WorkPanelThreadState {
        match self.current_work_panel_thread_key() {
            Some(key) => self.work_panel.model.thread(&key),
            None => WorkPanelThreadState::new(),
        }
    }

    pub fn work_panel_frame_view(&self) -> WorkPanelFrameView {
        let open = self.work_panel_has_project() && self.current_work_panel_state().is_open();
        let sidebar_docked = self.sidebar_frame().view().sidebar == SidebarMode::Docked;
        WorkPanelFrameView::for_window(open, self.sidebar_frame().width(), sidebar_docked)
    }

    fn work_panel_shortcut_allowed(&self, cx: &Context<Self>) -> bool {
        if !self.app_shown {
            return false;
        }
        if self
            .open_parts
            .read_with(cx, |state, _| state.modal_is_open())
        {
            return false;
        }
        !fatal_shown(cx)
    }

    fn work_panel_close_shortcut_allowed(&self, cx: &Context<Self>) -> bool {
        self.work_panel_shortcut_allowed(cx)
            && self.work_panel_has_project()
            && self.current_work_panel_state().is_open()
    }

    pub(crate) fn handle_work_panel_shortcut_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let keystroke = &event.keystroke;
        if self
            .applied_shortcuts
            .work_panel_toggle
            .iter()
            .any(|text| keystroke_matches_binding_text(keystroke, text))
        {
            if !event.is_held && self.work_panel_shortcut_allowed(cx) {
                self.toggle_work_panel(window, cx);
            }
            return true;
        }
        if self
            .applied_shortcuts
            .close_panel_tab
            .iter()
            .any(|text| keystroke_matches_binding_text(keystroke, text))
        {
            if !event.is_held && self.work_panel_close_shortcut_allowed(cx) {
                self.close_active_work_panel_tab(window, cx);
            }
            return true;
        }
        false
    }

    pub fn work_panel_toggle_focus(&self) -> &FocusHandle {
        &self.work_panel.toggle_focus
    }

    pub fn work_panel_panel_focus(&self) -> &FocusHandle {
        &self.work_panel.panel_focus
    }

    pub(crate) fn work_panel_overlay_tab_stops(&self, window: &Window) -> Vec<FocusHandle> {
        let state = self.current_work_panel_state();
        let mut stops = Vec::new();
        for tab in state.tabs() {
            if let Some(focus) = self.work_panel.tab_focuses.get(&tab.key()) {
                if focus.tab.is_rendered(window) {
                    stops.push(focus.tab.clone());
                }
                if focus.close.is_rendered(window) {
                    stops.push(focus.close.clone());
                }
            }
        }
        if let Some(active) = state.active_tab() {
            if active.file_preview().is_some()
                && let Some((wrap, copy)) = self.work_panel.preview.focus_handles_for(&active.key())
            {
                if wrap.is_rendered(window) {
                    stops.push(wrap);
                }
                if copy.is_rendered(window) {
                    stops.push(copy);
                }
            }
            if active.file_diff().is_some()
                && let Some(key) = self.current_work_panel_thread_key()
                && let Some(handles) = self.work_panel.diff.focus_handles_for(&key)
            {
                for handle in handles {
                    if handle.is_rendered(window) {
                        stops.push(handle);
                    }
                }
            }
        }
        stops
    }

    pub fn work_panel_has_focus(&self, window: &Window) -> bool {
        if self.work_panel.panel_focus.is_focused(window) {
            return true;
        }
        if self
            .current_work_panel_thread_key()
            .is_some_and(|key| self.work_panel.diff.has_focus(&key, window))
        {
            return true;
        }
        let state = self.current_work_panel_state();
        if state
            .active_tab()
            .is_some_and(|tab| self.work_panel.preview.has_focus(&tab.key(), window))
        {
            return true;
        }
        state.tabs().iter().any(|tab| {
            self.work_panel
                .tab_focuses
                .get(&tab.key())
                .is_some_and(|focus| focus.tab.is_focused(window) || focus.close.is_focused(window))
        })
    }

    pub fn toggle_work_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.work_panel_has_project() {
            return;
        }
        let Some(key) = self.current_work_panel_thread_key() else {
            return;
        };
        self.cancel_work_panel_preview_drag(cx);
        let next = self.work_panel.model.clone().toggle(&key, true);
        let opened = next.thread(&key).is_open();
        self.work_panel.model = next;
        self.mark_work_panel_front_context();
        self.sync_work_panel_overlay(Some(&mut *window), cx);
        if opened {
            self.refresh_work_panel_preview_read(cx);
        }
        cx.notify();
    }

    pub fn open_work_panel_preview(
        &mut self,
        file_path: &str,
        line_target: Option<u32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.work_panel_has_project() {
            return;
        }
        let Some(key) = self.current_work_panel_thread_key() else {
            return;
        };
        self.cancel_work_panel_preview_drag(cx);
        let model = self.work_panel.model.clone();
        self.work_panel.model = model.open_preview(&key, file_path, line_target);
        self.mark_work_panel_front_context();
        self.work_panel.ensure_tab_focuses(cx);
        self.sync_work_panel_overlay(Some(&mut *window), cx);
        self.focus_work_panel_active_tab(window, cx);
        self.start_work_panel_preview_read(cx);
        cx.notify();
    }

    pub fn open_work_panel_diff(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.work_panel_has_project() {
            return;
        }
        let Some(key) = self.current_work_panel_thread_key() else {
            return;
        };
        self.cancel_work_panel_preview_drag(cx);
        self.work_panel.model = self.work_panel.model.clone().open_diff(&key);
        self.work_panel.diff.ensure_for_thread(&key, cx);
        self.work_panel.ensure_tab_focuses(cx);
        self.sync_work_panel_overlay(Some(&mut *window), cx);
        self.focus_work_panel_active_tab(window, cx);
        cx.notify();
    }

    pub fn activate_work_panel_tab(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(key) = self.current_work_panel_thread_key() else {
            return;
        };
        self.cancel_work_panel_preview_drag(cx);
        self.work_panel.model = self.work_panel.model.clone().activate(&key, index);
        self.mark_work_panel_front_context();
        let state = self.current_work_panel_state();
        if state.is_open() {
            self.focus_work_panel_active_tab(window, cx);
        }
        self.reveal_active_work_panel_tab();
        self.start_work_panel_preview_read(cx);
        cx.notify();
    }

    pub fn close_work_panel_tab(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(key) = self.current_work_panel_thread_key() else {
            return;
        };
        let before = self.work_panel.model.thread(&key);
        let Some(tab) = before.tabs().get(index) else {
            return;
        };
        let closed_key = tab.key();
        let focused_before = self.work_panel_has_focus(window);
        let next = before.close(index);
        self.work_panel.model = self.work_panel.model.clone().set_thread(&key, next);
        self.work_panel.tab_focuses.remove(&closed_key);
        self.work_panel.preview.forget(&closed_key);
        if closed_key == WorkPanelTabKey::Diff {
            self.work_panel.diff.forget_thread(&key);
        }
        self.sync_work_panel_overlay(Some(&mut *window), cx);
        if focused_before {
            self.focus_work_panel_after_close(window, cx);
        }
        cx.notify();
    }

    pub fn close_active_work_panel_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.current_work_panel_state();
        if !state.is_open() {
            return;
        }
        let Some(index) = state.active_index() else {
            return;
        };
        self.close_work_panel_tab(index, window, cx);
    }

    pub(crate) fn close_work_panel_overlay_silently(&mut self, cx: &mut Context<Self>) {
        if !self.work_panel.overlay_registered {
            return;
        }
        self.cancel_work_panel_preview_drag(cx);
        if let Some(key) = self.current_work_panel_thread_key() {
            let state = self.work_panel.model.thread(&key);
            if state.is_open() {
                self.work_panel.model = self.work_panel.model.clone().set_open(&key, false);
            }
        }
        self.open_parts
            .update(cx, |state, _| state.close(OVERLAY_PART_ID));
        self.work_panel.overlay_registered = false;
    }

    pub(crate) fn sync_work_panel_overlay(
        &mut self,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        self.sync_work_panel_overlay_mode(window, false, cx);
    }

    pub(crate) fn sync_work_panel_overlay_on_resize(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sync_work_panel_overlay_mode(Some(window), true, cx);
    }

    fn sync_work_panel_overlay_mode(
        &mut self,
        window: Option<&mut Window>,
        from_resize: bool,
        cx: &mut Context<Self>,
    ) {
        self.refresh_work_panel_preview_on_front_change(cx);
        self.work_panel.ensure_tab_focuses(cx);
        self.reveal_active_work_panel_tab();
        let view = self.work_panel_frame_view();
        let should_register = view.placement == WorkPanelPlacement::Overlay;
        if should_register && !self.work_panel.overlay_registered {
            // In a narrow window only one overlay is open at a time (U3a).
            self.close_sidebar_overlay_silently(cx);
            let weak = cx.entity().downgrade();
            let handler: CloseHandler = Box::new(move |window, cx| {
                let updated = weak.update(cx, |view, cx| {
                    view.close_work_panel_from_overlay(window, cx)
                });
                if updated.is_err() {
                    // The window view is gone, so no overlay remains to close.
                }
            });
            self.open_parts.update(cx, |state, _| {
                state.open(OVERLAY_PART_ID.to_string(), handler)
            });
            self.work_panel.overlay_registered = true;
            if let Some(window) = window {
                self.work_panel.overlay_focus_return.remember(window, cx);
                window.focus(&self.work_panel.panel_focus, cx);
            }
        } else if !should_register && self.work_panel.overlay_registered {
            self.open_parts
                .update(cx, |state, _| state.close(OVERLAY_PART_ID));
            self.work_panel.overlay_registered = false;
            if let Some(window) = window {
                let fallback = self.work_panel.toggle_focus.clone();
                if from_resize {
                    self.work_panel
                        .overlay_focus_return
                        .restore_after_resize(&fallback, window, cx);
                } else {
                    self.work_panel
                        .overlay_focus_return
                        .restore_or(&fallback, window, cx);
                }
            }
        }
    }

    pub(crate) fn render_work_panel_route(
        &self,
        theme: &Theme,
        route_content: Div,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let Some(key) = self.current_work_panel_thread_key() else {
            return route_content;
        };
        if !self.app_shown || !self.work_panel_thread_ready() {
            return route_content;
        }
        let state = self.work_panel.model.thread(&key);
        let has_project = self.work_panel_has_project();
        let open = state.is_open() && has_project;
        let base = self.render_thread_area(theme, route_content, has_project, open, window, cx);
        let frame = self.work_panel_frame_view();
        let row = div()
            .relative()
            .flex()
            .flex_row()
            .size_full()
            .min_h(px(0.0))
            .child(base);
        let row = if frame.placement == WorkPanelPlacement::Hidden {
            row
        } else {
            let focus_handles = self.work_panel_tab_focuses(&state);
            self.render_work_panel_on_row(row, theme, &state, &focus_handles, window, cx)
        };
        div()
            .absolute()
            .top(px(0.0))
            .bottom(px(0.0))
            .left(px(0.0))
            .right(px(0.0))
            .child(row)
    }

    fn work_panel_tab_handlers(
        &self,
        state: &WorkPanelThreadState,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> WorkPanelTabHandlers {
        let preview_key = state
            .active_tab()
            .filter(|tab| tab.file_preview().is_some())
            .map(WorkPanelTab::key);
        let preview = preview_key.and_then(|key| self.work_panel.preview.handlers_for(&key, cx));
        let diff = state
            .active_tab()
            .filter(|tab| tab.file_diff().is_some())
            .and_then(|_| self.current_work_panel_thread_key())
            .and_then(|key| self.work_panel.diff.handlers_for(&key, window, cx));
        WorkPanelTabHandlers {
            select: tab_select_action(cx),
            close: tab_close_action(cx),
            tab_scroll: self.work_panel.tab_strip_scroll.clone(),
            preview,
            diff,
        }
    }

    fn render_work_panel_on_row(
        &self,
        row: Div,
        theme: &Theme,
        state: &WorkPanelThreadState,
        focus_handles: &[WorkPanelTabFocus],
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let frame = self.work_panel_frame_view();
        let handlers = self.work_panel_tab_handlers(state, window, cx);
        let origin = window_focus_origin(window, cx);
        match frame.placement {
            WorkPanelPlacement::Docked => row.child(render_work_panel_panel(
                theme,
                origin,
                state,
                &frame,
                self.work_panel_panel_focus(),
                focus_handles,
                handlers,
            )),
            WorkPanelPlacement::Overlay => {
                let close_press =
                    cx.listener(|this: &mut MainWindow, _: &MouseDownEvent, window, cx| {
                        this.on_work_panel_outside_press(window, cx);
                    });
                row.child(render_work_panel_overlay(
                    theme,
                    origin,
                    state,
                    &frame,
                    self.work_panel_panel_focus(),
                    focus_handles,
                    handlers,
                    close_press,
                ))
            }
            WorkPanelPlacement::Hidden => row,
        }
    }

    fn render_thread_header(
        &self,
        theme: &Theme,
        has_project: bool,
        open: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let toggle_click = cx.listener(|this: &mut MainWindow, _: &ClickEvent, window, cx| {
            this.toggle_work_panel(window, cx);
        });
        let toggle = render_work_panel_toggle(
            theme,
            window_focus_origin(window, cx),
            has_project,
            open,
            self.environment.keyboard_bindings(),
            self.work_panel_toggle_focus(),
            toggle_click,
        );
        div()
            .id(WORK_PANEL_HEADER_ID)
            .debug_selector(|| WORK_PANEL_HEADER_ID.to_string())
            .flex()
            .flex_row()
            .items_center()
            .justify_end()
            .flex_none()
            .w_full()
            .h(px(WORK_PANEL_HEADER_HEIGHT))
            .px(px(CONTROL_PADDING_X))
            .border_b_1()
            .border_color(rgb(theme.palette.border))
            .child(toggle)
    }

    fn render_thread_area(
        &self,
        theme: &Theme,
        main_area: Div,
        has_project: bool,
        open: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let header = self.render_thread_header(theme, has_project, open, window, cx);
        let conversation = div()
            .id(WORK_PANEL_CONVERSATION_ID)
            .debug_selector(|| WORK_PANEL_CONVERSATION_ID.to_string())
            .flex()
            .flex_col()
            .flex_1()
            .w_full()
            .h_full()
            .min_w(px(0.0))
            .child(header)
            .child(main_area);
        div()
            .flex()
            .flex_col()
            .flex_1()
            .w_full()
            .h_full()
            .min_w(px(0.0))
            .child(conversation)
    }

    fn work_panel_tab_focuses(&self, state: &WorkPanelThreadState) -> Vec<WorkPanelTabFocus> {
        state
            .tabs()
            .iter()
            .filter_map(|tab| self.work_panel.tab_focuses.get(&tab.key()).cloned())
            .collect()
    }

    fn reveal_active_work_panel_tab(&self) {
        let state = self.current_work_panel_state();
        if let Some(index) = state.active_index() {
            self.work_panel.tab_strip_scroll.scroll_to_item(index);
        }
    }

    fn focus_work_panel_active_tab(&self, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.current_work_panel_state();
        if let Some(active) = state.active_tab()
            && let Some(focus) = self.work_panel.tab_focuses.get(&active.key())
        {
            let handle = focus.tab.clone();
            window.focus(&handle, cx);
        }
    }

    fn focus_work_panel_after_close(&self, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.current_work_panel_state();
        if let Some(active) = state.active_tab()
            && let Some(focus) = self.work_panel.tab_focuses.get(&active.key())
        {
            let handle = focus.tab.clone();
            window.focus(&handle, cx);
            return;
        }
        if self.work_panel_frame_view().placement == WorkPanelPlacement::Overlay {
            window.focus(&self.work_panel.panel_focus, cx);
            return;
        }
        if let Some(composer) = self.composer_view() {
            let handle = composer.read_with(cx, |composer, cx| composer.focus_handle(cx));
            window.focus(&handle, cx);
        }
    }

    fn on_work_panel_outside_press(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.work_panel.overlay_registered {
            self.finish_close_work_panel_overlay(true, window, cx);
        }
    }

    fn close_work_panel_from_overlay(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.finish_close_work_panel_overlay(false, window, cx);
    }

    fn finish_close_work_panel_overlay(
        &mut self,
        remove_part: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(key) = self.current_work_panel_thread_key() else {
            return;
        };
        let state = self.work_panel.model.thread(&key);
        if state.is_open() {
            self.work_panel.model = self.work_panel.model.clone().set_open(&key, false);
        } else if remove_part {
            return;
        }
        self.cancel_work_panel_preview_drag(cx);
        if remove_part {
            self.open_parts
                .update(cx, |state, _| state.close(OVERLAY_PART_ID));
        }
        self.work_panel.overlay_registered = false;
        let fallback = self.work_panel.toggle_focus.clone();
        self.work_panel
            .overlay_focus_return
            .restore_or(&fallback, window, cx);
        cx.notify();
    }

    fn work_panel_thread_ready(&self) -> bool {
        matches!(
            self.route_view().result(),
            RouteResult::Ready(RouteContent::Thread { .. })
        )
    }

    fn work_panel_has_project(&self) -> bool {
        self.work_panel_thread_ready() && self.route_view().top_bar().project_title.is_some()
    }
}

fn tab_select_action(cx: &mut Context<MainWindow>) -> WorkPanelTabAction {
    let weak = cx.entity().downgrade();
    Rc::new(move |index, _event, window, cx| {
        let _ = weak.update(cx, |view, cx| {
            view.activate_work_panel_tab(index, window, cx)
        });
    })
}

fn tab_close_action(cx: &mut Context<MainWindow>) -> WorkPanelTabAction {
    let weak = cx.entity().downgrade();
    Rc::new(move |index, _event, window, cx| {
        cx.stop_propagation();
        let _ = weak.update(cx, |view, cx| view.close_work_panel_tab(index, window, cx));
    })
}

#[cfg(test)]
mod tests;
