mod support;

use std::fs;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use gpui::{AnyWindowHandle, TestAppContext, VisualTestContext};
use raktar_app::launcher::{LauncherConfig, LocalServerLauncher};
use raktar_app::local_state::ThreadTextKey;
use raktar_app::main_window::{AppRuntime, open_main_window};
use raktar_app::route_view::Route;
use raktar_app::server_binary::find_server_binary;
use raktar_app::shell_connection::LocalConnectionShell;
use raktar_app::shell_runner::{ShellEvent, ShellHandle};
use raktar_app::startup_secret::{StartupSecret, current_window_number};
use raktar_app::storage::{FileStateStore, LocalStateStore};
use raktar_app::thread_delete_host::DeleteThreadCall;
use raktar_app::thread_rename_host::RenameThreadCall;
use raktar_app::thread_rename_model::RenameTarget;
use raktar_app::window_placement::{PlacementTracker, initial_placement};
use raktar_client::{
    CatalogPhase, ClientError, ConnectionClient, ConnectionConfig, ConnectionState,
    CreateProjectInput, CreateThreadInput, DeleteThreadInput, KeepAliveTiming, PermissionMode,
    RenameThreadInput, StartupTokenSource, ThreadPhase, WorkStyle,
};
use raktar_wire::StartupToken;
use support::composer;

const WAIT_LIMIT: Duration = Duration::from_secs(60);
const POLL_STEP: Duration = Duration::from_millis(25);
const STATE_WRITE_TIMEOUT: Duration = Duration::from_secs(5);
const STATE_WRITE_STEP: Duration = Duration::from_millis(5);
const CREATION_ORDER_GAP: Duration = Duration::from_millis(50);
const PROVIDER_ID: &str = "local-acp";
const DEFAULT_MODEL: &str = "default";
const PROJECT_ID: &str = "project-actions-real";
const PROJECT_TITLE: &str = "Actions project";
const THREAD_THIRD: &str = "thread-0";
const THREAD_OPEN: &str = "thread-a";
const THREAD_NEXT: &str = "thread-b";
const THIRD_INITIAL_TITLE: &str = "Older title";
const OPEN_INITIAL_TITLE: &str = "First title";
const NEXT_INITIAL_TITLE: &str = "Second title";
const RENAMED_TITLE: &str = "Renamed title";
const UNSENT_OPEN_TEXT: &str = "Draft kept in open thread";
const UNSENT_NEXT_TEXT: &str = "Draft kept in next thread";
const CMD_PROJECT: &str = "cmd-actions-project";
const CMD_THREAD_THIRD: &str = "cmd-actions-thread-third";
const CMD_THREAD_OPEN: &str = "cmd-actions-thread-open";
const CMD_THREAD_NEXT: &str = "cmd-actions-thread-next";
const CMD_SECOND_DELETE: &str = "cmd-second-client-delete";
const CLOCK_ERROR_MESSAGE: &str = "the startup token clock is not valid";
const TOKEN_ERROR_MESSAGE: &str = "the startup token could not be derived";

static NEXT_HOME_ID: AtomicU64 = AtomicU64::new(0);

struct TempHome {
    path: PathBuf,
}

impl TempHome {
    fn new(name: &str) -> Self {
        let id = NEXT_HOME_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-app-thread-actions-{name}-{}-{id}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create temp home");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempHome {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[derive(Clone)]
struct SharedShell {
    inner: Arc<Mutex<Option<ShellHandle>>>,
}

impl SharedShell {
    fn new(handle: ShellHandle) -> Self {
        Self {
            inner: Arc::new(Mutex::new(Some(handle))),
        }
    }

    fn with<R>(&self, action: impl FnOnce(&ShellHandle) -> R) -> R {
        let guard = self.inner.lock().expect("shell lock");
        let handle = guard.as_ref().expect("shell running");
        action(handle)
    }

    fn shutdown(&self) {
        let handle = self.inner.lock().expect("shell lock").take();
        if let Some(handle) = handle {
            handle.shutdown().expect("shutdown shell");
        }
    }
}

impl RenameThreadCall for SharedShell {
    fn start_rename_thread(&self, command_id: String, input: RenameThreadInput) {
        self.with(|handle| {
            handle
                .for_identity(handle.live_connection().1)
                .start_rename_thread(command_id, input)
                .expect("start rename thread");
        });
    }
}

impl DeleteThreadCall for SharedShell {
    fn start_delete_thread(&self, command_id: String, input: DeleteThreadInput) {
        self.with(|handle| {
            handle
                .for_identity(handle.live_connection().1)
                .start_delete_thread(command_id, input)
                .expect("start delete thread");
        });
    }
}

struct ShellGuard {
    shell: SharedShell,
}

impl Drop for ShellGuard {
    fn drop(&mut self) {
        self.shell.shutdown();
    }
}

struct SecondClient {
    client: Option<ConnectionClient>,
}

impl SecondClient {
    fn connect(base_url: &str, secret: StartupSecret) -> Self {
        let config = ConnectionConfig {
            base_url: base_url.to_string(),
            startup_token_source: token_source(secret),
            keep_alive: KeepAliveTiming::default(),
            expected_environment_identity: None,
        };
        let (client, updates) = ConnectionClient::start(config).expect("start second client");
        client
            .set_server_ready_at(base_url)
            .expect("mark server ready for second client");
        wait_second_connected(&updates);
        Self {
            client: Some(client),
        }
    }

    fn delete_thread(&self, command_id: &str, thread_id: &str) -> i64 {
        let client = self.client.as_ref().expect("second client running");
        let input = DeleteThreadInput {
            thread_id: thread_id.to_string(),
        };
        let reply = run_future(
            client.delete_thread(command_id, input),
            "second client delete thread",
        )
        .expect("second client delete reply");
        reply.cursor
    }

    fn shutdown(mut self) {
        if let Some(client) = self.client.take() {
            client.shutdown().expect("shutdown second client");
        }
    }
}

impl Drop for SecondClient {
    fn drop(&mut self) {
        if let Some(client) = self.client.take() {
            let _ = client.shutdown();
        }
    }
}

#[derive(Default)]
struct ObservedEvents {
    connection_state: Option<ConnectionState>,
    rename_cursor: Option<i64>,
    delete_cursor: Option<i64>,
    saw_next_catalog_removal: bool,
    saw_next_thread_gone: bool,
}

impl ObservedEvents {
    fn record(&mut self, event: &ShellEvent) {
        match event {
            ShellEvent::Snapshot(snapshot) => {
                self.connection_state = Some(snapshot.view.state);
            }
            ShellEvent::RenameThread {
                result: Ok(reply), ..
            } => {
                self.rename_cursor = Some(reply.cursor);
            }
            ShellEvent::RenameThread {
                result: Err(err), ..
            } => {
                panic!("rename thread failed: {}", err.message());
            }
            ShellEvent::DeleteThread {
                result: Ok(reply), ..
            } => {
                self.delete_cursor = Some(reply.cursor);
            }
            ShellEvent::DeleteThread {
                result: Err(err), ..
            } => {
                panic!("delete thread failed: {}", err.message());
            }
            ShellEvent::Catalog { data, .. }
                if data.phase == CatalogPhase::Live && data.thread(THREAD_NEXT).is_none() =>
            {
                self.saw_next_catalog_removal = true;
            }
            ShellEvent::Thread(Some(data))
                if data.thread_id == THREAD_NEXT
                    && (data.phase == ThreadPhase::Deleted || data.absent) =>
            {
                self.saw_next_thread_gone = true;
            }
            _ => {}
        }
    }
}

struct Harness {
    home: TempHome,
    _guard: ShellGuard,
    shell: SharedShell,
    base_url: String,
    secret: StartupSecret,
    window: AnyWindowHandle,
    visual: VisualTestContext,
    started: Instant,
    environment_id: String,
    observed: ObservedEvents,
}

impl Harness {
    fn saved_unsent(&self, key: &ThreadTextKey) -> Option<String> {
        FileStateStore::new(self.home.path())
            .load_state()
            .thread_texts
            .unsent_text(key)
            .map(str::to_string)
    }

    fn pump_once(&mut self) {
        let events = self.shell.with(ShellHandle::drain_events);
        for event in &events {
            self.observed.record(event);
        }
        let now = self.started.elapsed();
        composer::with_main_view(&mut self.visual, self.window, |view, _window, cx| {
            for event in events {
                view.apply_shell_event(event, now, cx);
            }
            view.poll_at(now, cx);
        });
        support::draw(&mut self.visual);
    }

    fn diagnostic_state(&mut self) -> String {
        let (catalog_phase, next_in_catalog, third_in_catalog, thread_phase, thread_absent, route) =
            composer::with_main_view(&mut self.visual, self.window, |view, _window, _cx| {
                let catalog = view.route_view().catalog();
                let thread = view.route_view().thread();
                (
                    catalog.phase,
                    catalog.thread(THREAD_NEXT).is_some(),
                    catalog.thread(THREAD_THIRD).is_some(),
                    thread.map(|data| data.phase),
                    thread.map(|data| data.absent),
                    view.route().thread_id().map(str::to_string),
                )
            });
        format!(
            "conn={:?} catalog={:?} next_in_catalog={} third_in_catalog={} thread_phase={:?} thread_absent={:?} route_thread={:?} saw_catalog_removal={} saw_thread_gone={}",
            self.observed.connection_state,
            catalog_phase,
            next_in_catalog,
            third_in_catalog,
            thread_phase,
            thread_absent,
            route,
            self.observed.saw_next_catalog_removal,
            self.observed.saw_next_thread_gone,
        )
    }

    fn wait_pumped(&mut self, label: &str, mut done: impl FnMut(&mut Self) -> bool) {
        let deadline = Instant::now() + WAIT_LIMIT;
        loop {
            self.pump_once();
            if done(self) {
                return;
            }
            if Instant::now() >= deadline {
                let state = self.diagnostic_state();
                panic!("timed out waiting for {label}: {state}");
            }
            thread::sleep(POLL_STEP);
        }
    }

    fn install_and_open(&mut self, initial_events: Vec<ShellEvent>) {
        let rename_call = Arc::new(self.shell.clone());
        let delete_call = Arc::new(self.shell.clone());
        let route = thread_route(&self.environment_id, THREAD_OPEN);
        let now = self.started.elapsed();
        composer::with_main_view(&mut self.visual, self.window, |view, window, cx| {
            view.set_rename_call(rename_call);
            view.set_delete_call(delete_call);
            for event in initial_events {
                view.apply_shell_event(event, now, cx);
            }
            view.open_route(route, window, cx);
            view.poll_at(now, cx);
        });
        support::draw(&mut self.visual);
        support::activate(&mut self.visual);
        support::draw(&mut self.visual);
    }

    fn wait_thread_live(&mut self, thread_id: &str) {
        self.shell.with(|handle| {
            handle
                .for_identity(handle.live_connection().1)
                .set_thread(Some(thread_id.to_string()))
                .expect("subscribe thread");
        });
        self.wait_pumped("live thread snapshot", |harness| {
            composer::with_main_view(&mut harness.visual, harness.window, |view, _window, _cx| {
                view.route_view().catalog().phase == CatalogPhase::Live
                    && view.route_view().catalog().thread(thread_id).is_some()
                    && view.route_view().thread().is_some_and(|data| {
                        data.thread_id == thread_id && data.phase == ThreadPhase::Live
                    })
            })
        });
    }

    fn save_unsent_text(&mut self, key: &ThreadTextKey, text: &str) {
        composer::set_composer_text(&mut self.visual, self.window, text);
        wait_state_writes_settled(&mut self.visual, self.window);
        assert_eq!(self.saved_unsent(key).as_deref(), Some(text));
    }

    fn shutdown(self) {
        self.shell.shutdown();
    }
}

fn wait_state_writes_settled(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    let deadline = Instant::now() + STATE_WRITE_TIMEOUT;
    loop {
        let pending = composer::with_main_view(visual, window, |view, _window, cx| {
            view.poll_state_writes_due(cx);
            view.state_writes_pending(cx)
        });
        visual.run_until_parked();
        if !pending {
            support::draw(visual);
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for state writes to settle"
        );
        thread::sleep(STATE_WRITE_STEP);
    }
}

fn token_source(secret: StartupSecret) -> StartupTokenSource {
    Box::new(move || {
        let window = current_window_number(SystemTime::now())
            .map_err(|_| ClientError::input(CLOCK_ERROR_MESSAGE))?;
        let token = secret
            .startup_token(window)
            .map_err(|_| ClientError::input(TOKEN_ERROR_MESSAGE))?;
        Ok(StartupToken::new(token))
    })
}

fn wait_second_connected(updates: &std::sync::mpsc::Receiver<raktar_client::ConnectionUpdate>) {
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        if let Ok(update) = updates.recv_timeout(POLL_STEP)
            && update.state == ConnectionState::Connected
        {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "second client did not connect to the real server"
        );
    }
}

fn run_future<T>(future: impl Future<Output = T>, label: &str) -> T {
    let mut future = pin!(future);
    let mut context = Context::from_waker(Waker::noop());
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        match future.as_mut().poll(&mut context) {
            Poll::Ready(value) => return value,
            Poll::Pending => {
                assert!(Instant::now() < deadline, "timed out waiting for {label}");
                thread::sleep(POLL_STEP);
            }
        }
    }
}

fn thread_route(environment_id: &str, thread_id: &str) -> Route {
    Route::Thread {
        environment_id: environment_id.to_string(),
        thread_id: thread_id.to_string(),
    }
}

fn wait_event(
    shell: &SharedShell,
    buffer: &mut Vec<ShellEvent>,
    mut done: impl FnMut(&ShellEvent) -> bool,
) -> ShellEvent {
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        shell.with(|handle| buffer.extend(handle.drain_events()));
        if let Some(event) = buffer.iter().find(|event| done(event)) {
            return event.clone();
        }
        assert!(
            Instant::now() < deadline,
            "the real server event did not arrive"
        );
        thread::sleep(POLL_STEP);
    }
}

fn create_project_and_threads(shell: &SharedShell, events: &mut Vec<ShellEvent>, workspace: &Path) {
    shell.with(|handle| {
        handle
            .for_identity(handle.live_connection().1)
            .start_project_create(
                CMD_PROJECT.to_string(),
                CreateProjectInput {
                    project_id: PROJECT_ID.to_string(),
                    title: PROJECT_TITLE.to_string(),
                    workspace_root: workspace.to_string_lossy().into_owned(),
                    create_folder: true,
                },
            )
            .expect("start project create");
    });
    wait_event(shell, events, |event| {
        matches!(
            event,
            ShellEvent::ProjectCreate { command_id, result }
                if command_id == CMD_PROJECT && result.is_ok()
        )
    });
    create_one_thread(
        shell,
        events,
        CMD_THREAD_THIRD,
        THREAD_THIRD,
        THIRD_INITIAL_TITLE,
    );
    thread::sleep(CREATION_ORDER_GAP);
    create_one_thread(
        shell,
        events,
        CMD_THREAD_OPEN,
        THREAD_OPEN,
        OPEN_INITIAL_TITLE,
    );
    // Keep creation timestamps ordered so the remaining thread wins B27 selection.
    thread::sleep(CREATION_ORDER_GAP);
    create_one_thread(
        shell,
        events,
        CMD_THREAD_NEXT,
        THREAD_NEXT,
        NEXT_INITIAL_TITLE,
    );
}

fn create_one_thread(
    shell: &SharedShell,
    events: &mut Vec<ShellEvent>,
    cmd_id: &str,
    thread_id: &str,
    title: &str,
) {
    shell.with(|handle| {
        handle
            .for_identity(handle.live_connection().1)
            .start_create_thread(
                cmd_id.to_string(),
                CreateThreadInput {
                    thread_id: Some(thread_id.to_string()),
                    project_id: PROJECT_ID.to_string(),
                    title: title.to_string(),
                    provider_id: PROVIDER_ID.to_string(),
                    model: DEFAULT_MODEL.to_string(),
                    permission_mode: PermissionMode::Unrestricted,
                    work_style: WorkStyle::NormalWork,
                    first_message: None,
                },
            )
            .expect("start create thread");
    });
    wait_event(shell, events, |event| {
        matches!(
            event,
            ShellEvent::CreateThread { command_id, result }
                if command_id == cmd_id && result.is_ok()
        )
    });
}

fn open_test_window(
    cx: &mut TestAppContext,
    state_home: &Path,
) -> (AnyWindowHandle, VisualTestContext) {
    let store = FileStateStore::new(state_home);
    let placement = initial_placement(None, None, None, &[]);
    cx.update(|app| {
        app.set_global(AppRuntime::new(
            None::<ShellHandle>,
            PlacementTracker::new(placement),
            Some(store),
            Instant::now(),
        ));
        open_main_window(app);
    });
    cx.run_until_parked();
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    composer::with_main_view(&mut visual, window, |view, _window, cx| {
        view.welcome_start_without_agent(cx);
        view.poll_at(Duration::ZERO, cx);
    });
    support::draw(&mut visual);
    (window, visual)
}

fn start_server_shell(home_path: &Path) -> (SharedShell, ShellGuard, String, StartupSecret) {
    let binary = find_server_binary().expect("find server binary");
    let launcher =
        LocalServerLauncher::with_binary(LauncherConfig::new(home_path.to_path_buf()), binary)
            .expect("create launcher");
    let mut local_shell = LocalConnectionShell::new(launcher);
    local_shell.start(Duration::ZERO).expect("start shell");
    let base_url = local_shell
        .launcher()
        .local_address()
        .expect("server address")
        .to_string();
    let secret = local_shell.launcher().startup_secret();
    let handle = ShellHandle::spawn(local_shell, Instant::now()).expect("spawn shell worker");
    let shell = SharedShell::new(handle);
    let guard = ShellGuard {
        shell: shell.clone(),
    };
    (shell, guard, base_url, secret)
}

fn start_harness(cx: &mut TestAppContext, name: &str) -> Harness {
    let home = TempHome::new(name);
    let (shell, guard, base_url, secret) = start_server_shell(home.path());
    let mut events = Vec::new();
    let connected = wait_event(&shell, &mut events, |event| {
        matches!(
            event,
            ShellEvent::Snapshot(snapshot) if snapshot.view.state == ConnectionState::Connected
        )
    });
    let ShellEvent::Snapshot(snapshot) = connected else {
        unreachable!("connected snapshot");
    };
    let environment_id = snapshot
        .view
        .identity
        .clone()
        .expect("environment identity");
    create_project_and_threads(&shell, &mut events, &home.path().join("workspace"));
    let (window, visual) = open_test_window(cx, home.path());
    let mut harness = Harness {
        home,
        _guard: guard,
        shell,
        base_url,
        secret,
        window,
        visual,
        started: Instant::now(),
        environment_id,
        observed: ObservedEvents::default(),
    };
    harness.install_and_open(events);
    harness.wait_thread_live(THREAD_OPEN);
    harness
}

fn verify_rename_flow(harness: &mut Harness) {
    composer::with_main_view(&mut harness.visual, harness.window, |view, window, cx| {
        view.start_thread_rename(THREAD_OPEN, RenameTarget::TopBar, window, cx);
    });
    support::draw(&mut harness.visual);
    let rename_open =
        composer::with_main_view(&mut harness.visual, harness.window, |view, _window, _cx| {
            view.is_thread_rename_open()
        });
    assert!(rename_open, "top bar rename field should open");
    harness.visual.simulate_input(RENAMED_TITLE);
    support::draw(&mut harness.visual);
    support::press(&mut harness.visual, "enter");
    support::draw(&mut harness.visual);
    harness.wait_pumped("rename reply and live titles", |harness| {
        if harness.observed.rename_cursor.is_none() {
            return false;
        }
        composer::with_main_view(&mut harness.visual, harness.window, |view, _window, _cx| {
            let row_matches = view
                .route_view()
                .catalog()
                .thread(THREAD_OPEN)
                .is_some_and(|row| row.title == RENAMED_TITLE);
            let bar_matches =
                view.route_view().top_bar().thread_title.as_deref() == Some(RENAMED_TITLE);
            row_matches && bar_matches
        })
    });
    assert!(harness.observed.rename_cursor.unwrap_or(0) > 0);
}

fn verify_own_delete_flow(harness: &mut Harness) {
    let open_key = ThreadTextKey::new(&harness.environment_id, THREAD_OPEN);
    harness.save_unsent_text(&open_key, UNSENT_OPEN_TEXT);
    let history_len =
        composer::with_main_view(&mut harness.visual, harness.window, |view, _window, _cx| {
            view.route_history().entries().len()
        });
    composer::with_main_view(&mut harness.visual, harness.window, |view, window, cx| {
        view.set_confirm_before_delete(false);
        view.request_thread_delete(THREAD_OPEN, window, cx);
    });
    let expected_route = thread_route(&harness.environment_id, THREAD_NEXT);
    harness.wait_pumped("own delete switches to next thread", |harness| {
        if harness.observed.delete_cursor.is_none() {
            return false;
        }
        composer::with_main_view(&mut harness.visual, harness.window, |view, _window, _cx| {
            let history = view.route_history().entries();
            view.route() == &expected_route
                && history.len() == history_len
                && !history
                    .iter()
                    .any(|entry| entry.thread_id() == Some(THREAD_OPEN))
        })
    });
    assert!(harness.observed.delete_cursor.unwrap_or(0) > 0);
    wait_state_writes_settled(&mut harness.visual, harness.window);
    assert_eq!(harness.saved_unsent(&open_key), None);
}

fn verify_second_client_delete_flow(harness: &mut Harness) {
    harness.wait_thread_live(THREAD_NEXT);
    harness.observed.saw_next_catalog_removal = false;
    harness.observed.saw_next_thread_gone = false;
    let next_key = ThreadTextKey::new(&harness.environment_id, THREAD_NEXT);
    harness.save_unsent_text(&next_key, UNSENT_NEXT_TEXT);
    let second = SecondClient::connect(&harness.base_url, harness.secret.clone());
    let cursor = second.delete_thread(CMD_SECOND_DELETE, THREAD_NEXT);
    assert!(cursor > 0);
    second.shutdown();
    let mut retried_after_failed = false;
    harness.wait_pumped("second client delete returns home", |harness| {
        if harness.observed.connection_state == Some(ConnectionState::Failed)
            && !retried_after_failed
        {
            harness
                .shell
                .with(|handle| handle.request_retry().expect("retry shell"));
            retried_after_failed = true;
        }
        if !harness.observed.saw_next_catalog_removal || !harness.observed.saw_next_thread_gone {
            return false;
        }
        composer::with_main_view(&mut harness.visual, harness.window, |view, _window, _cx| {
            view.route_view().catalog().thread(THREAD_THIRD).is_some()
                && matches!(view.route(), Route::Home | Route::Draft { .. })
                && view.route().thread_id().is_none()
        })
    });
    wait_state_writes_settled(&mut harness.visual, harness.window);
    assert_eq!(harness.saved_unsent(&next_key), None);
}

#[gpui::test]
fn thread_actions_real_server_rename_own_delete_and_other_client_delete(cx: &mut TestAppContext) {
    let mut harness = start_harness(cx, "flows");
    verify_rename_flow(&mut harness);
    verify_own_delete_flow(&mut harness);
    verify_second_client_delete_flow(&mut harness);
    harness.shutdown();
}
