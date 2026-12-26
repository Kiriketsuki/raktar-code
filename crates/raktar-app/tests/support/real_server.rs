#![allow(dead_code)]

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use gpui::{AnyWindowHandle, TestAppContext, VisualTestContext};
use raktar_app::approval_card::{ApprovalAnswerCall, ApprovalAnswerPort};
use raktar_app::composer_host::SendMessageCall;
use raktar_app::launcher::{LauncherConfig, LocalServerLauncher};
use raktar_app::main_window::{AppRuntime, open_main_window};
use raktar_app::server_binary::find_server_binary;
use raktar_app::shell_connection::LocalConnectionShell;
use raktar_app::shell_runner::{ShellEvent, ShellHandle};
use raktar_app::storage::FileStateStore;
use raktar_app::window_placement::{PlacementTracker, initial_placement};
use raktar_client::{
    CheckRequestInput, ConnectionState, CreateProjectInput, CreateThreadInput,
    LocalAgentSettingsUpdate, PermissionMode, SendMessageInput, WorkStyle,
};
use serde_json::Value;

use crate::support::{self, composer};

pub const WAIT_LIMIT: Duration = Duration::from_secs(60);
pub const POLL_STEP: Duration = Duration::from_millis(25);
pub const PROVIDER_ID: &str = "local-acp";
const CMD_SETTINGS: &str = "cmd-settings";
const CMD_CHECK: &str = "cmd-check";
const CMD_PROJECT: &str = "cmd-project";
const CMD_THREAD: &str = "cmd-thread";
const DEFAULT_MODEL: &str = "default";

static NEXT_HOME_ID: AtomicU64 = AtomicU64::new(0);

pub struct TempHome {
    path: PathBuf,
}

impl TempHome {
    pub fn new(name: &str) -> Self {
        let id = NEXT_HOME_ID.fetch_add(1, Ordering::Relaxed);
        let dir = format!("raktar-app-proof-{name}-{}-{id}", std::process::id());
        let path = std::env::temp_dir().join(dir);
        fs::create_dir_all(&path).expect("create temp home");
        Self { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempHome {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.path)
            && error.kind() != ErrorKind::NotFound
        {
            eprintln!("could not remove temp home: {error}");
        }
    }
}

#[derive(Clone)]
pub struct SharedShell {
    inner: Arc<Mutex<Option<ShellHandle>>>,
}

impl SharedShell {
    pub fn new(handle: ShellHandle) -> Self {
        Self {
            inner: Arc::new(Mutex::new(Some(handle))),
        }
    }

    pub fn with<R>(&self, action: impl FnOnce(&ShellHandle) -> R) -> R {
        let guard = self.inner.lock().expect("shell lock");
        action(guard.as_ref().expect("shell still running"))
    }

    pub fn shutdown(&self) {
        if let Some(handle) = self.inner.lock().expect("shell lock").take() {
            handle.shutdown().expect("shutdown shell");
        }
    }
}

impl ApprovalAnswerPort for SharedShell {
    fn start_answer(&mut self, call: ApprovalAnswerCall) -> Result<(), String> {
        self.with(|handle| {
            handle
                .for_identity(handle.live_connection().1)
                .start_approval_answer(call.command_id, call.input)
                .map_err(|error| error.message().to_string())
        })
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

pub struct ShellGuard(pub SharedShell);

impl Drop for ShellGuard {
    fn drop(&mut self) {
        self.0.shutdown();
    }
}

pub struct ThreadSpec<'a> {
    pub project_id: &'a str,
    pub thread_id: &'a str,
    pub title: &'a str,
    pub permission_mode: PermissionMode,
}

pub fn wait_event(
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
        assert!(Instant::now() < deadline, "real server event timed out");
        thread::sleep(POLL_STEP);
    }
}

pub fn spawn_connected_shell(
    state_home: &Path,
) -> (SharedShell, ShellGuard, Vec<ShellEvent>, String) {
    let binary = find_server_binary().expect("find server binary");
    let config = LauncherConfig::new(state_home.to_path_buf());
    let launcher = LocalServerLauncher::with_binary(config, binary).expect("create launcher");
    let mut local_shell = LocalConnectionShell::new(launcher);
    local_shell.start(Duration::ZERO).expect("start shell");
    let handle = ShellHandle::spawn(local_shell, Instant::now()).expect("spawn shell worker");
    let shell = SharedShell::new(handle);
    let guard = ShellGuard(shell.clone());
    let mut events = Vec::new();
    let ShellEvent::Snapshot(snapshot) = wait_event(
        &shell,
        &mut events,
        |event| matches!(event, ShellEvent::Snapshot(s) if s.view.state == ConnectionState::Connected),
    ) else {
        unreachable!("connected snapshot");
    };
    let environment_id = snapshot
        .view
        .identity
        .clone()
        .expect("environment identity");
    (shell, guard, events, environment_id)
}

pub fn configure_fake_agent(
    shell: &SharedShell,
    events: &mut Vec<ShellEvent>,
    display_name: &str,
    arguments: Vec<String>,
) -> String {
    let executable = support::find_fake_agent_binary()
        .to_string_lossy()
        .into_owned();
    let update = LocalAgentSettingsUpdate {
        enabled: true,
        display_name: Some(display_name.to_string()),
        executable,
        arguments,
        environment_variables: Vec::new(),
    };
    shell.with(|handle| {
        handle
            .for_identity(handle.live_connection().1)
            .start_local_agent_settings_update(CMD_SETTINGS.to_string(), update)
            .expect("start settings update");
    });
    wait_event(shell, events, |event| {
        matches!(event, ShellEvent::LocalAgentSettingsUpdate { command_id, result }
            if command_id == CMD_SETTINGS && result.is_ok())
    });
    request_first_model(shell, events)
}

fn request_first_model(shell: &SharedShell, events: &mut Vec<ShellEvent>) -> String {
    let check = CheckRequestInput {
        provider_id: Some(PROVIDER_ID.to_string()),
    };
    shell.with(|handle| {
        handle
            .for_identity(handle.live_connection().1)
            .request_check(CMD_CHECK.to_string(), check)
            .expect("request check");
    });
    let ShellEvent::CheckRequest {
        result: Ok(reply), ..
    } = wait_event(shell, events, |event| {
        matches!(event, ShellEvent::CheckRequest { command_id, result }
            if command_id == CMD_CHECK && result.is_ok())
    })
    else {
        unreachable!("check reply");
    };
    reply
        .provider_records
        .iter()
        .find(|record| record.provider_id == PROVIDER_ID)
        .and_then(|record| record.models.first())
        .map(|model| model.id.clone())
        .unwrap_or_else(|| DEFAULT_MODEL.to_string())
}

pub fn create_project_and_thread(
    shell: &SharedShell,
    events: &mut Vec<ShellEvent>,
    workspace: &Path,
    model: String,
    spec: &ThreadSpec<'_>,
) {
    let project = CreateProjectInput {
        project_id: spec.project_id.to_string(),
        title: "Project".to_string(),
        workspace_root: workspace.to_string_lossy().into_owned(),
        create_folder: true,
    };
    shell.with(|handle| {
        handle
            .for_identity(handle.live_connection().1)
            .start_project_create(CMD_PROJECT.to_string(), project)
            .expect("create project");
    });
    wait_event(shell, events, |event| {
        matches!(event, ShellEvent::ProjectCreate { command_id, result }
            if command_id == CMD_PROJECT && result.is_ok())
    });
    let thread = CreateThreadInput {
        thread_id: Some(spec.thread_id.to_string()),
        project_id: spec.project_id.to_string(),
        title: spec.title.to_string(),
        provider_id: PROVIDER_ID.to_string(),
        model,
        permission_mode: spec.permission_mode,
        work_style: WorkStyle::NormalWork,
        first_message: None,
    };
    shell.with(|handle| {
        handle
            .for_identity(handle.live_connection().1)
            .start_create_thread(CMD_THREAD.to_string(), thread)
            .expect("create thread");
    });
    wait_event(shell, events, |event| {
        matches!(event, ShellEvent::CreateThread { command_id, result }
            if command_id == CMD_THREAD && result.is_ok())
    });
    shell.with(|handle| {
        handle
            .for_identity(handle.live_connection().1)
            .set_thread(Some(spec.thread_id.to_string()))
            .expect("subscribe thread");
    });
}

pub fn open_fresh_window(
    cx: &mut TestAppContext,
    state_home: &Path,
) -> (AnyWindowHandle, VisualTestContext) {
    let store = FileStateStore::new(state_home);
    let placement = initial_placement(None, None, None, &[]);
    let before = cx.windows().len();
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
    let window = cx.windows()[before];
    let mut visual = VisualTestContext::from_window(window, cx);
    composer::with_main_view(&mut visual, window, |view, _window, cx| {
        view.welcome_start_without_agent(cx);
        view.poll_at(Duration::ZERO, cx);
    });
    support::draw(&mut visual);
    (window, visual)
}

pub fn record_thread_projection(target: &mut Option<Value>, thread_id: &str, event: &ShellEvent) {
    if let ShellEvent::Thread(Some(data)) = event
        && data.thread_id == thread_id
        && let Some(content) = data.content()
    {
        *target = Some(content.clone());
    }
}

pub fn pending_count(projection: &Value) -> usize {
    projection
        .get("pending_requests")
        .and_then(Value::as_array)
        .map_or(0, Vec::len)
}

pub fn has_pending_request(projection: &Value, request_id: &str) -> bool {
    projection
        .get("pending_requests")
        .and_then(Value::as_array)
        .is_some_and(|pending| {
            pending
                .iter()
                .any(|entry| entry.get("request_id").and_then(Value::as_str) == Some(request_id))
        })
}

pub fn first_pending_request_id(projection: &Value) -> Option<String> {
    projection
        .get("pending_requests")?
        .as_array()?
        .first()?
        .get("request_id")
        .and_then(Value::as_str)
        .map(str::to_string)
}

pub fn first_run_status(projection: &Value) -> Option<&str> {
    projection
        .get("runs")?
        .as_array()?
        .first()?
        .get("status")
        .and_then(Value::as_str)
}

pub fn approval_item_status(projection: &Value, request_id: &str) -> Option<String> {
    projection
        .get("items")
        .and_then(Value::as_array)?
        .iter()
        .find(|item| {
            item.get("type").and_then(Value::as_str) == Some("approval_request")
                && item
                    .get("body")
                    .and_then(|body| body.get("request_id"))
                    .and_then(Value::as_str)
                    == Some(request_id)
        })
        .and_then(|item| item.get("status").and_then(Value::as_str))
        .map(str::to_string)
}

pub fn request_id_for_detail(projection: &Value, expected_detail: &str) -> Option<String> {
    projection
        .get("items")?
        .as_array()?
        .iter()
        .find(|item| {
            item.get("type").and_then(Value::as_str) == Some("approval_request")
                && item
                    .get("body")
                    .and_then(|body| body.get("detail"))
                    .and_then(Value::as_str)
                    == Some(expected_detail)
        })
        .and_then(|item| {
            item.get("body")
                .and_then(|body| body.get("request_id"))
                .and_then(Value::as_str)
        })
        .map(str::to_string)
}

pub fn projection_has_user_text(projection: &Value, text: &str) -> bool {
    projection
        .get("items")
        .and_then(Value::as_array)
        .is_some_and(|items| {
            items.iter().any(|item| {
                item.get("type").and_then(Value::as_str) == Some("message")
                    && item
                        .get("body")
                        .and_then(|body| body.get("role"))
                        .and_then(Value::as_str)
                        == Some("user")
                    && item
                        .get("body")
                        .and_then(|body| body.get("text"))
                        .and_then(Value::as_str)
                        == Some(text)
            })
        })
}

pub fn element_aria_label(tree: &str, element_id: &str) -> Option<String> {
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
        .and_then(|node| node.get("aria"))
        .and_then(|aria| aria.get("label"))
        .and_then(Value::as_str)
        .map(str::to_string)
}
