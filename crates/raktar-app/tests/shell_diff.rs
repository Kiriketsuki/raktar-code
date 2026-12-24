use std::fs;
use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use raktar_app::launcher::{LauncherConfig, LocalServerLauncher};
use raktar_app::server_binary::find_server_binary;
use raktar_app::shell_connection::LocalConnectionShell;
use raktar_app::shell_runner::{ShellEvent, ShellHandle};
use raktar_client::{
    ClientError, ClientErrorKind, ConnectionState, CreateProjectInput, FileChangeKind,
    FileDiffResult,
};

const TEST_TIMEOUT: Duration = Duration::from_secs(20);
const POLL_INTERVAL: Duration = Duration::from_millis(20);
const GIT_USER_NAME: &str = "Test User";
const GIT_USER_EMAIL: &str = "test@example.com";
const NOTE_RELATIVE_PATH: &str = "src/note.txt";
const COMMIT_MESSAGE: &str = "initial commit";
const PATH_OUTSIDE_REPOSITORY_REASON: &str = "path-outside-repository";
const FOLDER_NOT_ALLOWED_REASON: &str = "folder-not-allowed";
const START_FOLDER_NAME: &str = "start";
const UNIX_HOME_VAR: &str = "HOME";
const WINDOWS_HOME_VAR: &str = "USERPROFILE";
const EXAMPLE_EXE_STEM: &str = "launcher_probe_server";
const PENDING_DIFF_READ_ID: u64 = 42;
const PENDING_SETTLE_WAIT: Duration = Duration::from_millis(120);
static NEXT_ID: AtomicU64 = AtomicU64::new(0);

struct TempHome {
    path: PathBuf,
}

impl TempHome {
    fn new(name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-app-diff-{name}-{}-{id}",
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

fn start_worker(home: &TempHome) -> ShellHandle {
    let start_folder = home.path.join(START_FOLDER_NAME);
    fs::create_dir_all(&start_folder).expect("create start folder");
    let working_folder = start_folder.into_os_string();
    let launcher = LocalServerLauncher::with_binary_and_env(
        LauncherConfig::new(home.path.clone()),
        find_server_binary().expect("find server binary"),
        move |name| {
            if name == UNIX_HOME_VAR || name == WINDOWS_HOME_VAR {
                Some(working_folder.clone())
            } else {
                None
            }
        },
    )
    .expect("create launcher");
    let mut shell = LocalConnectionShell::new(launcher);
    shell.start(Duration::ZERO).expect("start shell");
    ShellHandle::spawn(shell, Instant::now()).expect("spawn worker")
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

fn register_project(handle: &ShellHandle, project_id: &str, folder: &Path) {
    let input = CreateProjectInput {
        project_id: project_id.to_string(),
        title: project_id.to_string(),
        workspace_root: folder.to_string_lossy().into_owned(),
        create_folder: false,
    };
    handle
        .start_project_create("cmd-project".to_string(), input)
        .expect("start project create");
    let deadline = Instant::now() + TEST_TIMEOUT;
    loop {
        for event in handle.drain_events() {
            if let ShellEvent::ProjectCreate { command_id, result } = event
                && command_id == "cmd-project"
            {
                assert!(!result.expect("project create result").is_empty());
                return;
            }
        }
        assert!(Instant::now() < deadline, "project create timed out");
        thread::sleep(POLL_INTERVAL);
    }
}

fn run_git(repo: &Path, args: &[&str]) {
    let output = Command::new("git")
        .current_dir(repo)
        .args(args)
        .output()
        .expect("run git");
    assert!(
        output.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&output.stderr)
    );
}

fn init_git_repo(repo: &Path, initial_text: &str) -> PathBuf {
    let note = repo.join(NOTE_RELATIVE_PATH);
    let parent = note.parent().expect("note parent");
    fs::create_dir_all(parent).expect("create note directory");
    fs::write(&note, initial_text).expect("write initial note");
    run_git(repo, &["init"]);
    run_git(repo, &["config", "user.name", GIT_USER_NAME]);
    run_git(repo, &["config", "user.email", GIT_USER_EMAIL]);
    run_git(repo, &["add", NOTE_RELATIVE_PATH]);
    run_git(repo, &["commit", "-m", COMMIT_MESSAGE]);
    note
}

fn wait_for_diff(handle: &ShellHandle, target_read_id: u64) -> Result<FileDiffResult, ClientError> {
    let deadline = Instant::now() + TEST_TIMEOUT;
    loop {
        for event in handle.drain_events() {
            if let ShellEvent::FileDiff { read_id, result } = event
                && read_id == target_read_id
            {
                return result.0;
            }
        }
        assert!(Instant::now() < deadline, "file diff read timed out");
        thread::sleep(POLL_INTERVAL);
    }
}

fn error_reason(error: &ClientError) -> Option<&str> {
    match error.kind() {
        ClientErrorKind::Server(payload) => payload
            .details
            .as_ref()
            .and_then(|details| details.get("reason"))
            .and_then(serde_json::Value::as_str),
        _ => None,
    }
}

#[test]
fn b10_b14_b66_shell_worker_reads_real_file_diff_through_server() {
    let home = TempHome::new("real-diff");
    let repo = home.path.join("repo");
    let note = init_git_repo(&repo, "alpha\nbeta\n");
    fs::write(&note, "alpha\nbeta\ngamma\n").expect("edit note");
    let handle = start_worker(&home);
    wait_connected(&handle);
    register_project(&handle, "diff-read", &repo);
    handle
        .start_file_diff_read(
            1,
            repo.to_string_lossy().into_owned(),
            note.to_string_lossy().into_owned(),
            None,
            false,
        )
        .expect("start file diff read");
    let result = wait_for_diff(&handle, 1).expect("real server must return file diff");
    let change = result.file_change.expect("expected file change");
    assert_eq!(change.path, NOTE_RELATIVE_PATH);
    assert_eq!(change.change_kind, FileChangeKind::Changed);
    assert!(change.added_lines > 0);
    assert!(result.patch.contains("@@"));
    handle.shutdown().expect("shutdown worker");
}

#[test]
fn b15_b36_shell_worker_diff_honors_ignore_white_space() {
    let home = TempHome::new("ignore-ws");
    let repo = home.path.join("repo");
    let note = init_git_repo(&repo, "alpha line\nbeta line\n");
    fs::write(&note, "alpha  line\nbeta line\n").expect("edit whitespace");
    let handle = start_worker(&home);
    wait_connected(&handle);
    register_project(&handle, "diff-ws", &repo);
    let folder = repo.to_string_lossy().into_owned();
    let file_path = note.to_string_lossy().into_owned();
    handle
        .start_file_diff_read(1, folder.clone(), file_path.clone(), None, true)
        .expect("start ignored whitespace diff");
    let ignored = wait_for_diff(&handle, 1).expect("ignored whitespace diff reply");
    assert!(ignored.file_change.is_none());
    assert!(ignored.patch.is_empty());
    handle
        .start_file_diff_read(2, folder, file_path, None, false)
        .expect("start raw whitespace diff");
    let shown = wait_for_diff(&handle, 2).expect("raw whitespace diff reply");
    assert!(shown.file_change.is_some());
    assert!(!shown.patch.is_empty());
    handle.shutdown().expect("shutdown worker");
}

#[test]
fn e24_b48_shell_worker_diff_reports_path_outside_repository() {
    let home = TempHome::new("outside");
    let repo = home.path.join("repo");
    let _note = init_git_repo(&repo, "inside\n");
    let outside = home.path.join("outside.txt");
    fs::write(&outside, "outside\n").expect("write outside file");
    let handle = start_worker(&home);
    wait_connected(&handle);
    register_project(&handle, "diff-outside", &repo);
    handle
        .start_file_diff_read(
            1,
            repo.to_string_lossy().into_owned(),
            outside.to_string_lossy().into_owned(),
            None,
            false,
        )
        .expect("start outside path diff");
    let error = wait_for_diff(&handle, 1).expect_err("outside path must fail");
    assert_eq!(error_reason(&error), Some(PATH_OUTSIDE_REPOSITORY_REASON));
    handle.shutdown().expect("shutdown worker");
}

#[test]
fn e10_shell_worker_diff_reports_folder_not_allowed() {
    let home = TempHome::new("not-allowed");
    let unregistered = home.path.join("unregistered");
    fs::create_dir_all(&unregistered).expect("create unregistered folder");
    let handle = start_worker(&home);
    wait_connected(&handle);
    handle
        .start_file_diff_read(
            1,
            unregistered.to_string_lossy().into_owned(),
            NOTE_RELATIVE_PATH.to_string(),
            None,
            false,
        )
        .expect("start disallowed folder diff");
    let error = wait_for_diff(&handle, 1).expect_err("disallowed folder must fail");
    assert_eq!(error_reason(&error), Some(FOLDER_NOT_ALLOWED_REASON));
    handle.shutdown().expect("shutdown worker");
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

fn wait_server_ready(handle: &ShellHandle) {
    let deadline = Instant::now() + TEST_TIMEOUT;
    let mut ready = false;
    while Instant::now() < deadline && !ready {
        for event in handle.drain_events() {
            if let ShellEvent::Snapshot(snapshot) = event {
                ready = snapshot.server_ready;
            }
        }
        if !ready {
            thread::sleep(POLL_INTERVAL);
        }
    }
    assert!(ready, "worker did not report server readiness");
}

fn start_probe_worker(home: &TempHome, start_folder: &Path, port: u16) -> ShellHandle {
    let mut config = LauncherConfig::new(home.path.clone());
    config.configured_port = Some(port);
    let working_folder = start_folder.as_os_str().to_os_string();
    let launcher = LocalServerLauncher::with_binary_and_env(config, helper_binary(), move |name| {
        if name == UNIX_HOME_VAR || name == WINDOWS_HOME_VAR {
            Some(working_folder.clone())
        } else {
            None
        }
    })
    .expect("create probe launcher");
    let mut shell = LocalConnectionShell::new(launcher);
    shell.start(Duration::ZERO).expect("start probe shell");
    ShellHandle::spawn(shell, Instant::now()).expect("spawn probe worker")
}

#[test]
fn f9_shell_worker_fails_pending_diff_read_on_exit() {
    let home = TempHome::new("pending-exit");
    let start_folder = home.path.join(START_FOLDER_NAME);
    fs::create_dir_all(&start_folder).expect("create start folder");
    let _silent_server = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind silent listener");
    let port = _silent_server.local_addr().expect("listener addr").port();
    let handle = start_probe_worker(&home, &start_folder, port);
    wait_server_ready(&handle);
    handle
        .start_file_diff_read(
            PENDING_DIFF_READ_ID,
            start_folder.to_string_lossy().into_owned(),
            NOTE_RELATIVE_PATH.to_string(),
            None,
            false,
        )
        .expect("start pending diff read");
    thread::sleep(PENDING_SETTLE_WAIT);
    assert!(
        !handle.drain_events().into_iter().any(|event| matches!(
            event,
            ShellEvent::FileDiff { read_id, .. } if read_id == PENDING_DIFF_READ_ID
        )),
        "diff read must remain pending before worker exit"
    );
    let events = handle.shutdown_and_drain().expect("shutdown worker");
    let error = events
        .into_iter()
        .find_map(|event| match event {
            ShellEvent::FileDiff { read_id, result } if read_id == PENDING_DIFF_READ_ID => {
                Some(result.0.expect_err("pending diff read must fail on exit"))
            }
            _ => None,
        })
        .expect("worker exit must emit a diff failure for the pending read");
    assert!(matches!(error.kind(), ClientErrorKind::Runtime(_)));
}
