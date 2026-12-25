mod support;

use std::io::{self, BufReader, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Shutdown, TcpListener, TcpStream};
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime};

use gpui::{
    AnyWindowHandle, Bounds, Modifiers, Pixels, TestAppContext, VisualTestContext, point, px,
};
use raktar_app::launcher::{LauncherConfig, LocalServerLauncher};
use raktar_app::main_window::{install_quit_observer, open_main_window, reopen_main_window};
use raktar_app::route_view::Route;
use raktar_app::server_binary::find_server_binary;
use raktar_app::shell_connection::LocalConnectionShell;
use raktar_app::shell_runner::ShellHandle;
use raktar_app::startup_secret::{StartupSecret, current_window_number};
use raktar_app::supervision::CRASH_BACKOFF_START;
use raktar_app::texts;
use raktar_client::{CatalogPhase, ConnectionState};
use raktar_launch::{
    LaunchMessage, ServerReport, read_server_report, write_launch_message, write_stop_request,
};
use raktar_wire::{
    CONNECTION_PASS, Envelope, EnvelopeKind, ErrorPayload, ErrorTag, encode_http_reply,
};
use support::composer::{TempDir, with_main_view};

const WAIT_LIMIT: Duration = Duration::from_secs(60);
const STOP_WAIT_LIMIT: Duration = Duration::from_secs(5);
const POLL_STEP: Duration = Duration::from_millis(25);
const EXIT_POLL_STEP: Duration = Duration::from_millis(10);
const QUIET: Duration = Duration::from_millis(400);
const ACCEPT_POLL: Duration = Duration::from_millis(25);
const PEEK_LIMIT: usize = 4096;
const PEEK_RETRIES: usize = 100;
const PEEK_STEP: Duration = Duration::from_millis(5);
const READ_CHUNK: usize = 4096;
const HEAD_END: &[u8; 4] = b"\r\n\r\n";
const SOCKET_PATH: &str = "/v1/socket";
const CARD_PATH: &str = "/v1/environment/card";
const SESSION_START_PATH: &str = "/v1/session/start";
const SESSION_PASS_PATH: &str = "/v1/session/pass";
const SOCKET_EVENT: &str = "socket";
const SESSION_PASS_ID: &str = "session-pass";
const UNAUTHENTICATED_MESSAGE: &str = "the session token is not valid";
const MODE_FORWARD: u8 = 0;
const MODE_FAIL_PASS_401: u8 = 1;
const EXAMPLE_EXE_STEM: &str = "launcher_probe_server";
const READY_NAME: &str = "proxy-ready";
const EXIT_AFTER_READY_NAME: &str = "probe-exit-after-ready";
const STANDING_NOTICE_ID: &str = "standing-notice";
const STANDING_RETRY_ID: &str = "standing-notice-retry";
const WINDOW_WIDTH: i32 = 1100;
const WINDOW_HEIGHT: i32 = 700;
const ROUTE_POLL_ROUNDS: usize = 4;
const CONNECTION_HEADER_PREFIX: &str = "connection:";
const CONTENT_LENGTH_PREFIX: &str = "content-length:";
const CONNECTION_CLOSE_LINE: &str = "Connection: close";
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

static TEST_LOCK: Mutex<()> = Mutex::new(());

fn lock_unpoison<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poison| poison.into_inner())
}

fn free_port() -> u16 {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind loopback");
    listener.local_addr().expect("local addr").port()
}

fn helper_binary() -> PathBuf {
    let server = find_server_binary().expect("find real server binary");
    let profile = server.parent().expect("server profile folder");
    let name = format!("{EXAMPLE_EXE_STEM}{}", std::env::consts::EXE_SUFFIX);
    let helper = profile.join("examples").join(name);
    assert!(helper.is_file(), "missing helper at {}", helper.display());
    helper
}

struct RealServer {
    child: Option<Child>,
    stdin: Option<ChildStdin>,
}

impl RealServer {
    fn start(home: &Path, port: u16, secret: &StartupSecret) -> Self {
        let mut command = Command::new(find_server_binary().expect("find server binary"));
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        command.creation_flags(CREATE_NO_WINDOW);
        let mut child = command.spawn().expect("spawn real server");
        let mut stdin = child.stdin.take().expect("server stdin");
        let stdout = child.stdout.take().expect("server stdout");
        let window = current_window_number(SystemTime::now()).expect("startup window");
        let message = LaunchMessage {
            home_path: std::path::absolute(home).expect("abs home"),
            bind_host: IpAddr::V4(Ipv4Addr::LOCALHOST),
            port,
            startup_secret: secret.as_str().into(),
            startup_token: secret.startup_token(window).expect("startup token"),
        };
        write_launch_message(&mut stdin, &message).expect("write launch");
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
        assert!(matches!(child.try_wait(), Ok(None)));
        Self {
            child: Some(child),
            stdin: Some(stdin),
        }
    }
}

impl Drop for RealServer {
    fn drop(&mut self) {
        if let Some(mut stdin) = self.stdin.take() {
            let _ = write_stop_request(&mut stdin);
        }
        let Some(mut child) = self.child.take() else {
            return;
        };
        if !wait_child_exit(&mut child, STOP_WAIT_LIMIT) {
            let _ = child.kill();
            let _ = wait_child_exit(&mut child, STOP_WAIT_LIMIT);
        }
    }
}

fn wait_server_ready(reports: &Receiver<ServerReport>) {
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        match reports.recv_timeout(POLL_STEP) {
            Ok(ServerReport::Readiness(_)) => return,
            Ok(_) => {}
            Err(RecvTimeoutError::Timeout) => assert!(Instant::now() < deadline, "not ready"),
            Err(RecvTimeoutError::Disconnected) => panic!("server closed before ready"),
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

struct ProxyShared {
    real_port: u16,
    mode: AtomicU8,
    stop: AtomicBool,
    cards: AtomicUsize,
    sessions: AtomicUsize,
    passes: AtomicUsize,
    sockets: AtomicUsize,
    active_sockets: Mutex<Vec<(TcpStream, TcpStream)>>,
    request_tx: Mutex<Sender<String>>,
    socket_closed_tx: Mutex<Sender<usize>>,
}

struct LoopbackProxy {
    port: u16,
    shared: Arc<ProxyShared>,
    request_rx: Receiver<String>,
    socket_closed_rx: Receiver<usize>,
    accept_thread: Option<JoinHandle<()>>,
}

impl LoopbackProxy {
    fn start(real_port: u16) -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind proxy");
        listener.set_nonblocking(true).expect("nonblocking proxy");
        let port = listener.local_addr().expect("proxy addr").port();
        let (request_tx, request_rx) = mpsc::channel();
        let (socket_closed_tx, socket_closed_rx) = mpsc::channel();
        let shared = Arc::new(ProxyShared {
            real_port,
            mode: AtomicU8::new(MODE_FORWARD),
            stop: AtomicBool::new(false),
            cards: AtomicUsize::new(0),
            sessions: AtomicUsize::new(0),
            passes: AtomicUsize::new(0),
            sockets: AtomicUsize::new(0),
            active_sockets: Mutex::new(Vec::new()),
            request_tx: Mutex::new(request_tx),
            socket_closed_tx: Mutex::new(socket_closed_tx),
        });
        let worker = Arc::clone(&shared);
        let accept_thread = thread::spawn(move || accept_loop(listener, worker));
        Self {
            port,
            shared,
            request_rx,
            socket_closed_rx,
            accept_thread: Some(accept_thread),
        }
    }

    fn port(&self) -> u16 {
        self.port
    }
    fn cards(&self) -> usize {
        self.shared.cards.load(Ordering::SeqCst)
    }
    fn sessions(&self) -> usize {
        self.shared.sessions.load(Ordering::SeqCst)
    }
    fn passes(&self) -> usize {
        self.shared.passes.load(Ordering::SeqCst)
    }
    fn sockets(&self) -> usize {
        self.shared.sockets.load(Ordering::SeqCst)
    }
    fn set_mode(&self, mode: u8) {
        self.shared.mode.store(mode, Ordering::SeqCst);
    }

    fn drop_active_sockets(&self) {
        let pairs = std::mem::take(&mut *lock_unpoison(&self.shared.active_sockets));
        for (client, upstream) in pairs {
            let _ = client.shutdown(Shutdown::Both);
            let _ = upstream.shutdown(Shutdown::Both);
        }
    }

    fn drain_requests(&self) {
        while self.request_rx.try_recv().is_ok() {}
    }

    fn expect_quiet(&self, duration: Duration) {
        let result = self.request_rx.recv_timeout(duration);
        assert!(
            matches!(result, Err(RecvTimeoutError::Timeout)),
            "unexpected proxy request: {result:?}"
        );
    }

    fn wait_socket_closed(&self, expected: usize) {
        let deadline = Instant::now() + WAIT_LIMIT;
        loop {
            match self.socket_closed_rx.recv_timeout(POLL_STEP) {
                Ok(index) if index == expected => return,
                Ok(_) => {}
                Err(RecvTimeoutError::Timeout) => {
                    assert!(Instant::now() < deadline, "socket {expected} stayed open");
                }
                Err(RecvTimeoutError::Disconnected) => panic!("socket close channel ended"),
            }
        }
    }
}

impl Drop for LoopbackProxy {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        self.drop_active_sockets();
        let _ = TcpStream::connect((Ipv4Addr::LOCALHOST, self.port));
        if let Some(handle) = self.accept_thread.take() {
            let _ = handle.join();
        }
    }
}

fn accept_loop(listener: TcpListener, shared: Arc<ProxyShared>) {
    while !shared.stop.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((stream, _)) if stream.set_nonblocking(false).is_ok() => {
                let conn_shared = Arc::clone(&shared);
                thread::spawn(move || handle_connection(stream, conn_shared));
            }
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => thread::sleep(ACCEPT_POLL),
            Err(_) => break,
        }
    }
}

fn handle_connection(stream: TcpStream, shared: Arc<ProxyShared>) {
    let preview = peek_first_line(&stream);
    if preview.is_empty() {
        return;
    }
    if is_socket_request(&preview) {
        handle_socket(stream, shared);
    } else {
        handle_http(stream, shared);
    }
}

fn peek_first_line(stream: &TcpStream) -> String {
    let mut peek_buf = [0_u8; PEEK_LIMIT];
    for _ in 0..PEEK_RETRIES {
        let Ok(read) = stream.peek(&mut peek_buf) else {
            return String::new();
        };
        if read == 0 {
            return String::new();
        }
        if let Some(end) = peek_buf[..read].windows(2).position(|pair| pair == b"\r\n") {
            return String::from_utf8_lossy(&peek_buf[..end]).into_owned();
        }
        thread::sleep(PEEK_STEP);
    }
    String::new()
}

fn is_socket_request(preview: &str) -> bool {
    let Some(line) = preview.lines().next() else {
        return false;
    };
    let mut parts = line.split_whitespace();
    parts.next() == Some("GET") && parts.next().map(request_path) == Some(SOCKET_PATH)
}

fn request_path(target: &str) -> &str {
    target.split('?').next().unwrap_or(target)
}

fn record_request(shared: &ProxyShared, event: &str) {
    let _ = lock_unpoison(&shared.request_tx).send(event.to_string());
}

fn handle_socket(mut client: TcpStream, shared: Arc<ProxyShared>) {
    let index = shared.sockets.fetch_add(1, Ordering::SeqCst) + 1;
    record_request(&shared, SOCKET_EVENT);
    let Ok(mut upstream) = TcpStream::connect((Ipv4Addr::LOCALHOST, shared.real_port)) else {
        return;
    };
    if let (Ok(c_keep), Ok(u_keep)) = (client.try_clone(), upstream.try_clone()) {
        lock_unpoison(&shared.active_sockets).push((c_keep, u_keep));
    }
    if let (Ok(mut c_write), Ok(mut u_read)) = (client.try_clone(), upstream.try_clone()) {
        thread::spawn(move || {
            let _ = io::copy(&mut u_read, &mut c_write);
            let _ = c_write.shutdown(Shutdown::Both);
        });
    }
    let _ = io::copy(&mut client, &mut upstream);
    let _ = upstream.shutdown(Shutdown::Both);
    let _ = lock_unpoison(&shared.socket_closed_tx).send(index);
}

struct HttpRequest {
    path: String,
    head: String,
    body: Vec<u8>,
}

fn read_http_request(stream: &mut TcpStream) -> io::Result<Option<HttpRequest>> {
    let mut buffer = Vec::new();
    let mut chunk = [0_u8; READ_CHUNK];
    let head_end = loop {
        let count = stream.read(&mut chunk)?;
        if count == 0 {
            return Ok(None);
        }
        buffer.extend_from_slice(&chunk[..count]);
        if let Some(pos) = buffer
            .windows(HEAD_END.len())
            .position(|part| part == HEAD_END)
        {
            break pos;
        }
    };
    let head = String::from_utf8_lossy(&buffer[..head_end]).into_owned();
    let content_length = head
        .split("\r\n")
        .skip(1)
        .find_map(|line| {
            line.to_ascii_lowercase()
                .strip_prefix(CONTENT_LENGTH_PREFIX)
                .and_then(|value| value.trim().parse::<usize>().ok())
        })
        .unwrap_or(0);
    let mut body = buffer[head_end + HEAD_END.len()..].to_vec();
    while body.len() < content_length {
        let count = stream.read(&mut chunk)?;
        if count == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..count]);
    }
    let target = head
        .split("\r\n")
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .unwrap_or("");
    Ok(Some(HttpRequest {
        path: request_path(target).to_string(),
        head,
        body,
    }))
}

// Force Connection: close so HTTP keep-alive never hides later requests.
fn rewrite_head_close(head: &str) -> String {
    let mut lines: Vec<&str> = head
        .split("\r\n")
        .enumerate()
        .filter(|(i, line)| {
            *i == 0
                || !line
                    .to_ascii_lowercase()
                    .starts_with(CONNECTION_HEADER_PREFIX)
        })
        .map(|(_, line)| line)
        .collect();
    lines.push(CONNECTION_CLOSE_LINE);
    format!("{}\r\n\r\n", lines.join("\r\n"))
}

fn handle_http(mut client: TcpStream, shared: Arc<ProxyShared>) {
    let Ok(Some(request)) = read_http_request(&mut client) else {
        return;
    };
    match request.path.as_str() {
        CARD_PATH => {
            shared.cards.fetch_add(1, Ordering::SeqCst);
        }
        SESSION_START_PATH => {
            shared.sessions.fetch_add(1, Ordering::SeqCst);
        }
        SESSION_PASS_PATH => {
            shared.passes.fetch_add(1, Ordering::SeqCst);
        }
        _ => {}
    }
    record_request(&shared, &request.path);
    if shared.mode.load(Ordering::SeqCst) == MODE_FAIL_PASS_401 && request.path == SESSION_PASS_PATH
    {
        write_pass_401(&mut client);
        return;
    }
    forward_http(&mut client, &request, shared.real_port);
}

fn write_pass_401(client: &mut TcpStream) {
    let payload = ErrorPayload::new(ErrorTag::Unauthenticated, UNAUTHENTICATED_MESSAGE);
    let value = serde_json::to_value(payload).expect("encode error payload");
    let envelope = Envelope::new(
        EnvelopeKind::Error,
        Some(SESSION_PASS_ID.to_string()),
        CONNECTION_PASS,
        value,
    )
    .expect("build error envelope");
    let body = encode_http_reply(&envelope).expect("encode error reply");
    let head = format!(
        "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = client.write_all(head.as_bytes());
    let _ = client.write_all(&body);
    let _ = client.flush();
}

fn forward_http(client: &mut TcpStream, request: &HttpRequest, real_port: u16) {
    let Ok(mut upstream) = TcpStream::connect((Ipv4Addr::LOCALHOST, real_port)) else {
        return;
    };
    let head = rewrite_head_close(&request.head);
    if upstream.write_all(head.as_bytes()).is_err() || upstream.write_all(&request.body).is_err() {
        return;
    }
    let _ = upstream.flush();
    let mut response = Vec::new();
    let _ = upstream.read_to_end(&mut response);
    let _ = client.write_all(&response);
    let _ = client.flush();
}

fn click_bounds(visual: &mut VisualTestContext, bounds: Bounds<Pixels>) {
    let x = bounds.origin.x.as_f32() + bounds.size.width.as_f32() / 2.0;
    let y = bounds.origin.y.as_f32() + bounds.size.height.as_f32() / 2.0;
    visual.simulate_click(point(px(x), px(y)), Modifiers::none());
    support::draw(visual);
}

fn poll_rounds(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    started: Instant,
    rounds: usize,
) {
    for _ in 0..rounds {
        with_main_view(visual, window, |view, _, cx| {
            view.poll_at(started.elapsed(), cx);
        });
        support::draw(visual);
        thread::sleep(POLL_STEP);
    }
}

fn poll_until(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    started: Instant,
    label: &str,
    mut done: impl FnMut(&mut VisualTestContext, AnyWindowHandle) -> bool,
) {
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        with_main_view(visual, window, |view, _, cx| {
            view.poll_at(started.elapsed(), cx);
        });
        support::draw(visual);
        if done(visual, window) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {label}");
        thread::sleep(POLL_STEP);
    }
}

fn is_live_and_connected(visual: &mut VisualTestContext, window: AnyWindowHandle) -> bool {
    let live = with_main_view(visual, window, |view, _, _| {
        view.route_view().catalog().phase == CatalogPhase::Live
    });
    if !live || visual.debug_bounds(STANDING_NOTICE_ID).is_some() {
        return false;
    }
    let tree = support::a11y_tree(visual);
    !tree.contains(texts::connection_state_text(ConnectionState::Failed))
        && !tree.contains(texts::connection_state_text(ConnectionState::Reconnecting))
}

struct ShellRig {
    _server_home: TempDir,
    launcher_home: TempDir,
    proxy: LoopbackProxy,
    _server: RealServer,
    shell: LocalConnectionShell,
}

fn setup_shell(label: &str, launcher_name: &str) -> ShellRig {
    let server_home = TempDir::new(&format!("{label}-srv"));
    let launcher_home = TempDir::new(launcher_name);
    let real_port = free_port();
    let proxy = LoopbackProxy::start(real_port);
    let mut config = LauncherConfig::new(launcher_home.path().to_path_buf());
    config.configured_port = Some(proxy.port());
    let launcher = LocalServerLauncher::with_binary(config, helper_binary()).expect("launcher");
    let secret = launcher.startup_secret();
    let server = RealServer::start(server_home.path(), real_port, &secret);
    let mut shell = LocalConnectionShell::new(launcher);
    shell.start(Duration::ZERO).expect("start shell");
    ShellRig {
        _server_home: server_home,
        launcher_home,
        proxy,
        _server: server,
        shell,
    }
}

struct AppRig {
    _guard: MutexGuard<'static, ()>,
    _server_home: TempDir,
    _launcher_home: TempDir,
    proxy: LoopbackProxy,
    _server: RealServer,
    window: AnyWindowHandle,
    visual: VisualTestContext,
    started: Instant,
}

fn start_app_with_proxy(cx: &mut TestAppContext, label: &str) -> AppRig {
    let guard = lock_unpoison(&TEST_LOCK);
    let rig = setup_shell(label, READY_NAME);
    let started = Instant::now();
    let handle = ShellHandle::spawn(rig.shell, started).expect("spawn shell");
    support::install_shell_runtime(
        cx,
        rig.launcher_home.path(),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        handle,
    );
    cx.update(install_quit_observer);
    cx.update(open_main_window);
    cx.run_until_parked();
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    with_main_view(&mut visual, window, |view, _, cx| {
        view.welcome_start_without_agent(cx);
    });
    support::draw(&mut visual);
    AppRig {
        _guard: guard,
        _server_home: rig._server_home,
        _launcher_home: rig.launcher_home,
        proxy: rig.proxy,
        _server: rig._server,
        window,
        visual,
        started,
    }
}

fn wait_shell(
    shell: &mut LocalConnectionShell,
    now: &mut Duration,
    label: &str,
    mut ready: impl FnMut(&mut LocalConnectionShell, &mut Duration) -> bool,
) {
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        shell.step(*now).expect("step shell");
        if ready(shell, now) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {label}");
        thread::sleep(POLL_STEP);
    }
}

fn wait_shell_connected(
    shell: &mut LocalConnectionShell,
    now: &mut Duration,
    proxy: &LoopbackProxy,
    min_sockets: usize,
    label: &str,
) {
    wait_shell(shell, now, label, |s, t| {
        if s.launcher().readiness_report().is_some()
            && s.view().state == ConnectionState::Connected
            && proxy.sockets() >= min_sockets
        {
            return true;
        }
        // Advance past crash backoff only if a slow host restarted early.
        if s.take_process_ended() {
            *t += CRASH_BACKOFF_START;
        }
        false
    });
}

#[gpui::test]
fn a1_b1_app_opens_one_local_connection_and_keeps_it_for_the_run(cx: &mut TestAppContext) {
    let mut rig = start_app_with_proxy(cx, "a1-b1");
    poll_until(
        &mut rig.visual,
        rig.window,
        rig.started,
        "initial live connection",
        is_live_and_connected,
    );
    assert_eq!(rig.proxy.sessions(), 1);
    assert_eq!(rig.proxy.sockets(), 1);
    assert!(rig.proxy.cards() >= 1);
    assert!(rig.proxy.passes() >= 1);
    with_main_view(&mut rig.visual, rig.window, |view, window, cx| {
        view.open_route(Route::Unknown, window, cx);
    });
    poll_rounds(&mut rig.visual, rig.window, rig.started, ROUTE_POLL_ROUNDS);
    with_main_view(&mut rig.visual, rig.window, |view, window, cx| {
        view.open_route(Route::Home, window, cx);
    });
    poll_rounds(&mut rig.visual, rig.window, rig.started, ROUTE_POLL_ROUNDS);
    rig.visual.update(|window, _| window.remove_window());
    drop(rig.visual);
    cx.run_until_parked();
    assert!(cx.windows().is_empty());
    cx.update(reopen_main_window);
    cx.run_until_parked();
    let next_window = cx.windows()[0];
    let mut next_visual = VisualTestContext::from_window(next_window, cx);
    with_main_view(&mut next_visual, next_window, |view, _, cx| {
        view.welcome_start_without_agent(cx);
    });
    support::draw(&mut next_visual);
    poll_until(
        &mut next_visual,
        next_window,
        rig.started,
        "reopened live connection",
        is_live_and_connected,
    );
    assert_eq!(rig.proxy.sessions(), 1);
    assert_eq!(rig.proxy.sockets(), 1);
    cx.update(|app| app.shutdown());
    rig.proxy.wait_socket_closed(1);
}

#[gpui::test]
fn a3_b7_banner_retry_control_reaches_shell_and_client_for_new_attempt(cx: &mut TestAppContext) {
    let mut rig = start_app_with_proxy(cx, "a3-b7");
    poll_until(
        &mut rig.visual,
        rig.window,
        rig.started,
        "initial live connection",
        is_live_and_connected,
    );
    assert_eq!(rig.proxy.sessions(), 1);
    assert_eq!(rig.proxy.sockets(), 1);
    rig.proxy.set_mode(MODE_FAIL_PASS_401);
    rig.proxy.drop_active_sockets();
    poll_until(
        &mut rig.visual,
        rig.window,
        rig.started,
        "failed banner with retry",
        |visual, _| {
            visual.debug_bounds(STANDING_NOTICE_ID).is_some()
                && visual.debug_bounds(STANDING_RETRY_ID).is_some()
                && support::a11y_tree(visual)
                    .contains(texts::connection_state_text(ConnectionState::Failed))
        },
    );
    assert!(support::a11y_tree(&mut rig.visual).contains(texts::RETRY_ARIA_LABEL));
    rig.proxy.drain_requests();
    rig.proxy.expect_quiet(QUIET);
    rig.proxy.set_mode(MODE_FORWARD);
    let retry_bounds = rig
        .visual
        .debug_bounds(STANDING_RETRY_ID)
        .expect("retry bounds");
    click_bounds(&mut rig.visual, retry_bounds);
    let proxy = &rig.proxy;
    poll_until(
        &mut rig.visual,
        rig.window,
        rig.started,
        "banner cleared after retry",
        |visual, window| {
            is_live_and_connected(visual, window) && proxy.sockets() == 2 && proxy.sessions() == 2
        },
    );
    cx.update(|app| app.shutdown());
}

#[test]
fn a52_b164_b165_server_process_end_turns_readiness_off_for_client() {
    let _guard = lock_unpoison(&TEST_LOCK);
    let mut rig = setup_shell("a52", EXIT_AFTER_READY_NAME);
    let mut now = Duration::ZERO;
    wait_shell_connected(&mut rig.shell, &mut now, &rig.proxy, 1, "connected");
    let connected_socket = rig.proxy.sockets();
    wait_shell(&mut rig.shell, &mut now, "process end", |s, _| {
        s.take_process_ended()
    });
    assert!(rig.shell.launcher().readiness_report().is_none());
    rig.proxy.wait_socket_closed(connected_socket);
    wait_shell(&mut rig.shell, &mut now, "reconnecting", |s, _| {
        s.view().state == ConnectionState::Reconnecting
    });
    rig.proxy.drain_requests();
    rig.proxy.expect_quiet(QUIET);
    rig.shell.retry().expect("retry while not ready");
    rig.shell.step(now).expect("step after retry");
    rig.proxy.expect_quiet(QUIET);
    assert_eq!(rig.shell.view().state, ConnectionState::Reconnecting);
    now += CRASH_BACKOFF_START;
    wait_shell_connected(
        &mut rig.shell,
        &mut now,
        &rig.proxy,
        connected_socket + 1,
        "reconnected",
    );
    rig.shell.quit(now + POLL_STEP).expect("quit shell");
}
