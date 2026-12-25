//! GPUI views and app wiring for the main window of spec 08.

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    App, AppContext, ClickEvent, Context, Div, Entity, FocusHandle, InteractiveElement,
    IntoElement, MouseButton, MouseDownEvent, ParentElement, Render, Styled, Subscription, Task,
    TitlebarOptions, Window, WindowBackgroundAppearance, WindowBounds, WindowDecorations,
    WindowHandle, WindowOptions, div, point, px, rgb, size,
};

use crate::add_step_view::AddStepView;
pub use crate::app_lifecycle::AppRuntime;
pub use crate::app_lifecycle::install_quit_observer;
use crate::app_lifecycle::{
    bounds_changed, current_placement, drain_shell_events, duration_ms, fatal_shown,
    flush_state_on_close, has_shell, latest_state_write_due_ms, poll_placement, poll_state_writer,
    retry_shell, runtime_now, save_placement_on_close, saved_sidebar_open, snapshot_error,
    take_local_state_write_failures, window_bounds_of,
};
use crate::appearance::{apply_theme, install_appearance_observer};
use crate::boot_view::{BootContent, MainContent, MainViewState};
use crate::connection_notice::{ConnectionNotice, ConnectionNoticeModel};
use crate::control_look::{
    control_focus_handle, install_focus_origin, remove_window_focus_state, sync_focus_origin,
    update_window_composer_focus, window_focus_origin, with_window_focus_watcher,
};
use crate::control_look_rule::FocusArea;
use crate::environment_data::EnvironmentViewData;
use crate::environment_view::{AppliedShortcuts, initial_shortcuts};
use crate::error_notice::ErrorOrigin;
use crate::focus_return::FocusReturn;
use crate::launcher::{LauncherConfig, LocalServerLauncher};
use crate::local_state::{
    LOCAL_STATE_WRITE_FAILED_NOTICE_ID, LOCAL_STATE_WRITE_FAILED_NOTICE_TEXT,
};
use crate::main_window_boot::render_main_content;
pub(crate) use crate::main_window_boot::{heading_text, main_content_area};
use crate::notice_layer::NoticeLayer;
use crate::notice_view::StandingNoticeView;
use crate::notices::{Notice, NoticeKind};
use crate::open_parts_state::OpenPartsState;
use crate::preferences::DevicePreferences;
use crate::route_view::{RouteContent, RouteResult, RouteView};
use crate::settings_reset_host::SettingsResetHost;
use crate::settings_ui::SettingsUi;
use crate::shell_connection::LocalConnectionShell;
use crate::shell_runner::{SHELL_POLL_INTERVAL, ShellEvent, ShellHandle, ShellSnapshot};
use crate::sidebar_controller::bind_sidebar_shortcut;
use crate::sidebar_frame::SidebarFrame;
use crate::storage::{FileStateStore, LocalStateStore, app_data_dir};
use crate::system_clock::SystemClockFormat;
use crate::texts::APP_ID;
use crate::theme::{
    TRAFFIC_LIGHT_INSET_X, TRAFFIC_LIGHT_INSET_Y, Theme, WINDOW_DEFAULT_WIDTH, WINDOW_MIN_HEIGHT,
    WINDOW_MIN_WIDTH,
};
use crate::timeline_view::TimelineView;
use crate::top_bar::top_bar_drag_watcher;
use crate::top_bar_rule::TopBarDragState;
use crate::welcome_gate_host::WelcomeGateHost;
use crate::window_frame::{
    bounds_from_placement, placement_mode_for_app, preserves_normal_bounds_on_maximize,
    resize_frame_for_window, resolve_initial_placement, start_window_resize, with_resize_overlay,
};
use crate::window_placement::{Placement, PlacementMode, PlacementTracker};
use crate::window_title::window_title;

const SETTLE_POLL_MARGIN_MS: i64 = 1_000;

/// Start the local server, then create the hidden main window. Spec 08 B1 to B5.
pub fn start_app(cx: &mut App) {
    let Some((state_home, store, placement, mode)) = prepare_state(cx) else {
        return;
    };
    let Some((handle, origin)) = start_local_shell(cx, state_home) else {
        return;
    };
    let tracker = PlacementTracker::new_with_mode(placement, mode)
        .with_preserve_normal_bounds(preserves_normal_bounds_on_maximize(cx));
    cx.set_global(AppRuntime::new(Some(handle), tracker, Some(store), origin));
    install_quit_observer(cx);
    open_main_window(cx);
}

/// Reopen the main window on app activation when no window is open. Spec 08 B12 and E2.
pub fn reopen_main_window(cx: &mut App) {
    let fatal = fatal_shown(cx);
    if !fatal && cx.windows().is_empty() {
        open_main_window(cx);
    }
}

fn prepare_state(cx: &mut App) -> Option<(PathBuf, FileStateStore, Placement, PlacementMode)> {
    let state_home = app_data_dir();
    let preferences = match state_home.as_ref() {
        Ok(folder) => FileStateStore::new(folder.clone()).load_preferences(),
        Err(_) => DevicePreferences::default(),
    };
    cx.set_global(preferences);
    cx.set_global(SystemClockFormat::load());
    apply_theme(cx, &preferences);
    let state_home = match state_home {
        Ok(folder) => folder,
        Err(error) => {
            open_error_window(cx, ErrorOrigin::Startup, error.message().to_string());
            return None;
        }
    };
    let store = FileStateStore::new(state_home.clone());
    let mode = placement_mode_for_app(cx);
    let placement = resolve_initial_placement(cx, mode, store.load_saved_window_placement());
    Some((state_home, store, placement, mode))
}

fn start_local_shell(cx: &mut App, state_home: PathBuf) -> Option<(ShellHandle, Instant)> {
    let launcher = match LocalServerLauncher::new(LauncherConfig::new(state_home)) {
        Ok(launcher) => launcher,
        Err(error) => {
            open_error_window(cx, ErrorOrigin::Startup, error.message().to_string());
            return None;
        }
    };
    let mut shell = LocalConnectionShell::new(launcher);
    if let Err(error) = shell.start(Duration::ZERO) {
        open_error_window(cx, ErrorOrigin::Startup, error.message().to_string());
        return None;
    }
    let origin = Instant::now();
    match ShellHandle::spawn(shell, origin) {
        Ok(handle) => Some((handle, origin)),
        Err(error) => {
            open_error_window(cx, ErrorOrigin::Startup, error.message().to_string());
            None
        }
    }
}

/// Open the main window hidden. It shows after the first draw is ready. Spec 08 B2.
pub fn open_main_window(cx: &mut App) {
    if let Err(message) = bind_sidebar_shortcut(cx) {
        open_error_window(cx, ErrorOrigin::Startup, message);
        return;
    }
    if let Err(message) = crate::work_panel_controller::bind_work_panel_shortcuts(cx) {
        open_error_window(cx, ErrorOrigin::Startup, message);
        return;
    }
    let placement = current_placement(cx)
        .unwrap_or_else(|| resolve_initial_placement(cx, placement_mode_for_app(cx), None));
    let title = window_title(None, None);
    let options = main_window_options(placement, title);
    let opened = cx.open_window(options, |window, cx| {
        install_appearance_observer(window, cx);
        let view = cx.new(MainWindow::new);
        view.update(cx, |this, cx| this.install_window(window, cx));
        view
    });
    reveal_main_window(cx, opened);
}

fn main_window_options(placement: Placement, title: String) -> WindowOptions {
    let bounds = bounds_from_placement(placement);
    let window_bounds = if placement.maximized {
        WindowBounds::Maximized(bounds)
    } else {
        WindowBounds::Windowed(bounds)
    };
    WindowOptions {
        window_bounds: Some(window_bounds),
        titlebar: Some(TitlebarOptions {
            title: Some(title.into()),
            appears_transparent: true,
            traffic_light_position: Some(point(
                px(TRAFFIC_LIGHT_INSET_X),
                px(TRAFFIC_LIGHT_INSET_Y),
            )),
        }),
        show: false,
        window_min_size: Some(size(
            px(WINDOW_MIN_WIDTH as f32),
            px(WINDOW_MIN_HEIGHT as f32),
        )),
        window_background: WindowBackgroundAppearance::Opaque,
        window_decorations: Some(WindowDecorations::Client),
        app_id: Some(APP_ID.to_string()),
        ..Default::default()
    }
}

fn reveal_main_window(cx: &mut App, opened: Task<gpui::Result<WindowHandle<MainWindow>>>) {
    cx.spawn(async move |cx| match opened.await {
        Ok(handle) => {
            let fatal = cx.update(|cx| fatal_shown(cx));
            if !fatal
                && handle
                    .update(&mut *cx, |_view, window, _cx| window.activate_window())
                    .is_ok()
            {
                cx.update(|cx| cx.activate(true));
            }
        }
        Err(_error) => {
            // Without a main window the app cannot run.
            cx.update(|cx| cx.quit());
        }
    })
    .detach();
}

struct MainWindowInternals {
    applied_title: Option<String>,
    retry_focus: FocusHandle,
    _poll_task: Task<()>,
}

impl MainWindowInternals {
    fn new(cx: &mut Context<MainWindow>) -> Self {
        Self {
            applied_title: None,
            retry_focus: control_focus_handle(cx),
            _poll_task: shell_poll_task(cx),
        }
    }
}

/// Main window view. Its content is a pure view model plus the top bar strip.
pub struct MainWindow {
    pub(crate) state: MainViewState,
    pub(crate) welcome_gate: WelcomeGateHost,
    pub(crate) view: RouteView,
    pub(crate) timeline: Entity<TimelineView>,
    pub(crate) app_shown: bool,
    pub(crate) home_note: Option<&'static str>,
    pub(crate) frame: SidebarFrame,
    pub(crate) thread_list: crate::thread_list_view::ThreadListView,
    pub(crate) row_menu: crate::row_menu_host::RowMenuHost,
    pub(crate) thread_rename: crate::thread_rename_host::ThreadRenameHost,
    pub(crate) thread_delete: crate::thread_delete_host::ThreadDeleteHost,
    pub(crate) sidebar_discard: crate::sidebar_discard_host::SidebarDiscardHost,
    pub(crate) visits: crate::thread_visit_host::VisitHost,
    pub(crate) open_parts: Entity<OpenPartsState>,
    pub(crate) settings_ui: SettingsUi,
    pub(crate) settings_reset: SettingsResetHost,
    pub(crate) add_step: Entity<AddStepView>,
    pub(crate) notice_layer: NoticeLayer,
    pub(crate) sidebar_toggle_focus: FocusHandle,
    pub(crate) sidebar_overlay_focus: FocusHandle,
    pub(crate) overlay_focus_return: FocusReturn,
    pub(crate) drafts: crate::draft_host::DraftHost,
    pub(crate) composer: crate::composer_host::ComposerHost,
    pub(crate) queue: crate::queue_host::QueueHost,
    pub(crate) stop: crate::stop_host::StopHost,
    pub(crate) run_failure: crate::run_failure_host::RunFailureHost,
    pub(crate) work_panel: crate::work_panel_controller::WorkPanelRuntime,
    pub(crate) notice_model: ConnectionNoticeModel,
    pub(crate) current_notice: Option<ConnectionNotice>,
    pub(crate) notice_view: Option<Entity<StandingNoticeView>>,
    pub(crate) environment: EnvironmentViewData,
    pub(crate) applied_shortcuts: AppliedShortcuts,
    pub(crate) binding_call:
        Option<std::sync::Arc<dyn crate::keyboard_bindings_wiring::BindingCall>>,
    internals: MainWindowInternals,
    pub(crate) minimize_focus: FocusHandle,
    pub(crate) maximize_focus: FocusHandle,
    pub(crate) close_focus: FocusHandle,
    pub(crate) home_focus: FocusHandle,
    pub(crate) notice_focus: FocusHandle,
    pub(crate) notice_copy_focus: FocusHandle,
    pub(crate) root_focus: FocusHandle,
    pub(crate) last_focus_area: FocusArea,
    pub(crate) last_focused_handle: Option<FocusHandle>,
    pub(crate) top_bar_drag: Rc<Cell<TopBarDragState>>,
    pub(crate) _subscriptions: Vec<Subscription>,
}

impl MainWindow {
    pub fn new(cx: &mut Context<Self>) -> Self {
        crate::text_field::install_text_field_focus(cx);
        install_focus_origin(cx);
        let root_focus = cx.focus_handle();
        let open_parts = cx.new(|_| OpenPartsState::new());
        Self::from_parts(cx, root_focus, open_parts)
    }

    fn from_parts(cx: &mut Context<Self>, r: FocusHandle, p: Entity<OpenPartsState>) -> Self {
        Self {
            state: MainViewState::new(),
            welcome_gate: WelcomeGateHost::new(cx),
            view: RouteView::new(),
            timeline: cx.new(|cx| TimelineView::new_with_free_focus(r.clone(), cx)),
            app_shown: false,
            home_note: None,
            frame: SidebarFrame::new(WINDOW_DEFAULT_WIDTH, saved_sidebar_open(cx), false),
            thread_list: crate::thread_list_view::ThreadListView::new(cx),
            row_menu: crate::row_menu_host::RowMenuHost::new(cx, p.clone()),
            thread_rename: crate::thread_rename_host::ThreadRenameHost::new(),
            thread_delete: crate::thread_delete_host::ThreadDeleteHost::new(cx, p.clone()),
            sidebar_discard: crate::sidebar_discard_host::SidebarDiscardHost::new(cx),
            visits: crate::thread_visit_host::VisitHost::new(cx),
            settings_ui: SettingsUi::new(cx, p.clone(), r.clone()),
            settings_reset: SettingsResetHost::new(cx, p.clone()),
            add_step: cx.new(|cx| AddStepView::new(cx, p.clone())),
            composer: new_composer_host(cx, &p),
            open_parts: p,
            notice_layer: NoticeLayer::new(),
            sidebar_toggle_focus: control_focus_handle(cx),
            sidebar_overlay_focus: cx.focus_handle(),
            overlay_focus_return: FocusReturn::new(),
            drafts: crate::draft_host::DraftHost::new(),
            queue: crate::queue_host::QueueHost::new(cx),
            stop: crate::stop_host::StopHost::new(cx),
            run_failure: crate::run_failure_host::RunFailureHost::new(cx),
            work_panel: crate::work_panel_controller::WorkPanelRuntime::new(cx),
            notice_model: ConnectionNoticeModel::new(),
            current_notice: None,
            notice_view: None,
            environment: EnvironmentViewData::NotReadYet,
            applied_shortcuts: initial_shortcuts(cx),
            binding_call: None,
            internals: MainWindowInternals::new(cx),
            minimize_focus: control_focus_handle(cx),
            maximize_focus: control_focus_handle(cx),
            close_focus: control_focus_handle(cx),
            home_focus: control_focus_handle(cx),
            notice_focus: control_focus_handle(cx),
            notice_copy_focus: control_focus_handle(cx),
            root_focus: r,
            last_focus_area: FocusArea::Other,
            last_focused_handle: None,
            top_bar_drag: Rc::new(Cell::new(TopBarDragState::new())),
            _subscriptions: Vec::new(),
        }
    }

    pub fn install_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.frame = self.frame.clone().resized(viewport_width(window));
        self.notice_layer.install(window, cx);
        self.install_welcome_gate(window, cx);
        let appearance = cx.observe_window_appearance(window, |_view, window, cx| {
            window.refresh();
            cx.notify();
        });
        self._subscriptions.push(appearance);
        let preferences = cx.observe_global::<DevicePreferences>(|view, cx| {
            view.timeline
                .update(cx, |timeline, cx| timeline.refresh_clock(cx));
            cx.notify();
        });
        self._subscriptions.push(preferences);
        let subscription = cx.observe_window_bounds(window, |view, window, cx| {
            view.on_bounds_changed(window, cx);
        });
        self._subscriptions.push(subscription);
        let focus_lost = cx.on_focus_lost(window, |view, window, cx| {
            view.restore_focus_after_loss(window, cx);
        });
        self._subscriptions.push(focus_lost);
        self.install_timeline_events(window, cx);
        self.install_drafts(window, cx);
        self.install_chooser_events(cx);
        self.install_thread_actions(cx);
        self.install_add_step_events(window, cx);
        self.install_providers_events(window, cx);
        self.install_keyboard_bindings_events(window, cx);
        self.install_settings_reset(window, cx);
        let activation = cx.observe_window_activation(window, |view, window, cx| {
            view.on_window_activation(window, cx);
        });
        self._subscriptions.push(activation);
        window.on_window_should_close(cx, |window, cx| {
            remove_window_focus_state(window.window_handle(), cx);
            save_placement_on_close(window, cx);
            flush_state_on_close(cx);
            true
        });
        if let Some(message) = snapshot_error(cx) {
            open_error_window(cx, ErrorOrigin::Running, message);
        }
        self.internals.applied_title = None;
        self.apply_window_title(window);
        // Window shortcuts dispatch from the focused node, so start at the root.
        window.focus(&self.root_focus, cx);
    }

    fn on_window_activation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        crate::control_hint::on_window_hint_activation(window, cx);
        self.sync_thread_visit_focus(window, cx);
        if !window.is_window_active() {
            self.top_bar_drag.set(TopBarDragState::new());
            self.cancel_work_panel_preview_drag(cx);
            self.cancel_keyboard_bindings_recording(cx);
            self.sync_composer_focus_for_approvals(window, cx);
            return;
        }
        let next = match cx.try_global::<SystemClockFormat>() {
            Some(current) => {
                let mut next = current.clone();
                next.refresh();
                if next == *current { None } else { Some(next) }
            }
            None => None,
        };
        if let Some(next) = next {
            cx.set_global(next);
        }
        self.timeline
            .update(cx, |timeline, cx| timeline.refresh_clock(cx));
        self.on_window_activation_composer(window, cx);
        self.sync_composer_focus_for_approvals(window, cx);
        cx.notify();
    }

    /// Advance past scheduled state write delays in tests.
    /// Deadlines use the real clock, so a fixed one second poll can run too early on a slow host.
    pub fn poll_state_writes_due(&mut self, cx: &mut Context<Self>) {
        let floor = duration_ms(runtime_now(&*cx)).saturating_add(SETTLE_POLL_MARGIN_MS);
        let due_ms = latest_state_write_due_ms(cx).unwrap_or(floor).max(floor);
        self.poll_at(
            Duration::from_millis(u64::try_from(due_ms).unwrap_or(0)),
            cx,
        );
    }
    pub fn poll_at(&mut self, now: Duration, cx: &mut Context<Self>) {
        let events = drain_shell_events(cx);
        let mut changed = false;
        for event in events {
            changed |= self.apply_shell_event(event, now, cx);
        }
        self.sync_add_step_environment(cx);
        self.sync_providers_page(cx);
        self.sync_keyboard_bindings_page(cx);
        self.poll_add_step(cx);
        self.poll_send_saves(cx);
        self.tick_approval_hold(cx);
        if self.state.app_ready() && !self.app_shown {
            self.set_app_shown();
            changed = true;
        }
        self.refresh_connection_notice(now, cx);
        self.apply_preference_outcomes(poll_state_writer(now, cx), cx);
        if take_local_state_write_failures(cx).any() {
            self.push_notice(
                Notice::timed(
                    LOCAL_STATE_WRITE_FAILED_NOTICE_ID,
                    NoticeKind::Error,
                    LOCAL_STATE_WRITE_FAILED_NOTICE_TEXT.to_string(),
                ),
                cx,
            );
            changed = true;
        }
        self.poll_welcome_gate(now, cx);
        poll_placement(now, cx);
        let migrating = matches!(
            self.state.content(now),
            MainContent::Boot(BootContent {
                migration: Some(_),
                ..
            })
        );
        if changed || migrating {
            cx.notify();
        }
    }

    fn apply_snapshot_event(&mut self, snapshot: ShellSnapshot, cx: &mut Context<Self>) -> bool {
        self.apply_snapshot_with_draft_cleanup(snapshot, cx);
        self.sync_timeline_connection(cx);
        self.fail_mode_commands_on_connection_loss(cx);
        self.apply_saved_text_recovery(cx);
        self.sync_approval_connection(cx);
        self.on_connection_changed_for_approvals(cx);
        self.sync_stop_connection(cx);
        self.sync_rename_for_connection(cx);
        self.sync_queue_connection(cx);
        self.sync_pending_thread_visits(cx);
        self.sync_keyboard_bindings_page(cx);
        true
    }

    pub fn apply_shell_event(
        &mut self,
        event: ShellEvent,
        now: Duration,
        cx: &mut Context<Self>,
    ) -> bool {
        match event {
            ShellEvent::Migration(report) => {
                self.state.apply_migration(report, now);
                true
            }
            ShellEvent::ProcessEnded => {
                self.state.process_ended();
                self.timeline_connection_lost(cx);
                true
            }
            ShellEvent::Effects(effects) => {
                self.state.apply_effects(&effects);
                if let Some(message) = crate::second_start::fatal_effect_message(&effects) {
                    open_error_window(cx, ErrorOrigin::Startup, message);
                }
                true
            }
            ShellEvent::Snapshot(snapshot) => self.apply_snapshot_event(snapshot, cx),
            ShellEvent::Catalog(data) => {
                self.apply_catalog_data(data, cx);
                true
            }
            ShellEvent::Thread(data) => {
                self.apply_thread_data(data, cx);
                true
            }
            ShellEvent::Environment(data) => {
                self.apply_environment_data(data, cx);
                true
            }
            ShellEvent::Error(error) => {
                open_error_window(cx, ErrorOrigin::Running, error.message().to_string());
                false
            }
            ShellEvent::RetryStarted => {
                self.welcome_gate.end_reload_wait();
                false
            }
            event => self.apply_workspace_or_thread_event(event, cx),
        }
    }

    fn apply_workspace_or_thread_event(
        &mut self,
        event: ShellEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        match event {
            ShellEvent::ProjectCreate { command_id, result } => {
                self.add_step.update(cx, |step, cx| {
                    step.apply_project_result(&command_id, result, cx);
                });
                true
            }
            ShellEvent::FileContent { read_id, result } => {
                self.apply_file_content_event(read_id, result, cx);
                true
            }
            ShellEvent::FileDiff { read_id, result } => {
                self.apply_file_diff_event(read_id, result, cx);
                true
            }
            ShellEvent::HistoryPage {
                request_id,
                thread_id,
                token,
                result,
            } => self.apply_history_page_result(request_id, thread_id, token, result, cx),
            event => self.apply_settings_or_thread_event(event, cx),
        }
    }

    fn apply_settings_or_thread_event(
        &mut self,
        event: ShellEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        match event {
            ShellEvent::LocalAgentSettingsUpdate { command_id, result } => {
                self.apply_providers_event(
                    crate::providers_form_model::ProvidersEvent::SaveReply { command_id, result },
                    cx,
                );
                true
            }
            ShellEvent::ServerSettingsReset { command_id, result } => {
                self.apply_settings_reset_reply(command_id, result.map(|_| ()), cx);
                true
            }
            ShellEvent::CheckRequest { command_id, result } => {
                self.observe_notice_check_result(&command_id, &result, cx);
                self.apply_providers_event(
                    crate::providers_form_model::ProvidersEvent::CheckReply { command_id, result },
                    cx,
                );
                true
            }
            ShellEvent::KeyboardBindingSave { command_id, result } => {
                self.on_keyboard_binding_save_reply(command_id, result, cx);
                true
            }
            ShellEvent::KeyboardBindingReset { command_id, result } => {
                self.on_keyboard_binding_reset_reply(command_id, result, cx);
                true
            }
            event => self.apply_thread_shell_event(event, cx),
        }
    }

    fn on_bounds_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.resize_sidebar_frame(viewport_width(window), window, cx);
        self.sync_work_panel_overlay_on_resize(window, cx);
        let (bounds, maximized) = window_bounds_of(window);
        let now = runtime_now(&*cx);
        bounds_changed(cx, bounds, maximized, now);
    }

    fn retry(&mut self, cx: &mut Context<Self>) {
        if let Some(message) = retry_shell(cx) {
            open_error_window(cx, ErrorOrigin::Running, message);
        }
    }

    fn apply_window_title(&mut self, window: &mut Window) {
        let title = self.view.window_title();
        if self.internals.applied_title.as_deref() != Some(title.as_str()) {
            window.set_window_title(&title);
            self.internals.applied_title = Some(title);
        }
    }
}

impl Render for MainWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        sync_focus_origin(window, cx);
        self.flush_pending_thread_action_ui(window, cx);
        update_window_composer_focus(window, self.active_composer_focus(cx), cx);
        self.record_current_focus(window, cx);
        let theme = current_theme(cx);
        self.apply_window_title(window);
        let now = runtime_now(&*cx);
        let content = self.state.content(now);
        let retry_click =
            cx.listener(|this: &mut MainWindow, _: &ClickEvent, _window, cx| this.retry(cx));
        let thread_frame_flush = self.thread_frame_flush();
        let main_area = if self.app_shown {
            self.render_app_area(&theme, window, cx)
        } else {
            render_main_content(
                &theme,
                content,
                &self.internals.retry_focus,
                window_focus_origin(window, cx),
                retry_click,
            )
        };
        let top_bar = self.render_top_bar_with_control(&theme, window, cx);
        let mut root = self.build_root_div(&theme, top_bar, cx);
        if self.app_shown
            && !self.route_has_composer()
            && let Some(notice) = self.notice_view.clone()
        {
            root = root.child(notice);
        }
        let content_row = if thread_frame_flush {
            self.render_frame_content_flush(&theme, main_area, window, cx)
        } else {
            self.render_frame_content(&theme, main_area, window, cx)
        };
        let frame = resize_frame_for_window(window, cx);
        if self.has_open_overlay(cx) {
            self.top_bar_drag.set(TopBarDragState::new());
        }
        let root = root.child(content_row).child(self.add_step.clone());
        let root = self.with_thread_action_layers(root, cx);
        let root = self.settings_ui.with_screen(root);
        let root = self.settings_reset.with_dialog_layer(root, window, cx);
        let layered = self.notice_layer.with_layer(root, window, cx);
        with_resize_overlay(layered, &theme, frame, start_window_resize)
    }
}

impl MainWindow {
    fn build_root_div(
        &self,
        theme: &Theme,
        top_bar: Div,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        with_window_focus_watcher(
            div()
                .id("main-window-root")
                .debug_selector(|| "main-window-root".to_string())
                .relative()
                .flex()
                .flex_col()
                .size_full()
                .track_focus(&self.root_focus)
                .bg(rgb(theme.palette.background)),
        )
        .on_action(cx.listener(MainWindow::on_toggle_sidebar_action))
        .on_action(cx.listener(MainWindow::on_new_thread_action))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this: &mut MainWindow, _: &MouseDownEvent, window, cx| {
                this.on_overlay_outside_press(window, cx)
            }),
        )
        .capture_key_down(cx.listener(MainWindow::on_root_capture_key_down))
        .on_key_down(cx.listener(MainWindow::on_root_key_down))
        .child(self.recording_mouse_watcher(cx))
        .child(self.top_bar_drag_watcher(cx))
        .child(top_bar)
    }

    fn has_open_overlay(&self, cx: &App) -> bool {
        self.frame.overlay_open() || !self.open_parts.read(cx).is_empty()
    }

    fn top_bar_drag_watcher(&self, cx: &Context<Self>) -> gpui::AnyElement {
        let weak = cx.weak_entity();
        top_bar_drag_watcher(
            Rc::clone(&self.top_bar_drag),
            move |cx| {
                weak.read_with(cx, |view, cx| view.has_open_overlay(cx))
                    .unwrap_or(true)
            },
            |window| window.start_window_move(),
        )
    }

    pub(crate) fn thread_ready(&self) -> bool {
        self.app_shown
            && matches!(
                self.view.result(),
                RouteResult::Ready(RouteContent::Thread { .. })
            )
    }

    fn thread_frame_flush(&self) -> bool {
        self.app_shown
            && matches!(
                self.view.result(),
                RouteResult::Loading
                    | RouteResult::Failed(_)
                    | RouteResult::Ready(RouteContent::Thread { .. })
            )
    }
}

fn new_composer_host(
    cx: &mut Context<MainWindow>,
    open_parts: &Entity<OpenPartsState>,
) -> crate::composer_host::ComposerHost {
    let popup = cx.new(|cx| crate::chooser_view::ChooserPopupView::new(cx, open_parts.clone()));
    let mut composer = crate::composer_host::ComposerHost::new(cx);
    composer.popup = Some(popup);
    composer
}

fn shell_poll_task(cx: &mut Context<MainWindow>) -> Task<()> {
    if !has_shell(cx) {
        return Task::ready(());
    }
    cx.spawn(async move |this, cx| {
        loop {
            cx.background_executor().timer(SHELL_POLL_INTERVAL).await;
            let alive = this
                .update(&mut *cx, |view, cx| {
                    let now = runtime_now(&*cx);
                    view.poll_at(now, cx);
                })
                .is_ok();
            if !alive {
                break;
            }
        }
    })
}

pub use crate::error_window::open_error_window;

pub(crate) fn current_theme(cx: &App) -> Theme {
    cx.try_global::<Theme>()
        .copied()
        .unwrap_or_else(Theme::light)
}

fn viewport_width(window: &Window) -> i32 {
    window.viewport_size().width.as_f32().round() as i32
}

#[cfg(test)]
mod tests {
    use gpui::Bounds;

    use super::*;
    use crate::window_frame::free_area_rect_from_bounds;

    #[test]
    fn b6_a3_free_area_rounding_never_grows_the_window_past_the_display() {
        let bounds = Bounds::new(point(px(0.0), px(0.0)), size(px(1092.8), px(693.3333)));
        let rect = free_area_rect_from_bounds(bounds).expect("valid free area");
        assert_eq!((rect.x, rect.y, rect.width, rect.height), (0, 0, 1092, 693));
        assert!(rect.right() as f32 <= 1092.8);
        assert!(rect.bottom() as f32 <= 693.3333);
    }
}
