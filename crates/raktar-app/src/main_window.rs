//! GPUI views and app wiring for the main window of spec 08.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use gpui::{
    App, AppContext, Bounds, ClickEvent, Context, Div, Entity, FocusHandle, Global,
    InteractiveElement, IntoElement, MouseButton, MouseDownEvent, ParentElement, Pixels,
    PlatformDisplay, Render, Role, SharedString, StatefulInteractiveElement, Styled, Subscription,
    Task, TitlebarOptions, Window, WindowBounds, WindowDecorations, WindowHandle, WindowOptions,
    div, point, px, rgb, size,
};

use crate::add_step_view::AddStepView;
use crate::appearance::{apply_theme, install_appearance_observer};
use crate::boot_view::{
    BootContent, ConnectionContent, MainContent, MainViewState, fatal_effect_message,
};
use crate::connection_notice::{ConnectionNotice, ConnectionNoticeModel};
use crate::environment_data::EnvironmentViewData;
use crate::environment_view::{default_sidebar_shortcut_text, initial_sidebar_shortcuts};
use crate::error_notice::ErrorOrigin;
use crate::focus_return::FocusReturn;
use crate::launcher::{LauncherConfig, LocalServerLauncher};
use crate::local_state::LocalState;
use crate::notice_layer::NoticeLayer;
use crate::notice_view::StandingNoticeView;
use crate::open_parts_state::OpenPartsState;
use crate::preferences::DevicePreferences;
use crate::route_view::RouteView;
use crate::shell_connection::LocalConnectionShell;
use crate::shell_runner::{SHELL_POLL_INTERVAL, ShellEvent, ShellHandle};
use crate::sidebar_controller::{bind_sidebar_shortcut, saved_sidebar_open};
use crate::sidebar_frame::SidebarFrame;
use crate::state_writer::StateWriteRunner;
use crate::storage::{FileStateStore, LocalStateStore, app_data_dir};
use crate::texts;
use crate::theme::{
    APP_ICON_FONT_SIZE, APP_ICON_SIZE, CONTENT_GAP, CONTROL_PADDING_X, CONTROL_PADDING_Y,
    MAIN_CONTENT_PADDING, TEXT_SIZE_BODY, TEXT_SIZE_HEADING, TRAFFIC_LIGHT_INSET_X,
    TRAFFIC_LIGHT_INSET_Y, Theme, WINDOW_DEFAULT_WIDTH, WINDOW_MIN_HEIGHT, WINDOW_MIN_WIDTH,
};
use crate::window_placement::{
    Placement, PlacementTracker, Rect, default_placement, restore_placement,
};
use crate::window_title::window_title;

/// App state that outlives the main window. The runtime stops the server on quit.
pub struct AppRuntime {
    pub(crate) shell: Option<ShellHandle>,
    placement: PlacementTracker,
    store: Option<FileStateStore>,
    started: Instant,
    pub(crate) fatal_shown: bool,
    pub(crate) state_writer: StateWriteRunner,
    pub(crate) sidebar_shortcuts: Vec<String>,
}

impl Global for AppRuntime {}

impl AppRuntime {
    pub fn new(
        shell: Option<ShellHandle>,
        placement: PlacementTracker,
        store: Option<FileStateStore>,
        started: Instant,
    ) -> Self {
        let state_writer = match store.as_ref() {
            Some(store) => StateWriteRunner::new(store.load_state(), store.clone()),
            None => StateWriteRunner::memory_only(LocalState::default()),
        };
        Self {
            shell,
            placement,
            store,
            started,
            fatal_shown: false,
            state_writer,
            sidebar_shortcuts: vec![default_sidebar_shortcut_text()],
        }
    }
}

/// Start the local server, then create the hidden main window. Spec 08 B1 to B5.
pub fn start_app(cx: &mut App) {
    let Some((state_home, store, placement)) = prepare_state(cx) else {
        return;
    };
    let Some((handle, origin)) = start_local_shell(cx, state_home) else {
        return;
    };
    cx.set_global(AppRuntime::new(
        Some(handle),
        PlacementTracker::new(placement),
        Some(store),
        origin,
    ));
    install_quit_observer(cx);
    open_main_window(cx);
}

/// Reopen the main window on app activation when no window is open. Spec 08 B12 and E2.
pub fn reopen_main_window(cx: &mut App) {
    let fatal = cx
        .try_global::<AppRuntime>()
        .is_some_and(|runtime| runtime.fatal_shown);
    if !fatal && cx.windows().is_empty() {
        open_main_window(cx);
    }
}

fn prepare_state(cx: &mut App) -> Option<(PathBuf, FileStateStore, Placement)> {
    let state_home = app_data_dir();
    let preferences = match state_home.as_ref() {
        Ok(folder) => FileStateStore::new(folder.clone()).load_preferences(),
        Err(_) => DevicePreferences::default(),
    };
    cx.set_global(preferences);
    apply_theme(cx, &preferences);
    let state_home = match state_home {
        Ok(folder) => folder,
        Err(error) => {
            open_error_window(cx, ErrorOrigin::Startup, error.message().to_string());
            return None;
        }
    };
    let store = FileStateStore::new(state_home.clone());
    let displays = current_displays(cx);
    let placement = restore_placement(
        store.load_window_placement(),
        &displays,
        primary_display(cx),
    );
    Some((state_home, store, placement))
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

/// Register the quit flush and server stop at the synchronous part of App::on_app_quit.
pub fn install_quit_observer(cx: &mut App) {
    cx.on_app_quit(|cx| {
        shutdown_app(cx);
        async {}
    })
    .detach();
}

fn shutdown_app(cx: &mut App) {
    if !cx.has_global::<AppRuntime>() {
        return;
    }
    let runtime = cx.global_mut::<AppRuntime>();
    if let Some(shell) = runtime.shell.take()
        && shell.shutdown().is_err()
    {
        // Quit cannot report a failed worker join to the person.
    }
    if let Some(record) = runtime.placement.flush_on_quit() {
        let saved = match runtime.store.as_ref() {
            Some(store) => store.save_window_placement(&record),
            None => Ok(()),
        };
        if let Err(_error) = saved {
            // No window remains to report a failed placement write during quit.
        } else {
            runtime.placement.mark_saved();
        }
    }
    let now_ms = duration_ms(runtime.started.elapsed());
    runtime.state_writer.shutdown(now_ms);
}

/// Open the main window hidden. It shows after the first draw is ready. Spec 08 B2.
pub fn open_main_window(cx: &mut App) {
    if let Err(message) = bind_sidebar_shortcut(cx) {
        open_error_window(cx, ErrorOrigin::Startup, message);
        return;
    }
    let placement = match cx.try_global::<AppRuntime>() {
        Some(runtime) => runtime.placement.placement(),
        None => default_placement(primary_display(cx)),
    };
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
        window_decorations: Some(WindowDecorations::Client),
        ..Default::default()
    }
}

fn reveal_main_window(cx: &mut App, opened: Task<gpui::Result<WindowHandle<MainWindow>>>) {
    cx.spawn(async move |cx| match opened.await {
        Ok(handle) => {
            let fatal = cx.update(|cx| {
                cx.try_global::<AppRuntime>()
                    .is_some_and(|runtime| runtime.fatal_shown)
            });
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

/// Main window view. Its content is a pure view model plus the top bar strip.
pub struct MainWindow {
    pub(crate) state: MainViewState,
    pub(crate) view: RouteView,
    pub(crate) app_shown: bool,
    pub(crate) home_note: Option<&'static str>,
    pub(crate) frame: SidebarFrame,
    pub(crate) open_parts: Entity<OpenPartsState>,
    pub(crate) add_step: Entity<AddStepView>,
    pub(crate) notice_layer: NoticeLayer,
    pub(crate) sidebar_toggle_focus: FocusHandle,
    pub(crate) sidebar_overlay_focus: FocusHandle,
    pub(crate) overlay_focus_return: FocusReturn,
    pub(crate) notice_model: ConnectionNoticeModel,
    pub(crate) current_notice: Option<ConnectionNotice>,
    pub(crate) notice_view: Option<Entity<StandingNoticeView>>,
    pub(crate) environment: EnvironmentViewData,
    pub(crate) applied_sidebar_shortcuts: Vec<String>,
    applied_title: Option<String>,
    pub(crate) minimize_focus: FocusHandle,
    pub(crate) maximize_focus: FocusHandle,
    pub(crate) close_focus: FocusHandle,
    retry_focus: FocusHandle,
    pub(crate) home_focus: FocusHandle,
    pub(crate) notice_focus: FocusHandle,
    pub(crate) root_focus: FocusHandle,
    _poll_task: Task<()>,
    pub(crate) _subscriptions: Vec<Subscription>,
}

impl MainWindow {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let should_poll = cx
            .try_global::<AppRuntime>()
            .is_some_and(|runtime| runtime.shell.is_some());
        let poll_task = if should_poll {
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
        } else {
            Task::ready(())
        };
        let open_parts = cx.new(|_| OpenPartsState::new());
        let add_step = cx.new(|cx| AddStepView::new(cx, open_parts.clone()));
        Self {
            state: MainViewState::new(),
            view: RouteView::new(),
            app_shown: false,
            home_note: None,
            frame: SidebarFrame::new(WINDOW_DEFAULT_WIDTH, saved_sidebar_open(cx), false),
            open_parts,
            add_step,
            notice_layer: NoticeLayer::new(),
            sidebar_toggle_focus: cx.focus_handle(),
            sidebar_overlay_focus: cx.focus_handle(),
            overlay_focus_return: FocusReturn::new(),
            notice_model: ConnectionNoticeModel::new(),
            current_notice: None,
            notice_view: None,
            environment: EnvironmentViewData::NotReadYet,
            applied_sidebar_shortcuts: initial_sidebar_shortcuts(cx),
            applied_title: None,
            minimize_focus: cx.focus_handle(),
            maximize_focus: cx.focus_handle(),
            close_focus: cx.focus_handle(),
            retry_focus: cx.focus_handle(),
            home_focus: cx.focus_handle(),
            notice_focus: cx.focus_handle(),
            root_focus: cx.focus_handle(),
            _poll_task: poll_task,
            _subscriptions: Vec::new(),
        }
    }

    pub fn install_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.frame = self.frame.clone().resized(viewport_width(window));
        self.notice_layer.install(window, cx);
        let subscription = cx.observe_window_bounds(window, |view, window, cx| {
            view.on_bounds_changed(window, cx);
        });
        self._subscriptions.push(subscription);
        let focus_lost = cx.on_focus_lost(window, |view, window, cx| {
            view.restore_focus_after_loss(window, cx);
        });
        self._subscriptions.push(focus_lost);
        self.install_add_step_events(window, cx);
        window.on_window_should_close(cx, |window, cx| {
            save_placement_on_close(window, cx);
            flush_state_on_close(cx);
            true
        });
        let snapshot_error = match cx.try_global::<AppRuntime>() {
            Some(runtime) => match runtime.shell.as_ref() {
                Some(shell) => shell
                    .request_snapshot()
                    .err()
                    .map(|error| error.message().to_string()),
                None => None,
            },
            None => None,
        };
        if let Some(message) = snapshot_error {
            open_error_window(cx, ErrorOrigin::Running, message);
        }
        self.applied_title = None;
        self.apply_window_title(window);
        // Window shortcuts dispatch from the focused node, so start at the root.
        window.focus(&self.root_focus, cx);
    }

    fn restore_focus_after_loss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.root_focus.is_rendered(window) {
            window.focus(&self.root_focus, cx);
        }
    }

    pub fn poll_at(&mut self, now: Duration, cx: &mut Context<Self>) {
        self.sync_add_step_environment(cx);
        self.poll_add_step(cx);
        let events = match cx.try_global::<AppRuntime>() {
            Some(runtime) => runtime
                .shell
                .as_ref()
                .map_or_else(Vec::new, ShellHandle::drain_events),
            None => Vec::new(),
        };
        let mut changed = false;
        for event in events {
            changed |= self.apply_shell_event(event, now, cx);
        }
        if self.state.app_ready() && !self.app_shown {
            self.set_app_shown();
            changed = true;
        }
        self.refresh_connection_notice(now, cx);
        poll_state_writer(now, cx);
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
                true
            }
            ShellEvent::Effects(effects) => {
                self.state.apply_effects(&effects);
                if let Some(message) = fatal_effect_message(&effects) {
                    open_error_window(cx, ErrorOrigin::Startup, message.to_string());
                }
                true
            }
            ShellEvent::Snapshot(snapshot) => {
                self.state.apply_snapshot(snapshot);
                true
            }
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
            ShellEvent::ProjectCreate { command_id, result } => {
                self.add_step.update(cx, |step, cx| {
                    step.apply_project_result(&command_id, result, cx);
                });
                true
            }
            ShellEvent::Error(error) => {
                open_error_window(cx, ErrorOrigin::Running, error.message().to_string());
                false
            }
        }
    }

    fn on_bounds_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.resize_sidebar_frame(viewport_width(window), window, cx);
        if !cx.has_global::<AppRuntime>() {
            return;
        }
        let (bounds, maximized) = window_bounds_of(window);
        let now = runtime_now(&*cx);
        cx.global_mut::<AppRuntime>()
            .placement
            .bounds_changed(bounds, maximized, now);
    }

    fn retry(&mut self, cx: &mut Context<Self>) {
        let result = match cx.try_global::<AppRuntime>().and_then(|r| r.shell.as_ref()) {
            Some(shell) => shell.request_retry(),
            None => return,
        };
        if let Err(error) = result {
            open_error_window(cx, ErrorOrigin::Running, error.message().to_string());
        }
    }

    fn apply_window_title(&mut self, window: &mut Window) {
        let title = self.view.window_title();
        if self.applied_title.as_deref() != Some(title.as_str()) {
            window.set_window_title(&title);
            self.applied_title = Some(title);
        }
    }
}

impl Render for MainWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = current_theme(cx);
        self.apply_window_title(window);
        let now = runtime_now(&*cx);
        let content = self.state.content(now);
        let retry_click =
            cx.listener(|this: &mut MainWindow, _: &ClickEvent, _window, cx| this.retry(cx));
        let main_area = if self.app_shown {
            self.render_route_area(&theme, cx)
        } else {
            render_main_content(&theme, content, &self.retry_focus, retry_click)
        };
        let top_bar = self.render_top_bar_with_control(&theme, cx);
        let mut root = div()
            .id("main-window-root")
            .flex()
            .flex_col()
            .relative()
            .size_full()
            .track_focus(&self.root_focus)
            .bg(rgb(theme.palette.background))
            .on_action(cx.listener(MainWindow::on_toggle_sidebar_action))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this: &mut MainWindow, _: &MouseDownEvent, window, cx| {
                    this.on_overlay_outside_press(window, cx)
                }),
            )
            .on_key_down(cx.listener(MainWindow::on_root_key_down))
            .child(top_bar);
        if self.app_shown
            && let Some(notice) = self.notice_view.clone()
        {
            root = root.child(notice);
        }
        let content_row = self.render_frame_content(&theme, main_area, cx);
        let root = root.child(content_row).child(self.add_step.clone());
        self.notice_layer.with_layer(root, window, cx)
    }
}

pub(crate) fn main_content_area(child: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .w_full()
        .h_full()
        .min_w(px(0.0))
        .items_center()
        .justify_center()
        .p(px(MAIN_CONTENT_PADDING))
        .child(child)
}

fn render_main_content(
    theme: &Theme,
    content: MainContent,
    retry_focus: &FocusHandle,
    retry_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Div {
    match content {
        MainContent::Boot(content) => render_boot(theme, content),
        MainContent::Connection(content) => {
            render_connection(theme, content, retry_focus, retry_click)
        }
    }
}

fn render_boot(theme: &Theme, content: BootContent) -> Div {
    if !content.show_starting {
        let message = content.startup_notice.map_or("", |notice| notice.message());
        return div()
            .flex()
            .flex_col()
            .items_center()
            .child(body_text(theme, message));
    }
    let mut boot = div()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(CONTENT_GAP))
        .child(app_icon(theme))
        .child(body_text(theme, texts::BOOT_STARTING_TEXT));
    if let Some(migration) = content.migration {
        let line = match migration.step {
            Some(step) => texts::migration_step_text(step.step_number, step.step_count),
            None => texts::MIGRATION_STARTED_TEXT.to_string(),
        };
        boot = boot.child(body_text(theme, line)).child(body_text(
            theme,
            texts::migration_elapsed_text(migration.elapsed),
        ));
    }
    if let Some(notice) = content.startup_notice {
        boot = boot.child(body_text(theme, notice.message()));
    }
    boot
}

fn render_connection(
    theme: &Theme,
    content: ConnectionContent,
    retry_focus: &FocusHandle,
    retry_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Div {
    let mut panel = div()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(CONTENT_GAP))
        .child(heading_text(theme, texts::CONNECTION_HEADING))
        .child(body_text(
            theme,
            texts::connection_state_text(content.state),
        ));
    if let Some(reason) = content.reason {
        panel = panel.child(body_text(theme, texts::failure_reason_text(reason)));
    }
    if let Some(note) = content.note {
        panel = panel.child(body_text(theme, note));
    }
    if let Some(notice) = content.startup_notice {
        panel = panel.child(body_text(theme, notice.message()));
    }
    if content.retry_visible {
        panel = panel.child(retry_button(theme, retry_focus, retry_click));
    }
    panel
}

fn retry_button(
    theme: &Theme,
    focus: &FocusHandle,
    retry_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id("retry-local-connection")
        .track_focus(focus)
        .tab_stop(true)
        .role(Role::Button)
        .aria_label(texts::RETRY_ARIA_LABEL)
        .flex()
        .items_center()
        .justify_center()
        .px(px(CONTROL_PADDING_X))
        .py(px(CONTROL_PADDING_Y))
        .border_1()
        .border_color(rgb(theme.palette.border))
        .rounded_sm()
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(theme.palette.foreground))
        .on_click(retry_click)
        .child(texts::RETRY_LABEL)
}

fn app_icon(theme: &Theme) -> impl IntoElement {
    div()
        .id("app-icon")
        .role(Role::Image)
        .aria_label(texts::APP_ICON_LABEL)
        .flex()
        .items_center()
        .justify_center()
        .size(px(APP_ICON_SIZE))
        .rounded_lg()
        .bg(rgb(theme.palette.accent))
        .child(
            div()
                .text_size(px(APP_ICON_FONT_SIZE))
                .text_color(rgb(theme.palette.panel))
                .child(texts::APP_ICON_MARK),
        )
}

pub(crate) fn body_text(theme: &Theme, text: impl Into<SharedString>) -> Div {
    let text: SharedString = text.into();
    div()
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(theme.palette.foreground))
        .child(text)
}

pub(crate) fn heading_text(theme: &Theme, text: impl Into<SharedString>) -> Div {
    let text: SharedString = text.into();
    div()
        .text_size(px(TEXT_SIZE_HEADING))
        .text_color(rgb(theme.palette.foreground))
        .child(text)
}

pub use crate::error_window::open_error_window;

fn poll_placement(now: Duration, cx: &mut App) {
    if !cx.has_global::<AppRuntime>() {
        return;
    }
    let runtime = cx.global_mut::<AppRuntime>();
    let Some(record) = runtime.placement.take_due_record(now) else {
        return;
    };
    match runtime.store.as_ref() {
        Some(store) => match store.save_window_placement(&record) {
            Ok(()) => runtime.placement.mark_saved(),
            Err(_error) => runtime.placement.retry_after_failure(now),
        },
        None => runtime.placement.mark_saved(),
    }
}

fn poll_state_writer(now: Duration, cx: &mut App) {
    if !cx.has_global::<AppRuntime>() {
        return;
    }
    let now_ms = duration_ms(now);
    cx.global_mut::<AppRuntime>().state_writer.poll(now_ms);
}

fn save_placement_on_close(window: &mut Window, cx: &mut App) {
    if !cx.has_global::<AppRuntime>() {
        return;
    }
    let (bounds, maximized) = window_bounds_of(window);
    let runtime = cx.global_mut::<AppRuntime>();
    let record = runtime.placement.close_record(bounds, maximized);
    if let Some(store) = runtime.store.as_ref() {
        match store.save_window_placement(&record) {
            Ok(()) => runtime.placement.mark_saved(),
            Err(_error) => runtime
                .placement
                .retry_after_failure(runtime.started.elapsed()),
        }
    }
}

fn flush_state_on_close(cx: &mut App) {
    if !cx.has_global::<AppRuntime>() {
        return;
    }
    let runtime = cx.global_mut::<AppRuntime>();
    let now_ms = duration_ms(runtime.started.elapsed());
    runtime.state_writer.flush_now(now_ms);
}

pub(crate) fn duration_ms(now: Duration) -> i64 {
    i64::try_from(now.as_millis()).unwrap_or(i64::MAX)
}

pub(crate) fn runtime_now(cx: &impl gpui::AppContext) -> Duration {
    cx.read_global(|runtime: &AppRuntime, _| runtime.started.elapsed())
}

pub(crate) fn current_theme(cx: &App) -> Theme {
    cx.try_global::<Theme>()
        .copied()
        .unwrap_or_else(Theme::light)
}

fn current_displays(cx: &App) -> Vec<Rect> {
    cx.displays()
        .iter()
        .map(|display| display_rect(display.as_ref()))
        .collect()
}

fn primary_display(cx: &App) -> Option<Rect> {
    cx.primary_display()
        .map(|display| display_rect(display.as_ref()))
}

fn display_rect(display: &dyn PlatformDisplay) -> Rect {
    let bounds = display.bounds();
    Rect {
        x: bounds.origin.x.as_f32().round() as i32,
        y: bounds.origin.y.as_f32().round() as i32,
        width: bounds.size.width.as_f32().round() as i32,
        height: bounds.size.height.as_f32().round() as i32,
    }
}

fn window_rect(bounds: Bounds<Pixels>) -> Rect {
    Rect {
        x: bounds.origin.x.as_f32().round() as i32,
        y: bounds.origin.y.as_f32().round() as i32,
        width: bounds.size.width.as_f32().round() as i32,
        height: bounds.size.height.as_f32().round() as i32,
    }
}

fn window_bounds_of(window: &Window) -> (Rect, bool) {
    match window.window_bounds() {
        WindowBounds::Windowed(bounds) => (window_rect(bounds), false),
        WindowBounds::Maximized(bounds) => (window_rect(bounds), true),
        // Fullscreen waits for a later part of spec 08. Its restore bounds save as normal bounds.
        WindowBounds::Fullscreen(bounds) => (window_rect(bounds), false),
    }
}

fn viewport_width(window: &Window) -> i32 {
    window.viewport_size().width.as_f32().round() as i32
}

fn bounds_from_placement(placement: Placement) -> Bounds<Pixels> {
    Bounds::new(
        point(px(placement.x as f32), px(placement.y as f32)),
        size(px(placement.width as f32), px(placement.height as f32)),
    )
}
