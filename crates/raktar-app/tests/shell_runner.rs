use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use raktar_app::environment_data::EnvironmentViewData;
use raktar_app::launcher::{LauncherConfig, LocalServerLauncher};
use raktar_app::server_binary::find_server_binary;
use raktar_app::shell_connection::LocalConnectionShell;
use raktar_app::shell_runner::{ShellEvent, ShellHandle};
use raktar_client::{
    AnswerApprovalRequestInput, ApprovalDecision, CatalogPhase, ConnectionState,
    CreateProjectInput, CreateThreadInput, CreateThreadMessage, PermissionMode, WorkStyle,
};

const TEST_TIMEOUT: Duration = Duration::from_secs(20);
const POLL_INTERVAL: Duration = Duration::from_millis(20);
const OWNER_RECORD_FILE: &str = "owner-runtime.json";
const EXAMPLE_EXE_STEM: &str = "launcher_probe_server";
const EXIT_AFTER_READY_MARKER: &str = "probe-exit-after-ready";
static NEXT_ID: AtomicU64 = AtomicU64::new(0);

struct TempHome {
    path: PathBuf,
}

impl TempHome {
    fn new(name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-app-worker-{name}-{}-{id}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create temp home");
        Self { path }
    }
}

impl Drop for TempHome {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn helper_binary() -> PathBuf {
    let server = find_server_binary().expect("find real server binary");
    let profile = server.parent().expect("server profile folder");
    let helper = profile.join("examples").join(format!(
        "{EXAMPLE_EXE_STEM}{}",
        std::env::consts::EXE_SUFFIX
    ));
    assert!(
        helper.is_file(),
        "missing helper example binary at {}",
        helper.display()
    );
    helper
}

#[test]
fn a1_a48_shell_worker_drives_the_connection_and_stops_the_server() {
    let home = TempHome::new("connection");
    let launcher = LocalServerLauncher::with_binary(
        LauncherConfig::new(home.path.clone()),
        find_server_binary().expect("find server binary"),
    )
    .expect("create launcher");
    let mut shell = LocalConnectionShell::new(launcher);
    shell.start(Duration::ZERO).expect("start shell");
    let origin = Instant::now();
    let handle = ShellHandle::spawn(shell, origin).expect("spawn worker");
    let deadline = Instant::now() + TEST_TIMEOUT;
    let mut connected = false;
    while Instant::now() < deadline && !connected {
        for event in handle.drain_events() {
            if let ShellEvent::Snapshot(snapshot) = event {
                connected =
                    snapshot.server_ready && snapshot.view.state == ConnectionState::Connected;
            }
        }
        if !connected {
            thread::sleep(POLL_INTERVAL);
        }
    }
    assert!(connected, "worker did not reach a ready connection");
    handle.shutdown().expect("shutdown worker");
    assert!(!home.path.join(OWNER_RECORD_FILE).exists());
}

#[test]
fn n1_worker_snapshot_keeps_readiness_seen_after_the_process_ends() {
    let home = TempHome::new(EXIT_AFTER_READY_MARKER);
    let launcher =
        LocalServerLauncher::with_binary(LauncherConfig::new(home.path.clone()), helper_binary())
            .expect("create launcher");
    let mut shell = LocalConnectionShell::new(launcher);
    shell.start(Duration::ZERO).expect("start shell");
    let origin = Instant::now();
    let handle = ShellHandle::spawn(shell, origin).expect("spawn worker");
    let deadline = Instant::now() + TEST_TIMEOUT;
    let mut saw_ready = false;
    let mut saw_seen_after_end = false;
    while Instant::now() < deadline && !(saw_ready && saw_seen_after_end) {
        for event in handle.drain_events() {
            if let ShellEvent::Snapshot(snapshot) = event {
                if snapshot.server_ready && snapshot.readiness_seen {
                    saw_ready = true;
                }
                if saw_ready && !snapshot.server_ready && snapshot.readiness_seen {
                    saw_seen_after_end = true;
                }
            }
        }
        if !(saw_ready && saw_seen_after_end) {
            thread::sleep(POLL_INTERVAL);
        }
    }
    assert!(saw_ready, "worker did not report a ready snapshot");
    assert!(
        saw_seen_after_end,
        "worker dropped readiness_seen after the process ended"
    );
    handle.shutdown().expect("shutdown worker");
}

#[test]
fn b12_request_snapshot_resends_catalog_and_environment_data() {
    let home = TempHome::new("reopen");
    let launcher = LocalServerLauncher::with_binary(
        LauncherConfig::new(home.path.clone()),
        find_server_binary().expect("find server binary"),
    )
    .expect("create launcher");
    let mut shell = LocalConnectionShell::new(launcher);
    shell.start(Duration::ZERO).expect("start shell");
    let origin = Instant::now();
    let handle = ShellHandle::spawn(shell, origin).expect("spawn worker");
    assert!(
        wait_for_live_environment(&handle),
        "worker did not report live environment data"
    );
    let quiet_until = Instant::now() + Duration::from_millis(200);
    while Instant::now() < quiet_until {
        drop(handle.drain_events());
        thread::sleep(POLL_INTERVAL);
    }
    handle.request_snapshot().expect("request snapshot");
    assert!(
        wait_for_catalog_and_environment(&handle),
        "snapshot request did not resend data"
    );
    handle.shutdown().expect("shutdown worker");
}

fn wait_for_live_environment(handle: &ShellHandle) -> bool {
    let deadline = Instant::now() + TEST_TIMEOUT;
    while Instant::now() < deadline {
        if handle
            .drain_events()
            .into_iter()
            .any(|event| matches!(event, ShellEvent::Environment(EnvironmentViewData::Live(_))))
        {
            return true;
        }
        thread::sleep(POLL_INTERVAL);
    }
    false
}

fn wait_for_catalog_and_environment(handle: &ShellHandle) -> bool {
    let deadline = Instant::now() + TEST_TIMEOUT;
    let mut catalog = false;
    let mut environment = false;
    while Instant::now() < deadline && !(catalog && environment) {
        for event in handle.drain_events() {
            match event {
                ShellEvent::Catalog { .. } => catalog = true,
                ShellEvent::Environment(EnvironmentViewData::Live(_)) => environment = true,
                _ => {}
            }
        }
        if !(catalog && environment) {
            thread::sleep(POLL_INTERVAL);
        }
    }
    catalog && environment
}

fn drain_quiet(handle: &ShellHandle) {
    let quiet_until = Instant::now() + Duration::from_millis(300);
    while Instant::now() < quiet_until {
        drop(handle.drain_events());
        thread::sleep(POLL_INTERVAL);
    }
}

fn is_live_stream_data(event: &ShellEvent) -> bool {
    matches!(event, ShellEvent::Catalog { data, .. } if data.phase == CatalogPhase::Live)
        || matches!(event, ShellEvent::Environment(EnvironmentViewData::Live(_)))
}

fn collect_retry_until_live(handle: &ShellHandle) -> Vec<ShellEvent> {
    let deadline = Instant::now() + TEST_TIMEOUT;
    let mut events = Vec::new();
    let mut mark = false;
    let mut live_catalog = false;
    let mut live_environment = false;
    while Instant::now() < deadline && !(mark && live_catalog && live_environment) {
        for event in handle.drain_events() {
            if matches!(event, ShellEvent::RetryStarted) {
                mark = true;
            }
            if mark {
                match &event {
                    ShellEvent::Catalog { data, .. } if data.phase == CatalogPhase::Live => {
                        live_catalog = true;
                    }
                    ShellEvent::Environment(EnvironmentViewData::Live(_)) => {
                        live_environment = true;
                    }
                    _ => {}
                }
            }
            events.push(event);
        }
        if !(mark && live_catalog && live_environment) {
            thread::sleep(POLL_INTERVAL);
        }
    }
    events
}

#[test]
fn e14_worker_emits_retry_started_after_closing_old_streams() {
    let home = TempHome::new("retry-order");
    let handle = start_worker(&home);
    assert!(
        wait_for_catalog_and_environment(&handle),
        "worker did not report initial data"
    );
    drain_quiet(&handle);
    handle.request_retry().expect("request retry");
    let events = collect_retry_until_live(&handle);
    let mark = events
        .iter()
        .position(|event| matches!(event, ShellEvent::RetryStarted))
        .expect("worker did not emit RetryStarted");
    assert!(
        events[..mark]
            .iter()
            .all(|event| !is_live_stream_data(event)),
        "live stream data before RetryStarted"
    );
    assert!(
        events[mark + 1..].iter().any(|event| {
            matches!(event, ShellEvent::Catalog { data, .. } if data.phase == CatalogPhase::Live)
        }),
        "no live catalog data after RetryStarted"
    );
    assert!(
        events[mark + 1..]
            .iter()
            .any(|event| matches!(event, ShellEvent::Environment(EnvironmentViewData::Live(_)))),
        "no live environment data after RetryStarted"
    );
    handle.shutdown().expect("shutdown worker");
}

fn start_worker(home: &TempHome) -> ShellHandle {
    let launcher = LocalServerLauncher::with_binary(
        LauncherConfig::new(home.path.clone()),
        find_server_binary().expect("find server binary"),
    )
    .expect("create launcher");
    let mut shell = LocalConnectionShell::new(launcher);
    shell.start(Duration::ZERO).expect("start shell");
    ShellHandle::spawn(shell, Instant::now()).expect("spawn worker")
}

fn wait_for_project_create(handle: &ShellHandle, command_id: &str) {
    let deadline = Instant::now() + TEST_TIMEOUT;
    loop {
        for event in handle.drain_events() {
            if let ShellEvent::ProjectCreate {
                command_id: got,
                result,
            } = event
                && got == command_id
            {
                assert!(!result.expect("project create result").is_empty());
                return;
            }
        }
        assert!(Instant::now() < deadline, "project create timed out");
        thread::sleep(POLL_INTERVAL);
    }
}

fn wait_for_thread_create(handle: &ShellHandle, command_id: &str) {
    let deadline = Instant::now() + TEST_TIMEOUT;
    loop {
        for event in handle.drain_events() {
            if let ShellEvent::CreateThread {
                command_id: got,
                result,
            } = event
                && got == command_id
            {
                result.expect("create thread result");
                return;
            }
        }
        assert!(Instant::now() < deadline, "thread create timed out");
        thread::sleep(POLL_INTERVAL);
    }
}

fn wait_for_seeded_rows(handle: &ShellHandle) -> bool {
    let deadline = Instant::now() + TEST_TIMEOUT;
    let mut catalog = false;
    let mut thread = false;
    while Instant::now() < deadline && !(catalog && thread) {
        for event in handle.drain_events() {
            match event {
                ShellEvent::Catalog { data, .. }
                    if data.project("p1").is_some() && data.thread("t1").is_some() =>
                {
                    catalog = true;
                }
                ShellEvent::Thread(Some(data))
                    if data.thread_id == "t1"
                        && data.has_projection
                        && data.content().is_some() =>
                {
                    thread = true;
                }
                _ => {}
            }
        }
        if !(catalog && thread) {
            thread::sleep(POLL_INTERVAL);
        }
    }
    catalog && thread
}

fn seed_rows_and_thread(handle: &ShellHandle, home: &Path) -> bool {
    let workspace = home.join("workspace");
    fs::create_dir_all(&workspace).expect("create workspace");
    handle
        .for_identity(handle.live_connection().1)
        .start_project_create("cmd-project".to_string(), project_input("p1", &workspace))
        .expect("start project create");
    wait_for_project_create(handle, "cmd-project");
    let input = CreateThreadInput {
        thread_id: Some("t1".to_string()),
        project_id: "p1".to_string(),
        title: "Alpha".to_string(),
        provider_id: "local-acp".to_string(),
        model: "default".to_string(),
        permission_mode: PermissionMode::Unrestricted,
        work_style: WorkStyle::NormalWork,
        first_message: Some(CreateThreadMessage {
            message_id: Some("m1".to_string()),
            text: "Hello".to_string(),
        }),
    };
    handle
        .for_identity(handle.live_connection().1)
        .start_create_thread("cmd-thread".to_string(), input)
        .expect("start thread create");
    wait_for_thread_create(handle, "cmd-thread");
    handle
        .for_identity(handle.live_connection().1)
        .set_thread(Some("t1".to_string()))
        .expect("set thread");
    handle.request_snapshot().expect("request snapshot");
    wait_for_seeded_rows(handle)
}

fn server_pid(home: &Path) -> u32 {
    let deadline = Instant::now() + TEST_TIMEOUT;
    loop {
        if let Ok(text) = fs::read_to_string(home.join(OWNER_RECORD_FILE))
            && let Ok(value) = serde_json::from_str::<serde_json::Value>(&text)
            && let Some(pid) = value.get("process_id").and_then(serde_json::Value::as_u64)
        {
            return u32::try_from(pid).expect("server pid fits u32");
        }
        assert!(Instant::now() < deadline, "owner record did not appear");
        thread::sleep(POLL_INTERVAL);
    }
}

fn stop_server_process(home: &Path) {
    let pid = server_pid(home).to_string();
    if cfg!(target_os = "windows") {
        let _ = Command::new("taskkill")
            .args(["/PID", pid.as_str(), "/F"])
            .status();
    } else {
        let _ = Command::new("kill").args(["-9", pid.as_str()]).status();
    }
}

fn wait_for_connection_state(handle: &ShellHandle, state: ConnectionState) -> bool {
    let deadline = Instant::now() + TEST_TIMEOUT;
    while Instant::now() < deadline {
        for event in handle.drain_events() {
            if let ShellEvent::Snapshot(snapshot) = event
                && snapshot.view.state == state
            {
                return true;
            }
        }
        thread::sleep(POLL_INTERVAL);
    }
    false
}

fn assert_retry_events_keep_rows(events: &[ShellEvent]) {
    for event in events {
        match event {
            ShellEvent::Catalog { data, .. } => {
                assert!(data.project("p1").is_some(), "catalog lost project row");
                assert!(data.thread("t1").is_some(), "catalog lost thread row");
            }
            ShellEvent::Thread(data) => {
                let data = data.as_ref().expect("thread event has no data");
                assert_eq!(data.thread_id, "t1");
                assert!(
                    data.has_projection && data.content().is_some(),
                    "thread content was lost"
                );
            }
            _ => {}
        }
    }
}

#[test]
fn h1_retry_with_server_away_keeps_rows_and_thread_content() {
    let home = TempHome::new("retry-away-rows");
    let handle = start_worker(&home);
    wait_connected(&handle);
    assert!(seed_rows_and_thread(&handle, &home.path), "row seed failed");
    drain_quiet(&handle);
    stop_server_process(&home.path);
    assert!(
        wait_for_connection_state(&handle, ConnectionState::Reconnecting),
        "worker did not report a lost connection"
    );
    handle.drain_events();
    handle.request_retry().expect("request retry");
    let events = collect_retry_until_live(&handle);
    assert!(
        events
            .iter()
            .any(|event| matches!(event, ShellEvent::RetryStarted)),
        "worker did not emit RetryStarted"
    );
    assert_retry_events_keep_rows(&events);
    handle.shutdown().expect("shutdown worker");
}

#[test]
fn h1_connected_retry_keeps_rows_and_sends_live_data_after_mark() {
    let home = TempHome::new("retry-connected-rows");
    let handle = start_worker(&home);
    wait_connected(&handle);
    assert!(seed_rows_and_thread(&handle, &home.path), "row seed failed");
    drain_quiet(&handle);
    handle.request_retry().expect("request retry");
    let events = collect_retry_until_live(&handle);
    let mark = events
        .iter()
        .position(|event| matches!(event, ShellEvent::RetryStarted))
        .expect("worker did not emit RetryStarted");
    assert_retry_events_keep_rows(&events);
    assert!(
        events[mark + 1..].iter().any(|event| matches!(
            event,
            ShellEvent::Catalog { data, .. }
                if data.phase == CatalogPhase::Live && data.thread("t1").is_some()
        )),
        "no live catalog after RetryStarted"
    );
    assert!(
        events[mark + 1..]
            .iter()
            .any(|event| matches!(event, ShellEvent::Environment(EnvironmentViewData::Live(_)))),
        "no live environment after RetryStarted"
    );
    handle.shutdown().expect("shutdown worker");
}

fn wait_for_thread_lookup(handle: &ShellHandle, thread_id: &str) -> bool {
    let deadline = Instant::now() + TEST_TIMEOUT;
    while Instant::now() < deadline {
        for event in handle.drain_events() {
            if let ShellEvent::ThreadLookup { thread_id: got, .. } = event
                && got == thread_id
            {
                return true;
            }
        }
        thread::sleep(POLL_INTERVAL);
    }
    false
}

#[test]
fn h1_lookup_waiting_during_retry_gets_an_answer() {
    let home = TempHome::new("retry-lookup");
    let handle = start_worker(&home);
    wait_connected(&handle);
    stop_server_process(&home.path);
    assert!(
        wait_for_connection_state(&handle, ConnectionState::Reconnecting),
        "worker did not report a lost connection"
    );
    handle.drain_events();
    handle
        .for_identity(handle.live_connection().1)
        .lookup_thread("missing-thread".to_string(), None)
        .expect("lookup thread");
    handle.request_retry().expect("request retry");
    assert!(
        wait_for_thread_lookup(&handle, "missing-thread"),
        "lookup had no answer after the retry"
    );
    handle.shutdown().expect("shutdown worker");
}

fn wait_connected(handle: &ShellHandle) {
    let deadline = Instant::now() + TEST_TIMEOUT;
    let mut connected = false;
    while Instant::now() < deadline && !connected {
        for event in handle.drain_events() {
            if let ShellEvent::Snapshot(snapshot) = event {
                connected =
                    snapshot.server_ready && snapshot.view.state == ConnectionState::Connected;
            }
        }
        if !connected {
            thread::sleep(POLL_INTERVAL);
        }
    }
    assert!(connected, "worker did not reach a ready connection");
}

fn project_input(project_id: &str, workspace: &std::path::Path) -> CreateProjectInput {
    CreateProjectInput {
        project_id: project_id.to_string(),
        title: project_id.to_string(),
        workspace_root: workspace.to_string_lossy().into_owned(),
        create_folder: false,
    }
}

#[test]
fn a1_a18_shell_worker_runs_two_project_create_calls_with_command_ids() {
    let home = TempHome::new("two-project-calls");
    let first_workspace = home.path.join("one");
    let second_workspace = home.path.join("two");
    fs::create_dir_all(&first_workspace).expect("create first workspace");
    fs::create_dir_all(&second_workspace).expect("create second workspace");
    let launcher = LocalServerLauncher::with_binary(
        LauncherConfig::new(home.path.clone()),
        find_server_binary().expect("find server binary"),
    )
    .expect("create launcher");
    let mut shell = LocalConnectionShell::new(launcher);
    shell.start(Duration::ZERO).expect("start shell");
    let origin = Instant::now();
    let handle = ShellHandle::spawn(shell, origin).expect("spawn worker");
    wait_connected(&handle);
    handle
        .for_identity(handle.live_connection().1)
        .start_project_create(
            "cmd-one".to_string(),
            project_input("p-one", &first_workspace),
        )
        .expect("start first call");
    handle
        .for_identity(handle.live_connection().1)
        .start_project_create(
            "cmd-two".to_string(),
            project_input("p-two", &second_workspace),
        )
        .expect("start second call");
    let deadline = Instant::now() + TEST_TIMEOUT;
    let mut first = None;
    let mut second = None;
    while Instant::now() < deadline && (first.is_none() || second.is_none()) {
        for event in handle.drain_events() {
            if let ShellEvent::ProjectCreate { command_id, result } = event {
                match (command_id.as_str(), result) {
                    ("cmd-one", Ok(project_id)) => first = Some(project_id),
                    ("cmd-two", Ok(project_id)) => second = Some(project_id),
                    _ => {}
                }
            }
        }
        if first.is_none() || second.is_none() {
            thread::sleep(POLL_INTERVAL);
        }
    }
    assert_eq!(first.as_deref(), Some("p-one"));
    assert_eq!(second.as_deref(), Some("p-two"));
    handle.shutdown().expect("shutdown worker");
}

#[test]
fn a1_a18_shell_worker_quit_drops_a_pending_project_call() {
    let home = TempHome::new("pending-project-call");
    let workspace = home.path.join("workspace");
    fs::create_dir_all(&workspace).expect("create workspace");
    let launcher = LocalServerLauncher::with_binary(
        LauncherConfig::new(home.path.clone()),
        find_server_binary().expect("find server binary"),
    )
    .expect("create launcher");
    let mut shell = LocalConnectionShell::new(launcher);
    shell.start(Duration::ZERO).expect("start shell");
    let origin = Instant::now();
    let handle = ShellHandle::spawn(shell, origin).expect("spawn worker");
    wait_connected(&handle);
    handle
        .for_identity(handle.live_connection().1)
        .start_project_create(
            "cmd-pending".to_string(),
            project_input("p-pending", &workspace),
        )
        .expect("start pending call");
    let started = Instant::now();
    handle.shutdown().expect("shutdown worker");
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "shutdown waited for the pending call"
    );
}

fn answer_input(request_id: &str) -> AnswerApprovalRequestInput {
    AnswerApprovalRequestInput {
        thread_id: "missing-thread".to_string(),
        request_id: request_id.to_string(),
        decision: ApprovalDecision::Approve,
    }
}

#[test]
fn b35_e7_shell_worker_reports_answer_calls_with_command_ids() {
    let home = TempHome::new("two-answer-calls");
    let launcher = LocalServerLauncher::with_binary(
        LauncherConfig::new(home.path.clone()),
        find_server_binary().expect("find server binary"),
    )
    .expect("create launcher");
    let mut shell = LocalConnectionShell::new(launcher);
    shell.start(Duration::ZERO).expect("start shell");
    let origin = Instant::now();
    let handle = ShellHandle::spawn(shell, origin).expect("spawn worker");
    wait_connected(&handle);
    handle
        .for_identity(handle.live_connection().1)
        .start_approval_answer("cmd-answer-one".to_string(), answer_input("missing-one"))
        .expect("start first answer");
    handle
        .for_identity(handle.live_connection().1)
        .start_approval_answer("cmd-answer-two".to_string(), answer_input("missing-two"))
        .expect("start second answer");
    let deadline = Instant::now() + TEST_TIMEOUT;
    let mut seen = Vec::new();
    while Instant::now() < deadline && seen.len() < 2 {
        for event in handle.drain_events() {
            if let ShellEvent::ApprovalAnswer { command_id, result } = event {
                assert!(result.is_err(), "missing request must be refused");
                assert!(result.err().is_some_and(|error| error.refusal().is_some()));
                seen.push(command_id);
            }
        }
        if seen.len() < 2 {
            thread::sleep(POLL_INTERVAL);
        }
    }
    assert_eq!(seen.len(), 2);
    assert!(seen.contains(&"cmd-answer-one".to_string()));
    assert!(seen.contains(&"cmd-answer-two".to_string()));
    handle.shutdown().expect("shutdown worker");
}

#[test]
fn p1_b24_shell_worker_reads_real_file_through_server() {
    let home = TempHome::new("file-content");
    let workspace = home.path.join("workspace");
    fs::create_dir_all(&workspace).expect("create workspace");
    fs::write(workspace.join("note.txt"), "real file text").expect("write file");
    let launcher = LocalServerLauncher::with_binary(
        LauncherConfig::new(home.path.clone()),
        find_server_binary().expect("find server binary"),
    )
    .expect("create launcher");
    let mut shell = LocalConnectionShell::new(launcher);
    shell.start(Duration::ZERO).expect("start shell");
    let handle = ShellHandle::spawn(shell, Instant::now()).expect("spawn worker");
    wait_connected(&handle);
    handle
        .for_identity(handle.live_connection().1)
        .start_file_content_read(
            1,
            workspace.to_string_lossy().into_owned(),
            "note.txt".to_string(),
        )
        .expect("start file read");
    let deadline = Instant::now() + TEST_TIMEOUT;
    let mut outcome = None;
    while Instant::now() < deadline && outcome.is_none() {
        for event in handle.drain_events() {
            if let ShellEvent::FileContent { read_id: 1, result } = event {
                outcome = Some(result.0);
            }
        }
        if outcome.is_none() {
            thread::sleep(POLL_INTERVAL);
        }
    }
    let result = outcome
        .expect("worker must return a file content reply")
        .expect("real server must return file text");
    assert_eq!(result.file_path, "note.txt");
    assert_eq!(result.contents, "real file text");
    handle.shutdown().expect("shutdown worker");
}
