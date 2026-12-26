#[allow(dead_code)]
#[path = "support/identity_relay.rs"]
mod identity_relay;

use std::fs;
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, Shutdown, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use raktar_app::launcher::{LauncherConfig, LocalServerLauncher};
use raktar_app::server_binary::find_server_binary;
use raktar_app::shell_connection::LocalConnectionShell;
use raktar_app::shell_runner::{ShellEvent, ShellHandle};
use raktar_app::startup_secret::StartupSecret;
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
const PROXY_BUF_LEN: usize = 4096;
const PROXY_POLL_STEP: Duration = Duration::from_millis(10);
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

fn wait_connected(handle: &ShellHandle) -> String {
    let deadline = Instant::now() + TEST_TIMEOUT;
    while Instant::now() < deadline {
        for event in handle.drain_events() {
            if let ShellEvent::Snapshot(snapshot) = event
                && snapshot.server_ready
                && snapshot.view.state == ConnectionState::Connected
                && let Some(identity) = snapshot.view.identity
            {
                return identity;
            }
        }
        thread::sleep(POLL_INTERVAL);
    }
    panic!("worker did not reach a ready connection");
}

fn register_project(handle: &ShellHandle, env_id: &str, project_id: &str, folder: &Path) {
    let input = CreateProjectInput {
        project_id: project_id.to_string(),
        title: project_id.to_string(),
        workspace_root: folder.to_string_lossy().into_owned(),
        create_folder: false,
    };
    handle
        .for_identity(Some(env_id.to_string()))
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
    let env_id = wait_connected(&handle);
    register_project(&handle, &env_id, "diff-read", &repo);
    handle
        .for_identity(Some(env_id))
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
    let env_id = wait_connected(&handle);
    register_project(&handle, &env_id, "diff-ws", &repo);
    let folder = repo.to_string_lossy().into_owned();
    let file_path = note.to_string_lossy().into_owned();
    handle
        .for_identity(Some(env_id.clone()))
        .start_file_diff_read(1, folder.clone(), file_path.clone(), None, true)
        .expect("start ignored whitespace diff");
    let ignored = wait_for_diff(&handle, 1).expect("ignored whitespace diff reply");
    assert!(ignored.file_change.is_none());
    assert!(ignored.patch.is_empty());
    handle
        .for_identity(Some(env_id))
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
    let env_id = wait_connected(&handle);
    register_project(&handle, &env_id, "diff-outside", &repo);
    handle
        .for_identity(Some(env_id))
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
    let env_id = wait_connected(&handle);
    handle
        .for_identity(Some(env_id))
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

struct HoldProxy {
    port: u16,
    hold: Arc<AtomicBool>,
    stopped: Arc<AtomicBool>,
    sockets: Arc<Mutex<Vec<TcpStream>>>,
}

impl HoldProxy {
    fn start(target_port: u16) -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind hold proxy");
        let port = listener.local_addr().expect("hold proxy addr").port();
        listener.set_nonblocking(true).expect("proxy nonblocking");
        let hold = Arc::new(AtomicBool::new(false));
        let stopped = Arc::new(AtomicBool::new(false));
        let sockets = Arc::new(Mutex::new(Vec::new()));
        let (h, s, sk) = (
            Arc::clone(&hold),
            Arc::clone(&stopped),
            Arc::clone(&sockets),
        );
        thread::spawn(move || proxy_accept_loop(listener, target_port, h, s, sk));
        Self {
            port,
            hold,
            stopped,
            sockets,
        }
    }

    fn hold(&self) {
        self.hold.store(true, Ordering::SeqCst);
    }
}

impl Drop for HoldProxy {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::SeqCst);
        let list = match self.sockets.lock() {
            Ok(mut guard) => std::mem::take(&mut *guard),
            Err(poison) => std::mem::take(&mut *poison.into_inner()),
        };
        for stream in list {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }
}

fn proxy_accept_loop(
    listener: TcpListener,
    target_port: u16,
    hold: Arc<AtomicBool>,
    stopped: Arc<AtomicBool>,
    sockets: Arc<Mutex<Vec<TcpStream>>>,
) {
    while !stopped.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((client, _)) => spawn_hold_pair(client, target_port, &hold, &stopped, &sockets),
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => thread::sleep(PROXY_POLL_STEP),
            Err(_) => break,
        }
    }
}

fn spawn_hold_pair(
    client: TcpStream,
    target_port: u16,
    hold: &Arc<AtomicBool>,
    stopped: &Arc<AtomicBool>,
    sockets: &Arc<Mutex<Vec<TcpStream>>>,
) {
    let _ = client.set_nonblocking(false);
    record_proxy_socket(sockets, &client);
    if hold.load(Ordering::SeqCst) {
        return;
    }
    let Ok(server) = TcpStream::connect((Ipv4Addr::LOCALHOST, target_port)) else {
        let _ = client.shutdown(Shutdown::Both);
        return;
    };
    record_proxy_socket(sockets, &server);
    let (h, st) = (Arc::clone(hold), Arc::clone(stopped));
    if let (Ok(c_in), Ok(s_out)) = (client.try_clone(), server.try_clone()) {
        thread::spawn(move || forward_with_hold(c_in, s_out, h, st));
    }
    let (mut s_in, mut c_out) = (server, client);
    thread::spawn(move || {
        let _ = io::copy(&mut s_in, &mut c_out);
        let _ = c_out.shutdown(Shutdown::Both);
    });
}

fn record_proxy_socket(sockets: &Mutex<Vec<TcpStream>>, stream: &TcpStream) {
    if let (Ok(copy), Ok(mut guard)) = (stream.try_clone(), sockets.lock()) {
        guard.push(copy);
    }
}

fn forward_with_hold(
    mut client: TcpStream,
    mut server: TcpStream,
    hold: Arc<AtomicBool>,
    stopped: Arc<AtomicBool>,
) {
    let mut buf = [0u8; PROXY_BUF_LEN];
    while let Ok(n) = client.read(&mut buf) {
        if n == 0 {
            break;
        }
        while hold.load(Ordering::SeqCst) {
            if stopped.load(Ordering::SeqCst) {
                return;
            }
            thread::sleep(PROXY_POLL_STEP);
        }
        if server.write_all(&buf[..n]).is_err() {
            break;
        }
    }
    let _ = server.shutdown(Shutdown::Both);
}

fn create_probe_launcher(home: &TempHome, start_folder: &Path, port: u16) -> LocalServerLauncher {
    let mut config = LauncherConfig::new(home.path.clone());
    config.configured_port = Some(port);
    let working_folder = start_folder.as_os_str().to_os_string();
    LocalServerLauncher::with_binary_and_env(config, helper_binary(), move |name| {
        if name == UNIX_HOME_VAR || name == WINDOWS_HOME_VAR {
            Some(working_folder.clone())
        } else {
            None
        }
    })
    .expect("create probe launcher")
}

fn start_probe_from_launcher(launcher: LocalServerLauncher) -> ShellHandle {
    let mut shell = LocalConnectionShell::new(launcher);
    shell.start(Duration::ZERO).expect("start probe shell");
    ShellHandle::spawn(shell, Instant::now()).expect("spawn probe worker")
}

#[test]
fn f9_shell_worker_fails_pending_diff_read_on_exit() {
    let home = TempHome::new("pending-exit");
    let real_home = TempHome::new("pending-real");
    let start_folder = home.path.join(START_FOLDER_NAME);
    fs::create_dir_all(&start_folder).expect("create start folder");
    let real_port = identity_relay::free_port();
    let proxy = HoldProxy::start(real_port);
    let launcher = create_probe_launcher(&home, &start_folder, proxy.port);
    let secret: StartupSecret = launcher.startup_secret();
    let _real_server = identity_relay::RealServer::start(&real_home.path, real_port, &secret);
    let handle = start_probe_from_launcher(launcher);
    let env_id = wait_connected(&handle);
    proxy.hold();
    handle
        .for_identity(Some(env_id))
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
    assert!(matches!(error.kind(), ClientErrorKind::Runtime));
}
