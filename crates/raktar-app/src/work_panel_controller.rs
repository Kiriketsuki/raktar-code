//! Main window wiring for the work panel frame, overlay, focus and shortcuts.

use std::collections::BTreeMap;
use std::rc::Rc;

use gpui::{
    App, ClickEvent, Context, Div, FocusHandle, Global, InteractiveElement, KeyBinding,
    MouseDownEvent, ParentElement, Stateful, Styled, Window, div, px, rgb,
};

use crate::app_lifecycle::fatal_shown;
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

mod file_preview_controller;
use file_preview_controller::FilePreviewRuntime;

pub(crate) struct WorkPanelRuntime {
    model: WorkPanelModel,
    toggle_focus: FocusHandle,
    panel_focus: FocusHandle,
    conversation_focus: FocusHandle,
    tab_focuses: BTreeMap<WorkPanelTabKey, WorkPanelTabFocus>,
    overlay_focus_return: FocusReturn,
    overlay_registered: bool,
    preview: FilePreviewRuntime,
}

impl WorkPanelRuntime {
    pub(crate) fn new(cx: &mut Context<MainWindow>) -> Self {
        Self {
            model: WorkPanelModel::new(),
            toggle_focus: cx.focus_handle(),
            panel_focus: cx.focus_handle(),
            conversation_focus: cx.focus_handle(),
            tab_focuses: BTreeMap::new(),
            overlay_focus_return: FocusReturn::new(),
            overlay_registered: false,
            preview: FilePreviewRuntime::new(),
        }
    }

    fn ensure_tab_focuses(&mut self, cx: &mut Context<MainWindow>) {
        let keys = self.model.tab_keys();
        self.preview.ensure_for_keys(&keys, cx);
        for key in keys {
            self.tab_focuses.entry(key).or_insert_with(|| {
                let tab = cx.focus_handle().tab_stop(true);
                let close = cx.focus_handle().tab_stop(true);
                WorkPanelTabFocus { tab, close }
            });
        }
    }
}

struct WorkPanelActionsBound;

impl Global for WorkPanelActionsBound {}

pub(crate) fn bind_work_panel_shortcuts(cx: &mut App) -> Result<(), String> {
    bind_work_panel_toggle(cx)?;
    bind_close_panel_tab(cx)?;
    if !cx.has_global::<WorkPanelActionsBound>() {
        cx.set_global(WorkPanelActionsBound);
        cx.on_action(|_: &ToggleWorkPanel, cx| dispatch_work_panel_toggle(cx));
        cx.on_action(|_: &ClosePanelTab, cx| dispatch_close_panel_tab(cx));
    }
    Ok(())
}

fn dispatch_work_panel_toggle(cx: &mut App) {
    cx.defer(apply_work_panel_toggle);
}

fn dispatch_close_panel_tab(cx: &mut App) {
    cx.defer(apply_close_panel_tab);
}

fn apply_work_panel_toggle(cx: &mut App) {
    let windows = cx.windows();
    for window in windows {
        if let Some(handle) = window.downcast::<MainWindow>() {
            let _ = handle.update(cx, |view, window, cx| {
                if view.work_panel_shortcut_allowed(cx) {
                    view.toggle_work_panel(window, cx);
                }
            });
        }
    }
}

fn apply_close_panel_tab(cx: &mut App) {
    let windows = cx.windows();
    for window in windows {
        if let Some(handle) = window.downcast::<MainWindow>() {
            let _ = handle.update(cx, |view, window, cx| {
                if view.work_panel_shortcut_allowed(cx) {
                    view.close_active_work_panel_tab(window, cx);
                }
            });
        }
    }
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
    let chord = effective_work_panel_toggle_chord();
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
    let chord = effective_close_panel_tab_chord();
    let text = chord_keybinding_text(&chord, Platform::current());
    let binding = match KeyBinding::load(&text, Box::new(ClosePanelTab), None, false, None, cx) {
        Ok(binding) => binding,
        Err(error) => return Err(error.to_string()),
    };
    cx.bind_keys([binding]);
    Ok(())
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

    pub fn work_panel_toggle_focus(&self) -> &FocusHandle {
        &self.work_panel.toggle_focus
    }

    pub fn work_panel_panel_focus(&self) -> &FocusHandle {
        &self.work_panel.panel_focus
    }

    pub fn work_panel_conversation_focus(&self) -> &FocusHandle {
        &self.work_panel.conversation_focus
    }

    pub fn work_panel_has_focus(&self, window: &Window) -> bool {
        if self.work_panel.panel_focus.is_focused(window) {
            return true;
        }
        let state = self.current_work_panel_state();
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
        let next = self
            .work_panel
            .model
            .clone()
            .open_preview(&key, file_path, line_target);
        self.work_panel.model = next;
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
        let next = self.work_panel.model.clone().open_diff(&key);
        self.work_panel.model = next;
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
        let next = self.work_panel.model.clone().activate(&key, index);
        self.work_panel.model = next;
        self.mark_work_panel_front_context();
        let state = self.current_work_panel_state();
        if state.is_open() {
            self.focus_work_panel_active_tab(window, cx);
        }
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
        self.sync_work_panel_overlay(Some(&mut *window), cx);
        if focused_before {
            self.focus_work_panel_after_close(window, cx);
        }
        cx.notify();
    }

    pub fn close_active_work_panel_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.current_work_panel_state();
        let Some(index) = state.active_index() else {
            return;
        };
        self.close_work_panel_tab(index, window, cx);
    }

    pub(crate) fn sync_work_panel_overlay(
        &mut self,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        self.refresh_work_panel_preview_on_front_change(cx);
        self.work_panel.ensure_tab_focuses(cx);
        let view = self.work_panel_frame_view();
        let should_register = view.placement == WorkPanelPlacement::Overlay;
        if should_register && !self.work_panel.overlay_registered {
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
                self.work_panel
                    .overlay_focus_return
                    .restore_or(&fallback, window, cx);
            }
        }
    }

    pub(crate) fn render_work_panel_route(
        &self,
        theme: &Theme,
        route_content: Div,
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
        let base = self.render_thread_area(theme, route_content, has_project, open, cx);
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
            self.render_work_panel_on_row(row, theme, &state, &focus_handles, cx)
        };
        div()
            .absolute()
            .top(px(0.0))
            .bottom(px(0.0))
            .left(px(0.0))
            .right(px(0.0))
            .child(row)
    }

    fn render_work_panel_on_row(
        &self,
        row: Div,
        theme: &Theme,
        state: &WorkPanelThreadState,
        focus_handles: &[WorkPanelTabFocus],
        cx: &mut Context<Self>,
    ) -> Div {
        let frame = self.work_panel_frame_view();
        let preview_key = state
            .active_tab()
            .filter(|tab| tab.file_preview().is_some())
            .map(WorkPanelTab::key);
        let preview = preview_key.and_then(|key| self.work_panel.preview.handlers_for(&key, cx));
        let handlers = WorkPanelTabHandlers {
            select: tab_select_action(cx),
            close: tab_close_action(cx),
            preview,
        };
        match frame.placement {
            WorkPanelPlacement::Docked => row.child(render_work_panel_panel(
                theme,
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
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let platform = Platform::current();
        let toggle_click = cx.listener(|this: &mut MainWindow, _: &ClickEvent, window, cx| {
            this.toggle_work_panel(window, cx);
        });
        let toggle = render_work_panel_toggle(
            theme,
            has_project,
            open,
            platform,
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
        cx: &mut Context<Self>,
    ) -> Div {
        let header = self.render_thread_header(theme, has_project, open, cx);
        let conversation = div()
            .id(WORK_PANEL_CONVERSATION_ID)
            .debug_selector(|| WORK_PANEL_CONVERSATION_ID.to_string())
            .track_focus(&self.work_panel.conversation_focus)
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

    fn focus_work_panel_active_tab(&self, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.current_work_panel_state();
        let Some(active) = state.active_tab() else {
            return;
        };
        let Some(focus) = self.work_panel.tab_focuses.get(&active.key()) else {
            return;
        };
        let handle = focus.tab.clone();
        window.focus(&handle, cx);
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
        window.focus(&self.work_panel.conversation_focus, cx);
    }

    fn on_work_panel_outside_press(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.work_panel.overlay_registered {
            return;
        }
        self.close_work_panel_overlay(window, cx);
    }

    fn close_work_panel_overlay(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(key) = self.current_work_panel_thread_key() else {
            return;
        };
        let state = self.work_panel.model.thread(&key);
        if !state.is_open() {
            return;
        }
        self.work_panel.model = self.work_panel.model.clone().set_open(&key, false);
        self.open_parts
            .update(cx, |state, _| state.close(OVERLAY_PART_ID));
        self.work_panel.overlay_registered = false;
        let fallback = self.work_panel.toggle_focus.clone();
        self.work_panel
            .overlay_focus_return
            .restore_or(&fallback, window, cx);
        cx.notify();
    }

    fn close_work_panel_from_overlay(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(key) = self.current_work_panel_thread_key() else {
            return;
        };
        let state = self.work_panel.model.thread(&key);
        if state.is_open() {
            self.work_panel.model = self.work_panel.model.clone().set_open(&key, false);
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
            view.activate_work_panel_tab(index, window, cx);
        });
    })
}

fn tab_close_action(cx: &mut Context<MainWindow>) -> WorkPanelTabAction {
    let weak = cx.entity().downgrade();
    Rc::new(move |index, _event, window, cx| {
        cx.stop_propagation();
        let _ = weak.update(cx, |view, cx| {
            view.close_work_panel_tab(index, window, cx);
        });
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::main_window::AppRuntime;
    use crate::route_view::{CatalogData, ProjectRow, ThreadData, ThreadRow};
    use crate::shell_runner::ShellHandle;
    use crate::storage::FileStateStore;
    use crate::window_placement::{Placement, PlacementTracker};
    use gpui::{KeyDownEvent, KeyUpEvent, Keystroke, TestAppContext, VisualTestContext};
    use raktar_client::{CatalogPhase, ThreadPhase};
    use std::time::Instant;

    fn toggle_key() -> &'static str {
        if cfg!(target_os = "macos") {
            "cmd-alt-b"
        } else {
            "ctrl-alt-b"
        }
    }

    fn close_tab_key() -> &'static str {
        if cfg!(target_os = "macos") {
            "cmd-w"
        } else {
            "ctrl-w"
        }
    }

    fn draw(cx: &mut VisualTestContext) {
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        cx.run_until_parked();
    }

    fn press(cx: &mut VisualTestContext, key: &'static str) {
        cx.simulate_event(KeyDownEvent {
            keystroke: Keystroke::parse(key).expect("keystroke"),
            is_held: false,
            prefer_character_input: false,
        });
        cx.simulate_event(KeyUpEvent {
            keystroke: Keystroke::parse(key).expect("keystroke"),
        });
        cx.run_until_parked();
    }

    fn open_ready_panel(view: &mut MainWindow, window: &mut Window, cx: &mut Context<MainWindow>) {
        view.install_window(window, cx);
        view.open_route(
            Route::Thread {
                environment_id: "env-1".to_string(),
                thread_id: "t1".to_string(),
            },
            window,
            cx,
        );
        let catalog = CatalogData {
            phase: CatalogPhase::Live,
            projects: vec![ProjectRow {
                project_id: "p1".to_string(),
                title: "Work".to_string(),
                workspace_root: String::new(),
                updated_at: None,
            }]
            .into(),
            threads: vec![ThreadRow {
                thread_id: "t1".to_string(),
                project_id: "p1".to_string(),
                title: "Alpha".to_string(),
                retired: false,
                created_at: None,
                last_person_message_at: None,
            }]
            .into(),
        };
        view.apply_catalog_data(catalog, cx);
        view.apply_thread_data(
            Some(ThreadData {
                thread_id: "t1".to_string(),
                revision: 0,
                phase: ThreadPhase::Live,
                has_projection: true,
                failure: None,
                absent: false,
                title: Some("Alpha".to_string()),
                note: None,
                projection: None,
                item_overrides: None,
            }),
            cx,
        );
        view.open_work_panel_preview("a.rs", None, window, cx);
        view.open_work_panel_preview("b.rs", None, window, cx);
        view.app_shown = false;
        let root = view.root_focus().clone();
        window.focus(&root, cx);
    }

    #[gpui::test]
    fn b222_boot_shortcuts_do_nothing_with_a_ready_thread(cx: &mut TestAppContext) {
        cx.update(|app| {
            app.set_global(AppRuntime::new(
                None::<ShellHandle>,
                PlacementTracker::new(Placement {
                    x: 0,
                    y: 0,
                    width: 1400,
                    height: 800,
                    maximized: false,
                }),
                None::<FileStateStore>,
                Instant::now(),
            ));
        });
        let (view, visual) = cx.add_window_view(|_, cx| MainWindow::new(cx));
        view.update_in(visual, |view, window, cx| {
            open_ready_panel(view, window, cx);
        });
        visual.update(|_window, app| {
            bind_work_panel_shortcuts(app).expect("bind shortcuts");
        });
        draw(visual);
        press(visual, toggle_key());
        draw(visual);
        let state = view.read_with(visual, |view, _| view.current_work_panel_state());
        assert!(state.is_open());
        assert_eq!(state.tabs().len(), 2);
        assert_eq!(state.active_index(), Some(1));
        press(visual, close_tab_key());
        draw(visual);
        let state = view.read_with(visual, |view, _| view.current_work_panel_state());
        assert!(state.is_open());
        assert_eq!(state.tabs().len(), 2);
        assert_eq!(state.active_index(), Some(1));
    }
}
