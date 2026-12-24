use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use raktar_app::environment_data::EnvironmentViewData;
use raktar_app::launcher::{LauncherConfig, LocalServerLauncher};
use raktar_app::server_binary::find_server_binary;
use raktar_app::shell_connection::LocalConnectionShell;
use raktar_app::shell_runner::{ShellEvent, ShellHandle};
use raktar_client::{
    AnswerApprovalRequestInput, ApprovalDecision, ConnectionState, CreateProjectInput,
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
                ShellEvent::Catalog(_) => catalog = true,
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

fn is_stream_fact(event: &ShellEvent) -> bool {
    matches!(
        event,
        ShellEvent::Catalog(_) | ShellEvent::Thread(_) | ShellEvent::Environment(_)
    )
}

fn drain_quiet(handle: &ShellHandle) {
    let quiet_until = Instant::now() + Duration::from_millis(300);
    while Instant::now() < quiet_until {
        drop(handle.drain_events());
        thread::sleep(POLL_INTERVAL);
    }
}

fn collect_retry_events(handle: &ShellHandle) -> Vec<ShellEvent> {
    let deadline = Instant::now() + TEST_TIMEOUT;
    let mut events = Vec::new();
    let mut mark = false;
    let mut new_environment = false;
    while Instant::now() < deadline && !(mark && new_environment) {
        for event in handle.drain_events() {
            if matches!(event, ShellEvent::RetryStarted) {
                mark = true;
            }
            if mark && matches!(event, ShellEvent::Environment(EnvironmentViewData::Live(_))) {
                new_environment = true;
            }
            events.push(event);
        }
        if !(mark && new_environment) {
            thread::sleep(POLL_INTERVAL);
        }
    }
    events
}

#[test]
fn e14_worker_emits_retry_started_after_closing_old_streams() {
    let home = TempHome::new("retry-order");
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
        wait_for_catalog_and_environment(&handle),
        "worker did not report initial data"
    );
    drain_quiet(&handle);
    handle.request_retry().expect("request retry");
    let events = collect_retry_events(&handle);
    let mark = events
        .iter()
        .position(|event| matches!(event, ShellEvent::RetryStarted))
        .expect("worker did not emit RetryStarted");
    assert!(
        events[..mark].iter().all(|event| !is_stream_fact(event)),
        "old stream fact before RetryStarted"
    );
    assert!(
        events[mark + 1..]
            .iter()
            .any(|event| matches!(event, ShellEvent::Environment(EnvironmentViewData::Live(_)))),
        "no new environment data after RetryStarted"
    );
    assert!(
        events[mark + 1..].iter().all(|event| !matches!(
            event,
            ShellEvent::Environment(EnvironmentViewData::NotLive(_))
        )),
        "old environment data after RetryStarted"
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
        .start_project_create(
            "cmd-one".to_string(),
            project_input("p-one", &first_workspace),
        )
        .expect("start first call");
    handle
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
        .start_approval_answer("cmd-answer-one".to_string(), answer_input("missing-one"))
        .expect("start first answer");
    handle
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
