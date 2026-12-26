//! Shared scripted server and real server helpers for client integration tests.
#![allow(dead_code)]

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use raktar_client::{
    ConnectionClient, ConnectionConfig, ConnectionState, ConnectionUpdate, EnvironmentStreamEvent,
    KeepAliveTiming, ProviderRecord, ProviderStatus,
};
use raktar_launch::{STARTUP_WINDOW_SECONDS, derive_startup_token};
use raktar_wire::{
    CONNECTION_PASS, ENVIRONMENT_CARD_REQUEST, Envelope, EnvelopeKind, EnvironmentPart,
    SESSION_START, StartupToken, decode_http, decode_socket, encode_http, encode_socket,
};
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;

pub const HOST: &str = "127.0.0.1";
pub const WAIT: Duration = Duration::from_secs(10);
pub const SESSION_TEXT: &str = "session-one";
pub const PASS_TEXT: &str = "pass-one";
pub const TIMESTAMP_TEXT: &str = "2026-12-22T00:00:00Z";
pub const CARD_IDENTITY: &str = "env-1";

pub type TestWebSocket = tokio_tungstenite::tungstenite::WebSocket<TcpStream>;

pub fn spawn_scripted<F>(handler: F) -> String
where
    F: Fn(TcpStream) + Send + Sync + 'static,
{
    let listener = TcpListener::bind((HOST, 0)).expect("bind scripted server");
    let port = listener.local_addr().expect("local addr").port();
    let handler = Arc::new(handler);
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { break };
            let handler = Arc::clone(&handler);
            thread::spawn(move || handler(stream));
        }
    });
    format!("http://{HOST}:{port}")
}

pub fn peek_request_line(stream: &TcpStream) -> String {
    let mut buffer = [0_u8; 4096];
    for _ in 0..100 {
        let length = stream.peek(&mut buffer).unwrap_or(0);
        if let Some(end) = buffer[..length].windows(2).position(|pair| pair == b"\r\n") {
            return String::from_utf8_lossy(&buffer[..end]).to_string();
        }
        thread::sleep(Duration::from_millis(5));
    }
    String::new()
}

pub fn read_http_request(stream: &mut TcpStream) -> Envelope {
    let mut raw = Vec::new();
    let mut buffer = [0_u8; 1024];
    let header_end = loop {
        let length = stream.read(&mut buffer).expect("read request");
        assert!(length > 0, "request ended early");
        raw.extend_from_slice(&buffer[..length]);
        if let Some(end) = raw.windows(4).position(|window| window == b"\r\n\r\n") {
            break end + 4;
        }
    };
    let head = String::from_utf8(raw[..header_end].to_vec()).expect("request head");
    let length = head
        .split("\r\n")
        .filter_map(|line| line.split_once(':'))
        .find(|(name, _)| name.trim().eq_ignore_ascii_case("content-length"))
        .and_then(|(_, value)| value.trim().parse::<usize>().ok())
        .unwrap_or(0);
    while raw.len() < header_end + length {
        let count = stream.read(&mut buffer).expect("read body");
        assert!(count > 0, "request body ended early");
        raw.extend_from_slice(&buffer[..count]);
    }
    decode_http(&raw[header_end..header_end + length]).expect("request envelope")
}

pub fn read_http_head(stream: &mut TcpStream) -> String {
    let mut raw = Vec::new();
    let mut buffer = [0_u8; 1024];
    loop {
        let length = stream.read(&mut buffer).expect("read request");
        assert!(length > 0, "request ended early");
        raw.extend_from_slice(&buffer[..length]);
        if raw.windows(4).any(|window| window == b"\r\n\r\n") {
            return String::from_utf8(raw).expect("request head UTF-8");
        }
    }
}

pub fn write_http(stream: &mut TcpStream, body: &[u8]) {
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes()).expect("write head");
    stream.write_all(body).expect("write body");
    stream.flush().expect("flush response");
}

pub fn reply_for(request: &Envelope, payload: Value) -> Vec<u8> {
    let reply = Envelope::new(
        EnvelopeKind::Reply,
        request.id.clone(),
        request.name.clone(),
        payload,
    )
    .expect("reply envelope");
    encode_http(&reply).expect("encode reply")
}

pub fn answer_http(stream: &mut TcpStream) {
    if answer_environment_card(stream, CARD_IDENTITY) {
        return;
    }
    let request = read_http_request(stream);
    let payload = if request.name == "session-start" {
        json!({
            "session_token": SESSION_TEXT,
            "scopes": ["state-read", "state-operate"],
            "expires_at": TIMESTAMP_TEXT,
        })
    } else {
        json!({"pass": PASS_TEXT, "expires_at": TIMESTAMP_TEXT})
    };
    write_http(stream, &reply_for(&request, payload));
}

pub fn answer_environment_card(stream: &mut TcpStream, identity: &str) -> bool {
    if !peek_request_line(stream).starts_with("GET /v1/environment/card") {
        return false;
    }
    let _head = read_http_head(stream);
    write_card_reply(stream, identity);
    true
}

pub fn write_card_reply(stream: &mut TcpStream, identity: &str) {
    let reply = Envelope::new(
        EnvelopeKind::Reply,
        None,
        ENVIRONMENT_CARD_REQUEST,
        json!({"environment_identity": identity}),
    )
    .expect("card reply");
    let body = encode_http(&reply).expect("encode card reply");
    write_http(stream, &body);
}

pub fn accept_websocket(stream: TcpStream) -> TestWebSocket {
    tokio_tungstenite::tungstenite::accept(stream).expect("accept websocket")
}

pub fn read_envelope(ws: &mut TestWebSocket) -> Envelope {
    loop {
        match ws.read().expect("read socket frame") {
            Message::Text(text) => return decode_socket(text.as_bytes()).expect("decode frame"),
            Message::Close(_) => panic!("socket closed before frame"),
            _ => {}
        }
    }
}

pub fn send_envelope(ws: &mut TestWebSocket, envelope: &Envelope) {
    let bytes = encode_socket(envelope).expect("encode frame");
    ws.send(Message::Text(
        String::from_utf8(bytes).expect("utf8").into(),
    ))
    .expect("send frame");
}

pub fn start_client(base: String) -> (ConnectionClient, Receiver<ConnectionUpdate>) {
    start_client_with_identity(base, None)
}

pub fn start_client_with_identity(
    base: String,
    expected_environment_identity: Option<&str>,
) -> (ConnectionClient, Receiver<ConnectionUpdate>) {
    let config = ConnectionConfig {
        base_url: base.clone(),
        startup_token_source: Box::new(|| Ok(StartupToken::new("startup-token"))),
        keep_alive: KeepAliveTiming::default(),
        expected_environment_identity: expected_environment_identity.map(str::to_string),
    };
    let (client, updates) = ConnectionClient::start(config).expect("start client");
    client.set_server_ready_at(&base).expect("set server ready");
    (client, updates)
}

pub fn start_client_with_startup_token(
    base: String,
    startup_token: StartupToken,
) -> (ConnectionClient, Receiver<ConnectionUpdate>) {
    let config = ConnectionConfig {
        base_url: base.clone(),
        startup_token_source: Box::new(move || Ok(startup_token.clone())),
        keep_alive: KeepAliveTiming::default(),
        expected_environment_identity: None,
    };
    let (client, updates) = ConnectionClient::start(config).expect("start client");
    client.set_server_ready_at(&base).expect("set server ready");
    (client, updates)
}

pub fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("test runtime")
        .block_on(future)
}

pub fn start_real_client(label: &str) -> (RunningServer, ConnectionClient) {
    let (server, base, startup_token) = start_server(label);
    let (client, updates) = start_client_with_startup_token(base, startup_token);
    wait_connected(&updates);
    (server, client)
}

pub fn wait_provider_status(client: &ConnectionClient, expected: ProviderStatus) {
    let mut subscription = client
        .subscribe_environment()
        .expect("subscribe environment");
    let deadline = Instant::now() + WAIT;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(
            !remaining.is_zero(),
            "timed out waiting for provider status"
        );
        let event = block_on(async {
            tokio::time::timeout(remaining, subscription.next())
                .await
                .expect("environment event wait")
                .expect("environment event")
        });
        let records = match event {
            EnvironmentStreamEvent::Snapshot(snapshot) => {
                serde_json::from_value::<Vec<ProviderRecord>>(snapshot.provider_records.clone())
                    .unwrap_or_default()
            }
            EnvironmentStreamEvent::Update(update)
                if update.part == EnvironmentPart::ProviderRecords =>
            {
                serde_json::from_value::<Vec<ProviderRecord>>(update.value).unwrap_or_default()
            }
            EnvironmentStreamEvent::Error(payload) => {
                panic!("environment stream error: {}", payload.message);
            }
            EnvironmentStreamEvent::Closed => panic!("environment stream closed"),
            EnvironmentStreamEvent::Failed(error) => {
                panic!("environment stream failed: {error}");
            }
            _ => continue,
        };
        if records
            .iter()
            .any(|record| record.provider_id == "local-acp" && record.status == expected)
        {
            return;
        }
    }
}

pub fn accept_environment_handshake(ws: &mut TestWebSocket) -> String {
    accept_environment_handshake_for(ws, CARD_IDENTITY)
}

pub fn accept_environment_handshake_for(ws: &mut TestWebSocket, identity: &str) -> String {
    let subscribe = read_envelope(ws);
    assert_eq!(subscribe.kind, EnvelopeKind::Subscribe);
    assert_eq!(subscribe.name, "environment");
    let id = subscribe.id.expect("environment subscription id");
    let snapshot = Envelope::new(
        EnvelopeKind::Snapshot,
        Some(id.clone()),
        "environment",
        json!({
            "environment_profile": {"environment_identity": identity},
            "server_settings": {"display_name": ""},
            "keyboard_bindings": {"effective": [], "problems": []},
            "provider_records": [],
            "local_agent_settings": [],
            "startup_report": null,
        }),
    )
    .expect("environment snapshot");
    send_envelope(ws, &snapshot);
    let unsubscribe = read_envelope(ws);
    assert_eq!(unsubscribe.kind, EnvelopeKind::Unsubscribe);
    assert_eq!(unsubscribe.name, "environment");
    assert_eq!(unsubscribe.id.as_deref(), Some(id.as_str()));
    id
}

pub fn wait_connected(updates: &Receiver<ConnectionUpdate>) {
    wait_state(updates, ConnectionState::Connected);
}

pub fn wait_state(updates: &Receiver<ConnectionUpdate>, target: ConnectionState) {
    let deadline = Instant::now() + WAIT;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(!remaining.is_zero(), "timed out waiting for {target:?}");
        let update = updates.recv_timeout(remaining).expect("connection update");
        if update.state == target {
            return;
        }
    }
}

pub type GatedRetryServer = (
    String,
    Receiver<()>,
    mpsc::Sender<()>,
    Arc<Mutex<Vec<String>>>,
);

/// Server that drops its first card read and holds the second until released.
pub fn spawn_gated_retry_server(
    identity: &'static str,
    token: &'static str,
    pass: &'static str,
) -> GatedRetryServer {
    let hits = Arc::new(AtomicUsize::new(0));
    let (enter_tx, enter_rx) = mpsc::channel();
    let enter_tx = Mutex::new(enter_tx);
    let (gate_tx, gate_rx) = mpsc::channel();
    let gate_rx = Mutex::new(gate_rx);
    let commands = Arc::new(Mutex::new(Vec::new()));
    let logged = Arc::clone(&commands);
    let base = spawn_scripted(move |mut stream| {
        let line = peek_request_line(&stream);
        if line.starts_with("GET /v1/socket") {
            serve_idle_socket(stream, identity);
        } else if line.starts_with("GET /v1/environment/card") {
            if hits.fetch_add(1, Ordering::SeqCst) == 0 {
                return;
            }
            let _ = enter_tx.lock().expect("enter tx").send(());
            let _ = gate_rx.lock().expect("gate rx").recv_timeout(WAIT);
            let _ = read_http_head(&mut stream);
            write_card_reply(&mut stream, identity);
        } else {
            reply_retry_http(&mut stream, token, pass, &logged);
        }
    });
    (base, enter_rx, gate_tx, commands)
}

fn serve_idle_socket(stream: TcpStream, identity: &str) {
    let mut ws = accept_websocket(stream);
    let _ = accept_environment_handshake_for(&mut ws, identity);
    while let Ok(msg) = ws.read() {
        if matches!(msg, Message::Close(_)) {
            break;
        }
    }
}

fn reply_retry_http(stream: &mut TcpStream, token: &str, pass: &str, logged: &Mutex<Vec<String>>) {
    let req = read_http_request(stream);
    let payload = match req.name.as_str() {
        SESSION_START => json!({
            "session_token": token,
            "scopes": ["state-read", "state-operate"],
            "expires_at": TIMESTAMP_TEXT,
        }),
        CONNECTION_PASS => json!({"pass": pass, "expires_at": TIMESTAMP_TEXT}),
        _ => {
            logged.lock().expect("commands").push(req.name.clone());
            json!({})
        }
    };
    write_http(stream, &reply_for(&req, payload));
}

pub fn server_binary() -> PathBuf {
    let name = format!("raktar-server{}", std::env::consts::EXE_SUFFIX);
    if let Some(override_path) = std::env::var_os("RAKTAR_SERVER_BIN") {
        let path = PathBuf::from(override_path);
        if path.is_file() {
            return path;
        }
    }
    let current = std::env::current_exe().expect("current exe");
    for ancestor in current.ancestors().take(8) {
        let candidate = ancestor.join(&name);
        if candidate.is_file() {
            return candidate;
        }
    }
    panic!(
        "could not find {name} above {}. Run `cargo build -p raktar-server --bin raktar-server` first.",
        current.display()
    );
}

pub fn fake_agent_path() -> PathBuf {
    if let Some(override_path) = std::env::var_os("RAKTAR_FAKE_AGENT_BIN") {
        let path = PathBuf::from(override_path);
        if path.is_file() {
            return path;
        }
    }
    let name = format!("raktar-fake-agent{}", std::env::consts::EXE_SUFFIX);
    let current = std::env::current_exe().expect("current exe");
    for ancestor in current.ancestors().take(8) {
        let candidate = ancestor.join(&name);
        if candidate.is_file() {
            return candidate;
        }
    }
    panic!(
        "could not find {name} above {}. Run `cargo build -p raktar-fake-agent` first.",
        current.display()
    );
}

pub struct RunningServer {
    child: Child,
    home: PathBuf,
}

impl RunningServer {
    pub fn home(&self) -> &Path {
        &self.home
    }
}

impl Drop for RunningServer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = fs::remove_dir_all(&self.home);
    }
}

pub fn wait_ready(child: &mut Child) {
    let stdout = child.stdout.take().expect("stdout");
    let (line_tx, line_rx) = mpsc::channel();
    thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            if line_tx.send(line).is_err() {
                break;
            }
        }
    });
    let deadline = Instant::now() + WAIT;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(!remaining.is_zero(), "server readiness timed out");
        let line = line_rx.recv_timeout(remaining).expect("readiness line");
        if let Ok(value) = serde_json::from_str::<Value>(&line)
            && value["state"] == "ready"
        {
            return;
        }
    }
}

pub fn start_server(label: &str) -> (RunningServer, String, StartupToken) {
    start_server_in(label, None)
}

pub fn start_server_in(
    label: &str,
    folder: Option<&Path>,
) -> (RunningServer, String, StartupToken) {
    let home = std::env::temp_dir().join(format!("raktar-streams-{}-{label}", std::process::id()));
    fs::create_dir_all(&home).expect("create temp home");
    let listener = TcpListener::bind((HOST, 0)).expect("free port");
    let port = listener.local_addr().expect("local addr").port();
    drop(listener);
    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock after epoch");
    let window = elapsed.as_secs() / STARTUP_WINDOW_SECONDS;
    let secret = format!("raktar-streams-secret-{label}-0123456789abcdef");
    let token = derive_startup_token(&secret, window).expect("derive token");
    let launch = json!({
        "home_path": home.to_string_lossy(),
        "bind_host": HOST,
        "port": port,
        "startup_secret": secret,
        "startup_token": token,
    });
    let mut command = Command::new(server_binary());
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    if let Some(folder) = folder {
        command.current_dir(folder);
    }
    let mut child = command.spawn().expect("spawn server");
    let stdin = child.stdin.as_mut().expect("stdin");
    writeln!(stdin, "{launch}").expect("write launch");
    stdin.flush().expect("flush launch");
    wait_ready(&mut child);
    let running = RunningServer { child, home };
    (
        running,
        format!("http://{HOST}:{port}"),
        StartupToken::new(token),
    )
}
