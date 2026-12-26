//! Real-server harness for cut-work and split fold integration tests.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use gpui::{AnyWindowHandle, Modifiers, TestAppContext, VisualTestContext};
use raktar_app::composer_host::SendMessageCall;
use raktar_app::launcher::{LauncherConfig, LocalServerLauncher};
use raktar_app::main_window::{AppRuntime, open_main_window};
use raktar_app::route_view::Route;
use raktar_app::server_binary::find_server_binary;
use raktar_app::shell_connection::LocalConnectionShell;
use raktar_app::shell_runner::{ShellEvent, ShellHandle};
use raktar_app::storage::FileStateStore;
use raktar_app::window_placement::{PlacementTracker, initial_placement};
use raktar_client::{
    CheckRequestInput, ConnectionState, CreateProjectInput, CreateThreadInput,
    LocalAgentSettingsUpdate, MessageDelivery, PermissionMode, SendMessageInput, WorkStyle,
};
use serde_json::Value;

use crate::support::{self, composer};

const WAIT_LIMIT: Duration = Duration::from_secs(60);
const POLL_STEP: Duration = Duration::from_millis(25);
const AGENT_EXE_STEM: &str = "steer_fold_agent";
const AGENT_LOG_FILE: &str = "agent.log";
const FINISH_FILE: &str = "finish.marker";
const PROVIDER_ID: &str = "local-acp";
const PROJECT_ID: &str = "project-steer-cut-real";
pub(crate) const THREAD_ID: &str = "thread-steer-cut-real";
pub(crate) const FIRST_MESSAGE_ID: &str = "message-start";
const FIRST_MESSAGE_TEXT: &str = "Start work";
const SEND_BUTTON_ID: &str = "composer-send";

static NEXT_HOME_ID: AtomicU64 = AtomicU64::new(0);

struct TempHome {
    path: PathBuf,
}

impl TempHome {
    fn new(name: &str) -> Self {
        let id = NEXT_HOME_ID.fetch_add(1, Ordering::Relaxed);
        let dir = format!(
            "raktar-app-cut-fold-real-{name}-{}-{id}",
            std::process::id()
        );
        let path = std::env::temp_dir().join(dir);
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
        let handle = guard.as_ref().expect("shell still running");
        action(handle)
    }

    fn shutdown(&self) {
        let handle = self.inner.lock().expect("shell lock").take();
        if let Some(handle) = handle {
            handle.shutdown().expect("shutdown shell");
        }
    }
}

impl SendMessageCall for SharedShell {
    fn start_send_message(&self, command_id: String, input: SendMessageInput) {
        self.with(|handle| {
            handle
                .for_identity(handle.live_connection().1)
                .start_send_message(command_id, input)
                .expect("start send message");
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

pub(crate) struct Harness {
    _home: TempHome,
    _guard: ShellGuard,
    shell: SharedShell,
    finish_path: PathBuf,
    window: AnyWindowHandle,
    pub(crate) visual: VisualTestContext,
    started: Instant,
    environment_id: String,
    pub(crate) latest_projection: Option<Value>,
}

fn agent_binary() -> PathBuf {
    let server = find_server_binary().expect("find real server binary");
    let profile = server.parent().expect("server profile folder");
    let helper = profile
        .join("examples")
        .join(format!("{AGENT_EXE_STEM}{}", std::env::consts::EXE_SUFFIX));
    assert!(
        helper.is_file(),
        "missing example binary at {}",
        helper.display()
    );
    helper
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

fn update_agent_settings(
    shell: &SharedShell,
    events: &mut Vec<ShellEvent>,
    log_path: &Path,
    finish_path: &Path,
) {
    let agent_path = agent_binary().to_string_lossy().into_owned();
    let log_text = log_path.to_string_lossy().into_owned();
    let finish_text = finish_path.to_string_lossy().into_owned();
    shell.with(|handle| {
        handle
            .for_identity(handle.live_connection().1)
            .start_local_agent_settings_update(
                "cmd-settings".to_string(),
                LocalAgentSettingsUpdate {
                    enabled: true,
                    display_name: Some("Steer fold agent".to_string()),
                    executable: agent_path,
                    arguments: vec![
                        "--log".to_string(),
                        log_text,
                        "--finish-file".to_string(),
                        finish_text,
                    ],
                    environment_variables: Vec::new(),
                },
            )
            .expect("start settings update");
    });
    wait_event(shell, events, |event| {
        matches!(
            event,
            ShellEvent::LocalAgentSettingsUpdate { command_id, result }
                if command_id == "cmd-settings" && result.is_ok()
        )
    });
}

fn configure_agent(
    shell: &SharedShell,
    events: &mut Vec<ShellEvent>,
    log_path: &Path,
    finish_path: &Path,
) -> String {
    update_agent_settings(shell, events, log_path, finish_path);
    shell.with(|handle| {
        handle
            .for_identity(handle.live_connection().1)
            .request_check(
                "cmd-check".to_string(),
                CheckRequestInput {
                    provider_id: Some(PROVIDER_ID.to_string()),
                },
            )
            .expect("request check");
    });
    let checked = wait_event(shell, events, |event| {
        matches!(
            event,
            ShellEvent::CheckRequest { command_id, result }
                if command_id == "cmd-check" && result.is_ok()
        )
    });
    let ShellEvent::CheckRequest {
        result: Ok(reply), ..
    } = checked
    else {
        unreachable!("check reply");
    };
    reply
        .provider_records
        .iter()
        .find(|record| record.provider_id == PROVIDER_ID)
        .and_then(|record| record.models.first())
        .map(|model| model.id.clone())
        .unwrap_or_else(|| "default".to_string())
}

fn create_project(shell: &SharedShell, events: &mut Vec<ShellEvent>, workspace: &Path) {
    shell.with(|handle| {
        handle
            .for_identity(handle.live_connection().1)
            .start_project_create(
                "cmd-project".to_string(),
                CreateProjectInput {
                    project_id: PROJECT_ID.to_string(),
                    title: "Project".to_string(),
                    workspace_root: workspace.to_string_lossy().into_owned(),
                    create_folder: true,
                },
            )
            .expect("start project");
    });
    wait_event(shell, events, |event| {
        matches!(
            event,
            ShellEvent::ProjectCreate { command_id, result }
                if command_id == "cmd-project" && result.is_ok()
        )
    });
}

fn create_project_and_thread(
    shell: &SharedShell,
    events: &mut Vec<ShellEvent>,
    workspace: &Path,
    model: String,
) {
    create_project(shell, events, workspace);
    shell.with(|handle| {
        handle
            .for_identity(handle.live_connection().1)
            .start_create_thread(
                "cmd-thread".to_string(),
                CreateThreadInput {
                    thread_id: Some(THREAD_ID.to_string()),
                    project_id: PROJECT_ID.to_string(),
                    title: "Steer cut thread".to_string(),
                    provider_id: PROVIDER_ID.to_string(),
                    model,
                    permission_mode: PermissionMode::Unrestricted,
                    work_style: WorkStyle::NormalWork,
                    first_message: None,
                },
            )
            .expect("start thread");
    });
    wait_event(shell, events, |event| {
        matches!(
            event,
            ShellEvent::CreateThread { command_id, result }
                if command_id == "cmd-thread" && result.is_ok()
        )
    });
    shell.with(|handle| {
        handle
            .for_identity(handle.live_connection().1)
            .set_thread(Some(THREAD_ID.to_string()))
            .expect("subscribe thread");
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

pub(crate) fn start_harness(cx: &mut TestAppContext) -> Harness {
    let home = TempHome::new("a26");
    let log_path = home.path().join(AGENT_LOG_FILE);
    let finish_path = home.path().join(FINISH_FILE);
    let binary = find_server_binary().expect("find server binary");
    let launcher =
        LocalServerLauncher::with_binary(LauncherConfig::new(home.path().to_path_buf()), binary)
            .expect("create launcher");
    let mut local_shell = LocalConnectionShell::new(launcher);
    local_shell.start(Duration::ZERO).expect("start shell");
    let handle = ShellHandle::spawn(local_shell, Instant::now()).expect("spawn shell worker");
    let shell = SharedShell::new(handle);
    let guard = ShellGuard {
        shell: shell.clone(),
    };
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
    let model = configure_agent(&shell, &mut events, &log_path, &finish_path);
    create_project_and_thread(&shell, &mut events, &home.path().join("workspace"), model);
    let (window, visual) = open_test_window(cx, home.path());
    let mut harness = Harness {
        _home: home,
        _guard: guard,
        shell,
        finish_path,
        window,
        visual,
        started: Instant::now(),
        environment_id,
        latest_projection: None,
    };
    harness.install_ports_and_open_thread(events);
    harness
}

fn find_element_node(tree: &str, element_id: &str) -> Option<Value> {
    let root: Value = serde_json::from_str(tree).ok()?;
    let nodes = root.get("nodes")?.as_object()?;
    nodes
        .values()
        .find(|node| {
            node.get("element_id")
                .and_then(Value::as_str)
                .map(support::normalize_element_id)
                == Some(element_id)
        })
        .cloned()
}

impl Harness {
    fn record_thread_event(&mut self, event: &ShellEvent) {
        if let ShellEvent::Thread(Some(data)) = event
            && data.thread_id == THREAD_ID
            && let Some(content) = data.content()
        {
            self.latest_projection = Some(content.clone());
        }
    }

    fn install_ports_and_open_thread(&mut self, initial_events: Vec<ShellEvent>) {
        let send_call = Arc::new(self.shell.clone());
        let route = Route::Thread {
            environment_id: self.environment_id.clone(),
            thread_id: THREAD_ID.to_string(),
        };
        let now = self.started.elapsed();
        let (thread_events, other_events): (Vec<_>, Vec<_>) = initial_events
            .into_iter()
            .partition(|event| matches!(event, ShellEvent::Thread(_)));
        for event in &thread_events {
            self.record_thread_event(event);
        }
        composer::with_main_view(&mut self.visual, self.window, |view, window, cx| {
            view.set_send_call(send_call);
            for event in other_events {
                view.apply_shell_event(event, now, cx);
            }
            view.open_route(route, window, cx);
            for event in thread_events {
                view.apply_shell_event(event, now, cx);
            }
            view.poll_at(now, cx);
        });
        support::draw(&mut self.visual);
        support::activate(&mut self.visual);
        support::draw(&mut self.visual);
    }

    fn pump_once(&mut self) {
        let events = self.shell.with(ShellHandle::drain_events);
        let now = self.started.elapsed();
        for event in &events {
            self.record_thread_event(event);
        }
        composer::with_main_view(&mut self.visual, self.window, |view, _window, cx| {
            for event in events {
                view.apply_shell_event(event, now, cx);
            }
            view.poll_at(now, cx);
        });
        support::draw(&mut self.visual);
    }

    pub(crate) fn wait_pumped(&mut self, label: &str, mut done: impl FnMut(&mut Self) -> bool) {
        let deadline = Instant::now() + WAIT_LIMIT;
        loop {
            self.pump_once();
            if done(self) {
                return;
            }
            assert!(Instant::now() < deadline, "timed out waiting for {label}");
            thread::sleep(POLL_STEP);
        }
    }

    pub(crate) fn send_start_message(&self) {
        self.shell.with(|handle| {
            handle
                .for_identity(handle.live_connection().1)
                .start_send_message(
                    "cmd-start".to_string(),
                    SendMessageInput {
                        thread_id: THREAD_ID.to_string(),
                        message_id: FIRST_MESSAGE_ID.to_string(),
                        text: FIRST_MESSAGE_TEXT.to_string(),
                        delivery: MessageDelivery::Automatic,
                    },
                )
                .expect("send start message");
        });
    }

    fn focus_composer(&mut self) {
        composer::with_main_view(&mut self.visual, self.window, |view, window, cx| {
            if let Some(composer_view) = view.composer_view() {
                let focus = composer_view.read_with(cx, |composer, cx| composer.focus_handle(cx));
                window.focus(&focus, cx);
            }
        });
        support::draw(&mut self.visual);
    }

    pub(crate) fn type_and_send(&mut self, text: &str) {
        self.focus_composer();
        self.visual.simulate_input(text);
        support::draw(&mut self.visual);
        self.wait_pumped("send enabled", |harness| harness.send_is_enabled());
        support::press(&mut self.visual, "enter");
        support::draw(&mut self.visual);
    }

    fn send_is_enabled(&mut self) -> bool {
        if !self.has_selector(SEND_BUTTON_ID) {
            return false;
        }
        let tree = support::a11y_tree(&mut self.visual);
        let Some(node) = find_element_node(&tree, SEND_BUTTON_ID) else {
            return false;
        };
        !node
            .get("aria")
            .and_then(|aria| aria.get("description"))
            .and_then(Value::as_str)
            .is_some_and(|desc| desc.to_ascii_lowercase().contains("disabled"))
    }

    pub(crate) fn click_selector(&mut self, selector: &str) {
        let bounds = support::bounds_of(&mut self.visual, selector)
            .unwrap_or_else(|| panic!("missing selector bounds for {selector}"));
        self.visual
            .simulate_click(bounds.center(), Modifiers::default());
        support::draw(&mut self.visual);
    }

    pub(crate) fn has_selector(&mut self, selector: &str) -> bool {
        support::bounds_of(&mut self.visual, selector).is_some()
    }

    pub(crate) fn create_finish_marker(&self) {
        fs::write(&self.finish_path, "finish").expect("write finish marker");
    }

    pub(crate) fn shutdown(self) {
        self.shell.shutdown();
    }
}
