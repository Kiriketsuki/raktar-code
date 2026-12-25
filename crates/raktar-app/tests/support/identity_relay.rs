//! Real-server and two-address TCP-relay helpers for `LocalConnectionShell` identity switches.

use std::fs;
use std::future::Future;
use std::io::{self, BufReader};
use std::net::{IpAddr, Ipv4Addr, Shutdown, TcpListener, TcpStream};
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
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
const BIND_WAIT_LIMIT: Duration = Duration::from_secs(5);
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
            Ok(ServerReport::Readiness(_)) => return,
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

struct PortRelay {
    port: u16,
    stopped: Arc<AtomicBool>,
    sockets: Arc<Mutex<Vec<TcpStream>>>,
}

impl PortRelay {
    fn start_on_port(listen_port: u16, target_port: u16) -> Self {
        let listener = bind_port_with_retry(listen_port);
        listener.set_nonblocking(true).expect("relay nonblocking");
        let stopped = Arc::new(AtomicBool::new(false));
        let sockets = Arc::new(Mutex::new(Vec::new()));
        let accept_stop = Arc::clone(&stopped);
        let accept_sockets = Arc::clone(&sockets);
        thread::spawn(move || {
            relay_accept_loop(listener, target_port, accept_stop, accept_sockets)
        });
        Self {
            port: listen_port,
            stopped,
            sockets,
        }
    }

    fn close_active_sockets(&self) {
        close_all_sockets(&self.sockets);
    }
}

impl Drop for PortRelay {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::SeqCst);
        close_all_sockets(&self.sockets);
    }
}

fn bind_port_with_retry(port: u16) -> TcpListener {
    let deadline = Instant::now() + BIND_WAIT_LIMIT;
    loop {
        match TcpListener::bind((Ipv4Addr::LOCALHOST, port)) {
            Ok(listener) => return listener,
            Err(error) if Instant::now() < deadline => {
                let _ = error;
                thread::sleep(EXIT_POLL_STEP);
            }
            Err(error) => panic!("bind relay port {port} failed: {error}"),
        }
    }
}

fn relay_accept_loop(
    listener: TcpListener,
    target_port: u16,
    stopped: Arc<AtomicBool>,
    sockets: Arc<Mutex<Vec<TcpStream>>>,
) {
    while !stopped.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((client, _)) => spawn_relay_pair(client, target_port, Arc::clone(&sockets)),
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

/// Two-address launcher relay that switches servers via a real restart and new readiness report.
pub struct SwitchRelay {
    signal_dir: PathBuf,
    first: Option<PortRelay>,
    second: Option<PortRelay>,
}

impl SwitchRelay {
    pub fn bind_first(signal_dir: &Path, target_a: u16) -> Self {
        let port_1 = wait_launch_port(&signal_dir.join("launch1.json"), "launch 1");
        let first = PortRelay::start_on_port(port_1, target_a);
        touch_file(&signal_dir.join("ready1"));
        Self {
            signal_dir: signal_dir.to_path_buf(),
            first: Some(first),
            second: None,
        }
    }

    pub fn switch_to(&mut self, target_b: u16) {
        let port_1 = self.first.as_ref().map(|relay| relay.port);
        if let Some(relay) = self.first.as_ref() {
            relay.close_active_sockets();
        }
        // Keep port_1 bound until launch 2 picks its port so the launcher chooses a new address.
        touch_file(&self.signal_dir.join("exit1"));
        let port_2 = wait_launch_port(&self.signal_dir.join("launch2.json"), "launch 2");
        assert_ne!(
            Some(port_2),
            port_1,
            "second server launch must pick a distinct local port"
        );
        self.second = Some(PortRelay::start_on_port(port_2, target_b));
        self.first = None;
        touch_file(&self.signal_dir.join("ready2"));
    }
}

impl Drop for SwitchRelay {
    fn drop(&mut self) {
        let _ = fs::write(self.signal_dir.join("ready1"), b"1");
        let _ = fs::write(self.signal_dir.join("exit1"), b"1");
        let _ = fs::write(self.signal_dir.join("ready2"), b"1");
        self.first = None;
        self.second = None;
    }
}

fn touch_file(path: &Path) {
    fs::write(path, b"1").expect("write signal file");
}

fn wait_launch_port(path: &Path, label: &str) -> u16 {
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        if let Ok(text) = fs::read_to_string(path)
            && let Ok(value) = serde_json::from_str::<serde_json::Value>(text.trim())
            && let Some(port) = value.get("port").and_then(serde_json::Value::as_u64)
            && let Ok(port) = u16::try_from(port)
        {
            return port;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {label}");
        thread::sleep(POLL_STEP);
    }
}

#[cfg(windows)]
fn write_probe_script(home: &Path) -> PathBuf {
    let path = home.join("probe.cmd");
    let sig = home.to_string_lossy();
    let script = format!(
        "@echo off\r\n\
         setlocal EnableDelayedExpansion\r\n\
         set \"SIG={sig}\"\r\n\
         set /p \"line=\"\r\n\
         if exist \"%SIG%\\launch1.json\" goto second\r\n\
         >\"%SIG%\\launch1.tmp\" echo !line!\r\n\
         move /y \"%SIG%\\launch1.tmp\" \"%SIG%\\launch1.json\" >nul\r\n\
         :wait_r1\r\n\
         if not exist \"%SIG%\\ready1\" (\r\n\
           ping -n 2 127.0.0.1 >nul\r\n\
           goto wait_r1\r\n\
         )\r\n\
         echo {{\"protocol_version\":1,\"state\":\"ready\"}}\r\n\
         :wait_e1\r\n\
         if not exist \"%SIG%\\exit1\" (\r\n\
           ping -n 2 127.0.0.1 >nul\r\n\
           goto wait_e1\r\n\
         )\r\n\
         exit /b 1\r\n\
         :second\r\n\
         >\"%SIG%\\launch2.tmp\" echo !line!\r\n\
         move /y \"%SIG%\\launch2.tmp\" \"%SIG%\\launch2.json\" >nul\r\n\
         :wait_r2\r\n\
         if not exist \"%SIG%\\ready2\" (\r\n\
           ping -n 2 127.0.0.1 >nul\r\n\
           goto wait_r2\r\n\
         )\r\n\
         echo {{\"protocol_version\":1,\"state\":\"ready\"}}\r\n\
         set /p \"_=\"\r\n\
         exit /b 0\r\n"
    );
    fs::write(&path, script).expect("write probe script");
    path
}

#[cfg(unix)]
fn write_probe_script(home: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;

    let path = home.join("probe.sh");
    let sig = home.to_string_lossy();
    let script = format!(
        "#!/bin/sh\n\
         SIG='{sig}'\n\
         IFS= read -r line\n\
         if [ ! -f \"$SIG/launch1.json\" ]; then\n\
           printf '%s\\n' \"$line\" > \"$SIG/launch1.tmp\"\n\
           mv \"$SIG/launch1.tmp\" \"$SIG/launch1.json\"\n\
           while [ ! -f \"$SIG/ready1\" ]; do sleep 0.02; done\n\
           printf '{{\"protocol_version\":1,\"state\":\"ready\"}}\\n'\n\
           while [ ! -f \"$SIG/exit1\" ]; do sleep 0.02; done\n\
           exit 1\n\
         else\n\
           printf '%s\\n' \"$line\" > \"$SIG/launch2.tmp\"\n\
           mv \"$SIG/launch2.tmp\" \"$SIG/launch2.json\"\n\
           while [ ! -f \"$SIG/ready2\" ]; do sleep 0.02; done\n\
           printf '{{\"protocol_version\":1,\"state\":\"ready\"}}\\n'\n\
           IFS= read -r _\n\
           exit 0\n\
         fi\n"
    );
    fs::write(&path, script).expect("write probe script");
    let mut perms = fs::metadata(&path).expect("probe metadata").permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&path, perms).expect("probe chmod");
    path
}

pub fn create_switch_launcher(home: &Path) -> LocalServerLauncher {
    let config = LauncherConfig::new(home.to_path_buf());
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
