//! Proof test for approval card rendering when a sibling diff lacks a path.

mod support;

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use gpui::{AnyWindowHandle, TestAppContext, VisualTestContext};
use raktar_app::approval_texts::{APPROVAL_PATHS_UNKNOWN_NOTE, card_label};
use raktar_app::launcher::{LauncherConfig, LocalServerLauncher};
use raktar_app::main_window::{AppRuntime, open_main_window};
use raktar_app::route_view::Route;
use raktar_app::server_binary::find_server_binary;
use raktar_app::shell_connection::LocalConnectionShell;
use raktar_app::shell_runner::{ShellEvent, ShellHandle};
use raktar_app::storage::FileStateStore;
use raktar_app::window_placement::{PlacementTracker, initial_placement};
use raktar_client::{
    AnswerApprovalRequestInput, ApprovalDecision, CheckRequestInput, ConnectionState,
    CreateProjectInput, CreateThreadInput, LocalAgentSettingsUpdate, MessageDelivery,
    PermissionMode, SendMessageInput, WorkStyle,
};
use serde_json::{Value, json};
use support::composer;

const WAIT_LIMIT: Duration = Duration::from_secs(60);
const POLL_STEP: Duration = Duration::from_millis(25);
const PROVIDER_ID: &str = "local-acp";
const PROJECT_ID: &str = "project-proof-a1-13";
const THREAD_ID: &str = "thread-proof-a1-13";
const WORKSPACE_DIR: &str = "workspace";
const INSIDE_FILE: &str = "inside.txt";
const SAMPLE_TEXT: &str = "text";
const SCRIPTED_TOOL: &str = "scripted-tool";
const EDIT_TITLE: &str = "Edit";
const KIND_EDIT: &str = "edit";
const STATUS_PENDING: &str = "pending";
const GOOD_DIFF_TEXT: &str = "good";
const MISSING_PATH_TEXT: &str = "missing path";
const START_MESSAGE_ID: &str = "message-start";
const START_MESSAGE_TEXT: &str = "Start edit turn";
const CMD_SETTINGS: &str = "cmd-settings";
const CMD_CHECK: &str = "cmd-check";
const CMD_PROJECT: &str = "cmd-project";
const CMD_THREAD: &str = "cmd-thread";
const CMD_SEND: &str = "cmd-send";
const CMD_DECLINE: &str = "cmd-decline";
const STATUS_COMPLETED: &str = "completed";
const FILE_CHANGE_WORD: &str = "File change";
const CARD_ID_PREFIX: &str = "timeline-approval-card-";
const TEXT_ID_PREFIX: &str = "timeline-approval-text-";
const PATHS_NOTE_ID_PREFIX: &str = "timeline-approval-paths-note-";

static NEXT_HOME_ID: AtomicU64 = AtomicU64::new(0);

struct TempHome {
    path: PathBuf,
}

impl TempHome {
    fn new(name: &str) -> Self {
        let id = NEXT_HOME_ID.fetch_add(1, Ordering::Relaxed);
        let dir = format!("raktar-app-proof-{name}-{}-{id}", std::process::id());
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
        if let Err(error) = fs::remove_dir_all(&self.path)
            && error.kind() != ErrorKind::NotFound
        {
            eprintln!("could not remove temp home: {error}");
        }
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
        action(guard.as_ref().expect("shell still running"))
    }

    fn shutdown(&self) {
        if let Some(handle) = self.inner.lock().expect("shell lock").take() {
            handle.shutdown().expect("shutdown shell");
        }
    }
}

struct ShellGuard(SharedShell);

impl Drop for ShellGuard {
    fn drop(&mut self) {
        self.0.shutdown();
    }
}

struct Session {
    _guard: ShellGuard,
    shell: SharedShell,
    window: AnyWindowHandle,
    visual: VisualTestContext,
    started: Instant,
    environment_id: String,
    latest_projection: Option<Value>,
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
        assert!(Instant::now() < deadline, "real server event timed out");
        thread::sleep(POLL_STEP);
    }
}

fn spawn_connected_shell(state_home: &Path) -> (SharedShell, ShellGuard, Vec<ShellEvent>, String) {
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

fn configure_fake_agent(
    shell: &SharedShell,
    events: &mut Vec<ShellEvent>,
    arguments: Vec<String>,
) -> String {
    let executable = support::find_fake_agent_binary()
        .to_string_lossy()
        .into_owned();
    let update = LocalAgentSettingsUpdate {
        enabled: true,
        display_name: Some("Proof test agent".to_string()),
        executable,
        arguments,
        environment_variables: Vec::new(),
    };
    shell.with(|h| {
        h.start_local_agent_settings_update(CMD_SETTINGS.to_string(), update)
            .expect("start settings update");
    });
    wait_event(shell, events, |event| {
        matches!(event, ShellEvent::LocalAgentSettingsUpdate { command_id, result }
            if command_id == CMD_SETTINGS && result.is_ok())
    });
    let check = CheckRequestInput {
        provider_id: Some(PROVIDER_ID.to_string()),
    };
    shell.with(|h| {
        h.request_check(CMD_CHECK.to_string(), check)
            .expect("request check");
    });
    let ShellEvent::CheckRequest {
        result: Ok(reply), ..
    } = wait_event(shell, events, |e| {
        matches!(e, ShellEvent::CheckRequest { command_id, result }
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
        .unwrap_or_else(|| "default".to_string())
}

fn create_project_and_thread(
    shell: &SharedShell,
    events: &mut Vec<ShellEvent>,
    workspace: &Path,
    model: String,
) {
    let project = CreateProjectInput {
        project_id: PROJECT_ID.to_string(),
        title: "Project".to_string(),
        workspace_root: workspace.to_string_lossy().into_owned(),
        create_folder: true,
    };
    shell.with(|h| {
        h.start_project_create(CMD_PROJECT.to_string(), project)
            .expect("create project");
    });
    wait_event(shell, events, |event| {
        matches!(event, ShellEvent::ProjectCreate { command_id, result }
            if command_id == CMD_PROJECT && result.is_ok())
    });
    let thread = CreateThreadInput {
        thread_id: Some(THREAD_ID.to_string()),
        project_id: PROJECT_ID.to_string(),
        title: "Approval card proof".to_string(),
        provider_id: PROVIDER_ID.to_string(),
        model,
        permission_mode: PermissionMode::AcceptEdits,
        work_style: WorkStyle::NormalWork,
        first_message: None,
    };
    shell.with(|h| {
        h.start_create_thread(CMD_THREAD.to_string(), thread)
            .expect("create thread");
    });
    wait_event(shell, events, |event| {
        matches!(event, ShellEvent::CreateThread { command_id, result }
            if command_id == CMD_THREAD && result.is_ok())
    });
    shell.with(|h| {
        h.set_thread(Some(THREAD_ID.to_string()))
            .expect("subscribe thread");
    });
}

fn open_fresh_window(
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

impl Session {
    fn record_thread_event(&mut self, event: &ShellEvent) {
        if let ShellEvent::Thread(Some(data)) = event
            && data.thread_id == THREAD_ID
            && let Some(content) = data.content()
        {
            self.latest_projection = Some(content.clone());
        }
    }

    fn open_thread_with_events(&mut self, initial_events: Vec<ShellEvent>) {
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

    fn wait_pumped(&mut self, label: &str, mut done: impl FnMut(&mut Self) -> bool) {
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

    fn send_start_message(&self) {
        let input = SendMessageInput {
            thread_id: THREAD_ID.to_string(),
            message_id: START_MESSAGE_ID.to_string(),
            text: START_MESSAGE_TEXT.to_string(),
            delivery: MessageDelivery::Automatic,
        };
        self.shell.with(|h| {
            h.start_send_message(CMD_SEND.to_string(), input)
                .expect("send start message");
        });
    }

    fn decline_request(&self, request_id: String) {
        let input = AnswerApprovalRequestInput {
            thread_id: THREAD_ID.to_string(),
            request_id,
            decision: ApprovalDecision::Decline,
        };
        self.shell.with(|h| {
            h.start_approval_answer(CMD_DECLINE.to_string(), input)
                .expect("decline request");
        });
    }

    fn wait_pending_card(&mut self) -> (String, String) {
        let mut found = None;
        self.wait_pumped("pending file change approval card", |session| {
            let Some(projection) = session.latest_projection.as_ref() else {
                return false;
            };
            let Some(request_id) = first_pending_request_id(projection) else {
                return false;
            };
            let tree = support::a11y_tree(&mut session.visual);
            if element_aria_label(&tree, &format!("{CARD_ID_PREFIX}{request_id}")).is_none() {
                return false;
            }
            found = Some((request_id, tree));
            true
        });
        found.expect("pending approval card")
    }

    fn wait_run_status(&mut self, expected: &str) {
        self.wait_pumped(&format!("run status {expected}"), |session| {
            session
                .latest_projection
                .as_ref()
                .and_then(first_run_status)
                == Some(expected)
        });
    }

    fn shutdown(self) {
        self.shell.shutdown();
    }
}

fn first_pending_request_id(projection: &Value) -> Option<String> {
    projection
        .get("pending_requests")?
        .as_array()?
        .first()?
        .get("request_id")
        .and_then(Value::as_str)
        .map(str::to_string)
}

fn request_paths_unknown(projection: &Value, request_id: &str) -> Option<bool> {
    projection
        .get("items")?
        .as_array()?
        .iter()
        .find(|item| {
            item.get("type").and_then(Value::as_str) == Some("approval_request")
                && item
                    .get("body")
                    .and_then(|body| body.get("request_id"))
                    .and_then(Value::as_str)
                    == Some(request_id)
        })
        .and_then(|item| item.get("body"))
        .and_then(|body| body.get("paths_unknown"))
        .and_then(Value::as_bool)
}

fn first_run_status(projection: &Value) -> Option<&str> {
    projection
        .get("runs")?
        .as_array()?
        .first()?
        .get("status")
        .and_then(Value::as_str)
}

fn element_aria_label(tree: &str, element_id: &str) -> Option<String> {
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

fn sibling_diff_agent_args(inside: &str) -> Vec<String> {
    let tool_call = json!({
        "toolCallId": SCRIPTED_TOOL,
        "title": EDIT_TITLE,
        "kind": KIND_EDIT,
        "status": STATUS_PENDING,
        "content": [
            {"type": "diff", "path": inside, "newText": GOOD_DIFF_TEXT},
            {"type": "diff", "newText": MISSING_PATH_TEXT},
        ],
    });
    vec![
        "--turn-script".to_string(),
        "full".to_string(),
        "--raw-permission-tool-call".to_string(),
        tool_call.to_string(),
    ]
}

#[gpui::test]
// Spec 12 A1 and B3. Show the good path and warning note on the card.
fn spec12_a1_13_card_shows_good_path_and_paths_unknown_note(cx: &mut TestAppContext) {
    let home = TempHome::new("a1-13");
    let workspace = home.path().join(WORKSPACE_DIR);
    let inside = workspace.join(INSIDE_FILE).to_string_lossy().into_owned();
    let (shell, guard, mut events, environment_id) = spawn_connected_shell(home.path());
    let model = configure_fake_agent(&shell, &mut events, sibling_diff_agent_args(&inside));
    create_project_and_thread(&shell, &mut events, &workspace, model);
    fs::write(workspace.join(INSIDE_FILE), SAMPLE_TEXT).expect("write inside file");
    let (window, visual) = open_fresh_window(cx, home.path());
    let mut session = Session {
        _guard: guard,
        shell,
        window,
        visual,
        started: Instant::now(),
        environment_id,
        latest_projection: None,
    };
    session.open_thread_with_events(events);
    session.send_start_message();
    let (request_id, tree) = session.wait_pending_card();
    let projection = session.latest_projection.as_ref().expect("projection");
    assert_eq!(request_paths_unknown(projection, &request_id), Some(true));
    assert_eq!(
        element_aria_label(&tree, &format!("{CARD_ID_PREFIX}{request_id}")).as_deref(),
        Some(card_label(FILE_CHANGE_WORD).as_str())
    );
    let detail = element_aria_label(&tree, &format!("{TEXT_ID_PREFIX}{request_id}"))
        .expect("approval detail box label");
    assert!(
        detail.contains(&inside),
        "expected good path {inside:?} in detail {detail:?}"
    );
    assert_eq!(
        element_aria_label(&tree, &format!("{PATHS_NOTE_ID_PREFIX}{request_id}")).as_deref(),
        Some(APPROVAL_PATHS_UNKNOWN_NOTE)
    );
    session.decline_request(request_id);
    session.wait_run_status(STATUS_COMPLETED);
    session.shutdown();
}
