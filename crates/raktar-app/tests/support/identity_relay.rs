//! Real-server and TCP-relay helpers for testing `LocalConnectionShell` identity switches.

use std::fs;
use std::future::Future;
use std::io::{self, BufReader};
use std::net::{IpAddr, Ipv4Addr, Shutdown, TcpListener, TcpStream};
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::{
    Arc, Mutex, MutexGuard,
    mpsc::{self, Receiver},
};
use std::task::{Context, Poll, Waker};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use raktar_app::launcher::{LauncherConfig, LocalServerLauncher};
use raktar_app::local_state::{Draft, SavedThreadTexts, ThreadTextEntry};
use raktar_app::server_binary::find_server_binary;
use raktar_app::shell_connection::LocalConnectionShell;
use raktar_app::shell_runner::ShellHandle;
use raktar_app::startup_secret::{StartupSecret, current_window_number};
use raktar_client::{
    ClientError, ConnectionClient, ConnectionConfig, ConnectionState, ConnectionUpdate,
    CreateProjectInput, CreateThreadInput, CreateThreadMessage, KeepAliveTiming, PermissionMode,
    WorkStyle,
};
use raktar_launch::{
    LaunchMessage, ServerReport, read_server_report, write_launch_message, write_stop_request,
};
use raktar_wire::StartupToken;

pub const WAIT_LIMIT: Duration = Duration::from_secs(60);
pub const STOP_WAIT_LIMIT: Duration = Duration::from_secs(5);
pub const POLL_STEP: Duration = Duration::from_millis(25);
const EXIT_POLL_STEP: Duration = Duration::from_millis(10);
const RELAY_ACCEPT_STEP: Duration = Duration::from_millis(10);
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
pub const PROJECT_ID: &str = "p1";
pub const PROJECT_TITLE: &str = "Harbor Notes";
pub const THREAD_ID: &str = "t1";
const PROVIDER_ID: &str = "local-acp";
const DEFAULT_MODEL: &str = "default";
const DRAFT_CREATED_AT_MS: i64 = 1;
const CLOCK_ERROR: &str = "the startup token clock is not valid";
const TOKEN_ERROR: &str = "the startup token could not be derived";

static TEST_LOCK: Mutex<()> = Mutex::new(());

pub fn lock_tests() -> MutexGuard<'static, ()> {
    TEST_LOCK
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
}

pub fn free_port() -> u16 {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind loopback");
    listener.local_addr().expect("local addr").port()
}

pub fn distinct_port(avoid: u16) -> u16 {
    std::iter::repeat_with(free_port)
        .find(|&port| port != avoid)
        .expect("distinct port")
}

pub struct RealServer {
    child: Option<Child>,
    stdin: Option<ChildStdin>,
    port: u16,
}

impl RealServer {
    pub fn start(home: &Path, port: u16, secret: &StartupSecret) -> Self {
        let mut command = Command::new(find_server_binary().expect("find server binary"));
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        command.creation_flags(CREATE_NO_WINDOW);
        let mut child = command.spawn().expect("spawn real server");
        let (mut stdin, stdout) = (
            child.stdin.take().expect("server stdin"),
            child.stdout.take().expect("server stdout"),
        );
        let window = current_window_number(SystemTime::now()).expect("startup window");
        let launch = LaunchMessage {
            home_path: std::path::absolute(home).expect("abs home"),
            bind_host: IpAddr::V4(Ipv4Addr::LOCALHOST),
            port,
            startup_secret: secret.as_str().into(),
            startup_token: secret.startup_token(window).expect("startup token"),
        };
        write_launch_message(&mut stdin, &launch).expect("write launch");
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            while let Ok(Some(report)) = read_server_report(&mut reader) {
                if tx.send(report).is_err() {
                    break;
                }
            }
        });
        wait_server_ready(&rx);
        Self {
            child: Some(child),
            stdin: Some(stdin),
            port,
        }
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn base_url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }
}

impl Drop for RealServer {
    fn drop(&mut self) {
        if let Some(mut stdin) = self.stdin.take() {
            let _ = write_stop_request(&mut stdin);
        }
        if let Some(mut child) = self.child.take()
            && !wait_child_exit(&mut child, STOP_WAIT_LIMIT)
        {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn wait_server_ready(reports: &Receiver<ServerReport>) {
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        match reports.recv_timeout(POLL_STEP) {
            Ok(ServerReport::Ready) => return,
            Ok(ServerReport::Fatal { message, .. }) => panic!("server fatal: {message}"),
            Ok(_) => {}
            Err(mpsc::RecvTimeoutError::Timeout) => {
                assert!(Instant::now() < deadline, "server did not become ready");
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => panic!("server closed before ready"),
        }
    }
}

fn wait_child_exit(child: &mut Child, limit: Duration) -> bool {
    let deadline = Instant::now() + limit;
    while Instant::now() < deadline {
        if !matches!(child.try_wait(), Ok(None)) {
            return true;
        }
        thread::sleep(EXIT_POLL_STEP);
    }
    !matches!(child.try_wait(), Ok(None))
}

/// Local TCP relay on one fixed port so a real `LocalConnectionShell` can switch servers.
pub struct TcpRelay {
    port: u16,
    target_port: Arc<AtomicU16>,
    stopped: Arc<AtomicBool>,
    sockets: Arc<Mutex<Vec<TcpStream>>>,
}

impl TcpRelay {
    pub fn start(initial_target_port: u16) -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind relay");
        let port = listener.local_addr().expect("relay addr").port();
        listener.set_nonblocking(true).expect("relay nonblocking");
        let target_port = Arc::new(AtomicU16::new(initial_target_port));
        let stopped = Arc::new(AtomicBool::new(false));
        let sockets = Arc::new(Mutex::new(Vec::new()));
        let accept_target = Arc::clone(&target_port);
        let accept_stop = Arc::clone(&stopped);
        let accept_sockets = Arc::clone(&sockets);
        thread::spawn(move || {
            relay_accept_loop(listener, accept_target, accept_stop, accept_sockets)
        });
        Self {
            port,
            target_port,
            stopped,
            sockets,
        }
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn switch_to(&self, next_target_port: u16) {
        self.target_port.store(next_target_port, Ordering::SeqCst);
        close_all_sockets(&self.sockets);
    }
}

impl Drop for TcpRelay {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::SeqCst);
        close_all_sockets(&self.sockets);
    }
}

fn relay_accept_loop(
    listener: TcpListener,
    target_port: Arc<AtomicU16>,
    stopped: Arc<AtomicBool>,
    sockets: Arc<Mutex<Vec<TcpStream>>>,
) {
    while !stopped.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((client, _)) => {
                let target = target_port.load(Ordering::SeqCst);
                spawn_relay_pair(client, target, Arc::clone(&sockets));
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(RELAY_ACCEPT_STEP);
            }
            Err(_) => break,
        }
    }
}

fn spawn_relay_pair(client: TcpStream, target: u16, sockets: Arc<Mutex<Vec<TcpStream>>>) {
    let _ = client.set_nonblocking(false);
    let Ok(server) = TcpStream::connect((Ipv4Addr::LOCALHOST, target)) else {
        let _ = client.shutdown(Shutdown::Both);
        return;
    };
    if let Ok(mut guard) = sockets.lock() {
        if let Ok(copy) = client.try_clone() {
            guard.push(copy);
        }
        if let Ok(copy) = server.try_clone() {
            guard.push(copy);
        }
    }
    if let (Ok(mut c_in), Ok(mut s_out)) = (client.try_clone(), server.try_clone()) {
        thread::spawn(move || {
            let _ = io::copy(&mut c_in, &mut s_out);
            let _ = s_out.shutdown(Shutdown::Both);
        });
    }
    let (mut s_in, mut c_out) = (server, client);
    thread::spawn(move || {
        let _ = io::copy(&mut s_in, &mut c_out);
        let _ = c_out.shutdown(Shutdown::Both);
    });
}

fn close_all_sockets(sockets: &Mutex<Vec<TcpStream>>) {
    let list = match sockets.lock() {
        Ok(mut guard) => std::mem::take(&mut *guard),
        Err(poison) => std::mem::take(&mut *poison.into_inner()),
    };
    for stream in list {
        let _ = stream.shutdown(Shutdown::Both);
    }
}

#[cfg(windows)]
fn write_probe_script(home: &Path) -> PathBuf {
    let path = home.join("probe.cmd");
    let script = "@echo off\r\nset /p _=\r\necho {\"protocol_version\":1,\"state\":\"ready\"}\r\nset /p _=\r\n";
    fs::write(&path, script).expect("write probe script");
    path
}

#[cfg(unix)]
fn write_probe_script(home: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;

    let path = home.join("probe.sh");
    let script = "#!/bin/sh\nIFS= read -r _\nprintf '{\"protocol_version\":1,\"state\":\"ready\"}\\n'\nIFS= read -r _\n";
    fs::write(&path, script).expect("write probe script");
    let mut perms = fs::metadata(&path).expect("probe metadata").permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&path, perms).expect("probe chmod");
    path
}

pub fn create_relay_launcher(home: &Path, relay_port: u16) -> LocalServerLauncher {
    let mut config = LauncherConfig::new(home.to_path_buf());
    config.configured_port = Some(relay_port);
    LocalServerLauncher::with_binary(config, write_probe_script(home)).expect("relay launcher")
}

pub fn spawn_shell_from_launcher(launcher: LocalServerLauncher) -> ShellHandle {
    let mut shell = LocalConnectionShell::new(launcher);
    shell.start(Duration::ZERO).expect("start shell");
    ShellHandle::spawn(shell, Instant::now()).expect("spawn shell handle")
}

pub fn run_future<T>(future: impl Future<Output = T>, label: &str) -> T {
    let (mut fut, mut cx) = (pin!(future), Context::from_waker(Waker::noop()));
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        if let Poll::Ready(value) = fut.as_mut().poll(&mut cx) {
            return value;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {label}");
        thread::sleep(POLL_STEP);
    }
}

pub fn start_raw_client(
    base_url: &str,
    secret: StartupSecret,
) -> (ConnectionClient, Receiver<ConnectionUpdate>) {
    let source = Box::new(move || {
        let window = current_window_number(SystemTime::now())
            .map_err(|_| ClientError::input(CLOCK_ERROR))?;
        secret
            .startup_token(window)
            .map(StartupToken::new)
            .map_err(|_| ClientError::input(TOKEN_ERROR))
    });
    let config = ConnectionConfig {
        base_url: base_url.to_string(),
        startup_token_source: source,
        keep_alive: KeepAliveTiming::default(),
        expected_environment_identity: None,
    };
    let (client, updates) = ConnectionClient::start(config).expect("start client");
    client.set_server_ready_at(base_url).expect("mark ready");
    (client, updates)
}

pub fn wait_client_identity(updates: &Receiver<ConnectionUpdate>) -> String {
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        match updates.recv_timeout(POLL_STEP) {
            Ok(update)
                if update.state == ConnectionState::Connected && update.identity.is_some() =>
            {
                return update.identity.expect("identity");
            }
            Ok(_) => {}
            Err(mpsc::RecvTimeoutError::Timeout) => {
                assert!(Instant::now() < deadline, "client did not connect");
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => panic!("updates closed"),
        }
    }
}

pub fn seed_server_thread(
    base_url: &str,
    secret: StartupSecret,
    workspace: &Path,
    cmd_project: &str,
    cmd_thread: &str,
    title: &str,
    message: Option<(&str, &str)>,
) -> String {
    let (client, updates) = start_raw_client(base_url, secret);
    let identity = wait_client_identity(&updates);
    let project = CreateProjectInput {
        project_id: PROJECT_ID.to_string(),
        title: PROJECT_TITLE.to_string(),
        workspace_root: workspace.to_string_lossy().into_owned(),
        create_folder: true,
    };
    let thread = CreateThreadInput {
        thread_id: Some(THREAD_ID.to_string()),
        project_id: PROJECT_ID.to_string(),
        title: title.to_string(),
        provider_id: PROVIDER_ID.to_string(),
        model: DEFAULT_MODEL.to_string(),
        permission_mode: PermissionMode::Unrestricted,
        work_style: WorkStyle::NormalWork,
        first_message: message.map(|(id, text)| CreateThreadMessage {
            message_id: Some(id.to_string()),
            text: text.to_string(),
        }),
    };
    run_future(client.create_project(cmd_project, project), "project").expect("create project");
    run_future(client.create_thread(cmd_thread, thread), "thread").expect("create thread");
    client.shutdown().expect("shutdown helper client");
    identity
}

pub fn make_draft(draft_id: &str, env_id: &str, project_id: &str, text: &str) -> Draft {
    Draft {
        draft_id: draft_id.to_string(),
        environment_id: env_id.to_string(),
        project_id: project_id.to_string(),
        created_at_ms: DRAFT_CREATED_AT_MS,
        text: text.to_string(),
        configured_provider: None,
        model: None,
        permission_mode: None,
        promotion_target: None,
        first_message_id: None,
        promotion_started_this_run: false,
    }
}

pub fn insert_unsent(texts: &mut SavedThreadTexts, env_id: &str, text: &str) {
    texts
        .environments
        .entry(env_id.to_string())
        .or_default()
        .insert(
            THREAD_ID.to_string(),
            vec![ThreadTextEntry {
                text: text.to_string(),
                message_id: None,
                notice_offered: false,
                sent_this_run: false,
            }],
        );
}
