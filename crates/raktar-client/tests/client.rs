//! Client tests against a scripted server and the real server on loopback.

mod common;

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use raktar_client::{
    ATTEMPT_TIME_LIMIT, ClientError, ClientErrorKind, ConnectionClient, ConnectionConfig,
    ConnectionState, ConnectionUpdate, FailureReason, HttpClient, KeepAliveTiming, LIVE_DROP_MAX,
    LIVE_DROP_MIN, SESSION_START_RETRY_DELAY, Socket,
};
use raktar_launch::{STARTUP_WINDOW_SECONDS, derive_startup_token};
use raktar_wire::{
    ConnectionPass, ENVIRONMENT_CARD_REQUEST, Envelope, EnvelopeKind, ErrorPayload, ErrorTag,
    SERVER_SETTINGS_SAVE, SESSION_START, SOCKET_LABEL, SessionToken, StartupToken, UNKNOWN_LABEL,
    decode_http, decode_socket, encode_http, encode_socket,
};
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;

use common::accept_environment_handshake;

const WAIT: Duration = Duration::from_secs(10);
const LONG_WAIT: Duration = Duration::from_secs(25);
const QUIET: Duration = Duration::from_millis(500);
const HOST: &str = "127.0.0.1";
const TIMESTAMP_TEXT: &str = "2026-12-22T00:00:00Z";
const PASS_TEXT: &str = "pass-one";
const SESSION_TEXT: &str = "session-one";
const BAD_VERSION: &str =
    r#"{"version":2,"kind":"snapshot","id":null,"name":"catalog","payload":{}}"#;
const MALFORMED: &str = "{not json";

fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("test runtime")
        .block_on(future)
}

fn recv_state(receiver: &Receiver<ConnectionUpdate>, state: ConnectionState) -> ConnectionUpdate {
    recv_state_within(receiver, state, WAIT)
}

fn recv_state_within(
    receiver: &Receiver<ConnectionUpdate>,
    state: ConnectionState,
    wait: Duration,
) -> ConnectionUpdate {
    let deadline = Instant::now() + wait;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(!remaining.is_zero(), "timed out waiting for {state:?}");
        let update = receiver.recv_timeout(remaining).expect("update");
        if update.state == state {
            return update;
        }
    }
}

fn spawn_scripted<F>(handler: F) -> String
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

fn peek_request_line(stream: &TcpStream) -> String {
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

struct Request {
    target: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

fn read_http_request(stream: &mut TcpStream) -> Request {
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
    let mut lines = head.split("\r\n");
    let target = lines
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .expect("request target")
        .to_string();
    let headers = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_string()))
        .collect::<Vec<_>>();
    let length = headers
        .iter()
        .find(|(name, _)| name == "content-length")
        .and_then(|(_, value)| value.parse::<usize>().ok())
        .unwrap_or(0);
    while raw.len() < header_end + length {
        let count = stream.read(&mut buffer).expect("read body");
        assert!(count > 0, "request body ended early");
        raw.extend_from_slice(&buffer[..count]);
    }
    Request {
        target,
        headers,
        body: raw[header_end..header_end + length].to_vec(),
    }
}

fn write_http(stream: &mut TcpStream, status: &str, body: &[u8]) {
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes()).expect("write head");
    stream.write_all(body).expect("write body");
    stream.flush().expect("flush response");
}

fn error_body(name: &str, tag: ErrorTag, message: &str) -> Vec<u8> {
    let payload = serde_json::to_value(ErrorPayload::new(tag, message)).expect("error payload");
    let envelope = Envelope::new(EnvelopeKind::Error, None, name, payload).expect("envelope");
    encode_http(&envelope).expect("encode envelope")
}

fn environment_card_reply() -> Vec<u8> {
    let reply = Envelope::new(
        EnvelopeKind::Reply,
        None,
        ENVIRONMENT_CARD_REQUEST,
        json!({"environment_identity": "env-1"}),
    )
    .expect("card reply");
    encode_http(&reply).expect("encode card reply")
}

fn reply_for(request: &Request, payload: Value) -> Vec<u8> {
    let envelope = decode_http(&request.body).expect("request envelope");
    let reply = Envelope::new(EnvelopeKind::Reply, envelope.id, envelope.name, payload)
        .expect("reply envelope");
    encode_http(&reply).expect("encode reply")
}

fn accept_websocket(stream: TcpStream) -> tokio_tungstenite::tungstenite::WebSocket<TcpStream> {
    tokio_tungstenite::tungstenite::accept(stream).expect("accept websocket")
}

fn handle_socket(
    mut stream: TcpStream,
    attempts: Arc<AtomicUsize>,
    connected: mpsc::Sender<usize>,
    drop_signal: Arc<Mutex<Receiver<()>>>,
) {
    let attempt = attempts.fetch_add(1, Ordering::SeqCst);
    if attempt == 0 {
        read_http_request(&mut stream);
        let body = error_body(
            SOCKET_LABEL,
            ErrorTag::Unauthenticated,
            "the connection pass is not valid",
        );
        write_http(&mut stream, "401 Unauthorized", &body);
        return;
    }
    let mut ws = accept_websocket(stream);
    let _ = accept_environment_handshake(&mut ws);
    connected.send(attempt).expect("report connection");
    if attempt == 1 {
        let receiver = drop_signal.lock().expect("drop signal lock");
        // A missing drop signal does not block the test cleanup.
        let _ = receiver.recv_timeout(WAIT);
        drop(receiver);
        // The close frame may fail if the peer already dropped.
        let _ = ws.close(None);
        return;
    }
    loop {
        match ws.read() {
            Ok(Message::Close(_)) | Err(_) => break,
            Ok(_) => {}
        }
    }
}

fn handle_http(mut stream: TcpStream, tokens: mpsc::Sender<StartupToken>) {
    let request = read_http_request(&mut stream);
    let authorization = request
        .headers
        .iter()
        .find(|(name, _)| name == "authorization")
        .map(|(_, value)| value.as_str());
    let (status, response) = match request.target.as_str() {
        "/v1/environment/card" => ("200 OK", environment_card_reply()),
        "/v1/session/start" => {
            let envelope = decode_http(&request.body).expect("request envelope");
            let token: StartupToken =
                serde_json::from_value(envelope.payload["startup_token"].clone())
                    .expect("startup token");
            tokens.send(token).expect("report startup token");
            (
                "200 OK",
                reply_for(
                    &request,
                    json!({
                        "session_token": SESSION_TEXT,
                        "scopes": ["state-read"],
                        "expires_at": TIMESTAMP_TEXT,
                    }),
                ),
            )
        }
        "/v1/session/pass" => {
            assert_eq!(authorization, Some("Bearer session-one"));
            (
                "200 OK",
                reply_for(
                    &request,
                    json!({"pass": PASS_TEXT, "expires_at": TIMESTAMP_TEXT}),
                ),
            )
        }
        _ => (
            "404 Not Found",
            error_body(UNKNOWN_LABEL, ErrorTag::NotFound, "the route was not found"),
        ),
    };
    write_http(&mut stream, status, &response);
}

fn scripted_connection_handler(
    stream: TcpStream,
    attempts: Arc<AtomicUsize>,
    connected: mpsc::Sender<usize>,
    drop_signal: Arc<Mutex<Receiver<()>>>,
    tokens: mpsc::Sender<StartupToken>,
) {
    let line = peek_request_line(&stream);
    if line.starts_with("GET /v1/socket") {
        handle_socket(stream, attempts, connected, drop_signal);
    } else {
        handle_http(stream, tokens);
    }
}

fn serve_socket_exchange(stream: TcpStream, line_tx: mpsc::Sender<String>) {
    let line = peek_request_line(&stream);
    line_tx.send(line).expect("report request line");
    let mut ws = accept_websocket(stream);
    let request = ws.read().expect("read frame");
    let Message::Text(text) = request else {
        panic!("expected text frame");
    };
    let envelope = decode_socket(text.as_bytes()).expect("decode frame");
    assert_eq!(envelope.kind, EnvelopeKind::Subscribe);
    let snapshot = Envelope::new(
        EnvelopeKind::Snapshot,
        envelope.id,
        envelope.name,
        json!({"cursor": 7, "projects": [], "threads": [], "retired_threads": []}),
    )
    .expect("snapshot envelope");
    let bytes = encode_socket(&snapshot).expect("encode snapshot");
    ws.send(Message::Text(
        String::from_utf8(bytes).expect("utf8").into(),
    ))
    .expect("send snapshot");
    for raw in [BAD_VERSION, MALFORMED] {
        ws.send(Message::Text(raw.into())).expect("send bad frame");
    }
    ws.flush().expect("flush frames");
}

async fn open_socket_and_read_exchange(base: &str) -> (Envelope, Vec<ClientError>) {
    let pass = ConnectionPass::new(PASS_TEXT);
    let mut socket = Socket::open(base, &pass).await.expect("open socket");
    let subscribe = Envelope::new(
        EnvelopeKind::Subscribe,
        Some("sub-1".to_string()),
        "catalog",
        json!({"stream_text": false}),
    )
    .expect("subscribe envelope");
    socket.send(&subscribe).await.expect("send subscribe");
    let reply = socket.receive().await.expect("receive snapshot");
    let mut errors = Vec::new();
    for _ in 0..2 {
        match socket.next_message().await {
            Ok(other) => panic!("unexpected message {other:?}"),
            Err(error) => errors.push(error),
        }
    }
    (reply, errors)
}

#[test]
fn socket_opens_with_the_pass_query_sends_and_receives_envelopes() {
    let (line_tx, line_rx) = mpsc::channel();
    let base = spawn_scripted(move |stream| serve_socket_exchange(stream, line_tx.clone()));
    let (reply, errors) = block_on(open_socket_and_read_exchange(&base));
    assert_eq!(reply.kind, EnvelopeKind::Snapshot);
    assert_eq!(reply.id.as_deref(), Some("sub-1"));
    assert_eq!(reply.payload["cursor"], 7);
    for error in errors {
        assert_eq!(error.kind(), &ClientErrorKind::Protocol);
        assert!(error.is_blocking());
    }
    let line = line_rx.recv_timeout(WAIT).expect("request line");
    assert_eq!(line, format!("GET /v1/socket?pass={PASS_TEXT} HTTP/1.1"));
}

#[test]
fn socket_bad_pass_maps_401_to_a_blocking_unauthenticated_error() {
    let base = spawn_scripted(|mut stream| {
        peek_request_line(&stream);
        let _request = read_http_request(&mut stream);
        write_http(&mut stream, "401 Unauthorized", &[]);
    });
    let error = match block_on(Socket::open(&base, &ConnectionPass::new("bad"))) {
        Ok(_) => panic!("handshake must fail"),
        Err(error) => error,
    };
    assert!(error.is_blocking());
    assert!(matches!(
        error.kind(),
        ClientErrorKind::Server(payload) if payload.tag == ErrorTag::Unauthenticated
    ));
}

struct ScriptedConnection {
    base_url: String,
    connected: Receiver<usize>,
    drop_signal: mpsc::Sender<()>,
    tokens: Receiver<StartupToken>,
}

fn spawn_connection_server() -> ScriptedConnection {
    let attempts = Arc::new(AtomicUsize::new(0));
    let (connected_tx, connected_rx) = mpsc::channel();
    let (drop_tx, drop_rx) = mpsc::channel();
    let drop_signal = Arc::new(Mutex::new(drop_rx));
    let (tokens_tx, tokens_rx) = mpsc::channel();
    let base = spawn_scripted(move |stream| {
        scripted_connection_handler(
            stream,
            Arc::clone(&attempts),
            connected_tx.clone(),
            Arc::clone(&drop_signal),
            tokens_tx.clone(),
        );
    });
    ScriptedConnection {
        base_url: base,
        connected: connected_rx,
        drop_signal: drop_tx,
        tokens: tokens_rx,
    }
}

fn start_connection_client_with<F>(
    base_url: String,
    startup_token_source: F,
) -> (ConnectionClient, Receiver<ConnectionUpdate>)
where
    F: Fn() -> Result<StartupToken, ClientError> + Send + Sync + 'static,
{
    let config = ConnectionConfig {
        base_url: base_url.clone(),
        startup_token_source: Box::new(startup_token_source),
        keep_alive: KeepAliveTiming::default(),
        expected_environment_identity: None,
    };
    let (client, updates) = ConnectionClient::start(config).expect("start client");
    client
        .set_server_ready_at(&base_url)
        .expect("set server ready");
    (client, updates)
}

fn start_connection_client(base_url: String) -> (ConnectionClient, Receiver<ConnectionUpdate>) {
    start_connection_client_with(base_url, || Ok(StartupToken::new("startup-token")))
}

#[test]
fn connection_client_fails_without_backoff_and_recovers_by_manual_retry() {
    let server = spawn_connection_server();
    let calls = Arc::new(AtomicUsize::new(0));
    let source_calls = Arc::clone(&calls);
    let (client, updates) = start_connection_client_with(server.base_url, move || {
        let call = source_calls.fetch_add(1, Ordering::SeqCst) + 1;
        Ok(StartupToken::new(format!("startup-token-{call}")))
    });
    let first = updates.recv_timeout(WAIT).expect("first update");
    assert_eq!(first.state, ConnectionState::Connecting);
    let failed = recv_state(&updates, ConnectionState::Failed);
    assert!(
        failed
            .failure
            .as_ref()
            .is_some_and(ClientError::is_blocking)
    );
    assert!(updates.recv_timeout(QUIET).is_err(), "failure retried");
    client.retry().expect("manual retry");
    let connecting = recv_state(&updates, ConnectionState::Connecting);
    assert!(connecting.failure.is_none());
    assert!(
        recv_state(&updates, ConnectionState::Connected)
            .failure
            .is_none()
    );
    assert_eq!(server.connected.recv_timeout(WAIT).expect("socket 1"), 1);
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    let first_token = server.tokens.recv_timeout(WAIT).expect("first token");
    let second_token = server.tokens.recv_timeout(WAIT).expect("second token");
    assert_eq!(first_token.expose(), "startup-token-1");
    assert_eq!(second_token.expose(), "startup-token-2");
    client.shutdown().expect("shutdown");
}

#[test]
fn connection_client_reconnects_after_a_live_drop() {
    let server = spawn_connection_server();
    let (client, updates) = start_connection_client(server.base_url);
    let first = updates.recv_timeout(WAIT).expect("first update");
    assert_eq!(first.state, ConnectionState::Connecting);
    assert!(
        recv_state(&updates, ConnectionState::Failed)
            .failure
            .is_some()
    );
    client.retry().expect("manual retry");
    recv_state(&updates, ConnectionState::Connecting);
    assert!(
        recv_state(&updates, ConnectionState::Connected)
            .failure
            .is_none()
    );
    assert_eq!(server.connected.recv_timeout(WAIT).expect("socket 1"), 1);
    server.drop_signal.send(()).expect("ask server drop");
    let reconnecting = recv_state(&updates, ConnectionState::Reconnecting);
    assert!(reconnecting.failure.is_some());
    let delay = reconnecting.retry_delay.expect("retry delay");
    assert!(delay >= LIVE_DROP_MIN && delay <= LIVE_DROP_MAX);
    assert!(
        recv_state(&updates, ConnectionState::Connected)
            .failure
            .is_none()
    );
    assert_eq!(server.connected.recv_timeout(WAIT).expect("socket 2"), 2);
    client.shutdown().expect("shutdown");
}

#[test]
fn b146_connection_client_reports_a_time_limit_when_the_server_stays_silent() {
    let base_url = spawn_scripted(|mut stream| {
        let request = read_http_request(&mut stream);
        if request.target == "/v1/environment/card" {
            let response = environment_card_reply();
            write_http(&mut stream, "200 OK", &response);
            return;
        }
        thread::sleep(Duration::from_secs(30));
    });
    let (client, updates) = start_connection_client(base_url);
    let first = updates.recv_timeout(WAIT).expect("first update");
    assert_eq!(first.state, ConnectionState::Connecting);
    let started = Instant::now();
    let reconnecting = recv_state_within(&updates, ConnectionState::Reconnecting, LONG_WAIT);
    let elapsed = started.elapsed();
    assert!(
        elapsed >= ATTEMPT_TIME_LIMIT,
        "timeout came too early: {elapsed:?}"
    );
    assert!(elapsed < LONG_WAIT, "timeout came too late: {elapsed:?}");
    let failure = reconnecting.failure.expect("failure reason");
    assert!(!failure.is_blocking());
    assert_eq!(failure.reason(), Some(FailureReason::TimeLimit));
    assert!(
        failure.message().contains("time limit"),
        "unexpected reason: {}",
        failure.message()
    );
    assert!(reconnecting.retry_delay.is_some());
    client.shutdown().expect("shutdown");
}

#[test]
fn b143_connection_client_retries_a_session_start_that_answers_unavailable() {
    let session_starts = Arc::new(AtomicUsize::new(0));
    let start_times = Arc::new(Mutex::new(Vec::new()));
    let (connected_tx, connected_rx) = mpsc::channel();
    let starts = Arc::clone(&session_starts);
    let times = Arc::clone(&start_times);
    let base_url = spawn_scripted(move |mut stream| {
        let line = peek_request_line(&stream);
        if line.starts_with("GET /v1/socket") {
            let mut ws = accept_websocket(stream);
            let _ = accept_environment_handshake(&mut ws);
            connected_tx.send(()).expect("report socket");
            loop {
                match ws.read() {
                    Ok(Message::Close(_)) | Err(_) => break,
                    Ok(_) => {}
                }
            }
            return;
        }
        let request = read_http_request(&mut stream);
        match request.target.as_str() {
            "/v1/environment/card" => {
                let response = environment_card_reply();
                write_http(&mut stream, "200 OK", &response);
            }
            "/v1/session/start" => {
                let index = starts.fetch_add(1, Ordering::SeqCst);
                times.lock().expect("times").push(Instant::now());
                if index < 2 {
                    let body = error_body(
                        SESSION_START,
                        ErrorTag::Unavailable,
                        "the server is not ready",
                    );
                    write_http(&mut stream, "503 Service Unavailable", &body);
                } else {
                    let response = reply_for(
                        &request,
                        json!({
                            "session_token": SESSION_TEXT,
                            "scopes": ["state-read"],
                            "expires_at": TIMESTAMP_TEXT,
                        }),
                    );
                    write_http(&mut stream, "200 OK", &response);
                }
            }
            "/v1/session/pass" => {
                let response = reply_for(
                    &request,
                    json!({"pass": PASS_TEXT, "expires_at": TIMESTAMP_TEXT}),
                );
                write_http(&mut stream, "200 OK", &response);
            }
            _ => {
                let body = error_body(UNKNOWN_LABEL, ErrorTag::NotFound, "the route was not found");
                write_http(&mut stream, "404 Not Found", &body);
            }
        }
    });
    let (client, updates) = start_connection_client(base_url);
    let first = updates.recv_timeout(WAIT).expect("first update");
    assert_eq!(first.state, ConnectionState::Connecting);
    let connected = recv_state(&updates, ConnectionState::Connected);
    assert!(connected.failure.is_none());
    connected_rx.recv_timeout(WAIT).expect("socket opened");
    assert_eq!(session_starts.load(Ordering::SeqCst), 3);
    let times = start_times.lock().expect("times").clone();
    assert_eq!(times.len(), 3);
    for pair in times.windows(2) {
        let gap = pair[1].saturating_duration_since(pair[0]);
        assert!(gap >= SESSION_START_RETRY_DELAY, "retry too early: {gap:?}");
        assert!(
            gap < SESSION_START_RETRY_DELAY + Duration::from_secs(1),
            "retry too late: {gap:?}"
        );
    }
    client.shutdown().expect("shutdown");
}

#[test]
fn b145_command_call_has_no_fixed_time_limit() {
    let base_url = spawn_scripted(|mut stream| {
        let request = read_http_request(&mut stream);
        thread::sleep(ATTEMPT_TIME_LIMIT + Duration::from_millis(500));
        let response = reply_for(&request, json!({"cursor": 1}));
        write_http(&mut stream, "200 OK", &response);
    });
    let client = HttpClient::new(&base_url).expect("http client");
    let reply = block_on(async {
        client
            .send_command(
                &SessionToken::new(SESSION_TEXT),
                "cmd-b145",
                SERVER_SETTINGS_SAVE,
                json!({"display_name": "Work Desk"}),
            )
            .await
    });
    assert_eq!(reply.expect("command reply"), json!({"cursor": 1}));
}

fn server_binary() -> PathBuf {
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

struct RunningServer {
    child: Child,
    home: PathBuf,
}

impl Drop for RunningServer {
    fn drop(&mut self) {
        // The child may already have exited.
        let _ = self.child.kill();
        // Wait still reaps a child that kill found gone.
        let _ = self.child.wait();
        // The temp folder may already be gone.
        let _ = fs::remove_dir_all(&self.home);
    }
}

fn wait_ready(child: &mut Child) {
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

fn start_server(label: &str) -> (RunningServer, String, StartupToken) {
    let home = std::env::temp_dir().join(format!("raktar-client-{}-{label}", std::process::id()));
    fs::create_dir_all(&home).expect("create temp home");
    let listener = TcpListener::bind((HOST, 0)).expect("free port");
    let port = listener.local_addr().expect("local addr").port();
    drop(listener);
    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock after epoch");
    let window = elapsed.as_secs() / STARTUP_WINDOW_SECONDS;
    let secret = format!("raktar-client-secret-{label}-0123456789abcdef");
    let token = derive_startup_token(&secret, window).expect("derive token");
    let launch = json!({
        "home_path": home.to_string_lossy(),
        "bind_host": HOST,
        "port": port,
        "startup_secret": secret,
        "startup_token": token,
    });
    let mut child = Command::new(server_binary())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn server");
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

fn assert_unauthorized(error: ClientError) {
    assert!(error.is_blocking());
    assert!(matches!(
        error.kind(),
        ClientErrorKind::Server(payload) if payload.tag == ErrorTag::Unauthenticated
    ));
}

async fn start_and_pass(
    client: &HttpClient,
    startup_token: &StartupToken,
) -> raktar_wire::SessionToken {
    let session = client
        .start_session(startup_token)
        .await
        .expect("session start");
    assert!(!session.session_token.expose().is_empty());
    assert!(session.scopes.iter().any(|scope| scope == "state-read"));
    let pass = client
        .request_pass(&session.session_token)
        .await
        .expect("pass request");
    assert!(!pass.pass.expose().is_empty());
    assert_ne!(pass.pass.expose(), session.session_token.expose());
    session.session_token
}

async fn assert_calls(client: &HttpClient, startup_token: &StartupToken) {
    let card = client.environment_card().await.expect("environment card");
    let identity = card.get("environment_identity").and_then(Value::as_str);
    assert!(identity.is_some_and(|text| !text.is_empty()));
    assert_eq!(card["protocol_version"], 1);
    let error = client
        .start_session(&StartupToken::new("not-the-token"))
        .await
        .expect_err("bad startup token must fail");
    assert_unauthorized(error);
    let session = start_and_pass(client, startup_token).await;
    let error = client
        .request_pass(&SessionToken::new("bad-session"))
        .await
        .expect_err("bad session must fail");
    assert_unauthorized(error);
    // The server start commits provider ready records, so read its cursor first.
    let baseline = client
        .send_command(&session, "cmd-before", SERVER_SETTINGS_SAVE, json!({}))
        .await
        .expect("baseline command");
    let baseline_cursor = baseline["cursor"].as_i64().expect("baseline cursor");
    let payload = json!({"display_name": "  Work Desk  "});
    let command = client
        .send_command(&session, "cmd-1", SERVER_SETTINGS_SAVE, payload)
        .await
        .expect("command");
    assert_eq!(command["cursor"].as_i64(), Some(baseline_cursor + 1));
    assert_eq!(command["settings"], json!({"display_name": "Work Desk"}));
    let payload = json!({"display_name": "Other"});
    let repeated = client
        .send_command(&session, "cmd-1", SERVER_SETTINGS_SAVE, payload)
        .await
        .expect("repeat");
    assert_eq!(repeated, command);
    let card = client.environment_card().await.expect("card after");
    assert_eq!(card["display_name"], "Work Desk");
}

#[test]
fn http_calls_work_against_the_real_server_on_loopback() {
    let boundary = match HttpClient::new("http://example.com") {
        Ok(_) => panic!("remote url must be rejected"),
        Err(error) => error,
    };
    assert_eq!(boundary.kind(), &ClientErrorKind::Input);
    assert!(boundary.is_blocking());
    let (_server, base_url, startup_token) = start_server("http");
    block_on(async {
        let client = HttpClient::new(&base_url).expect("http client");
        assert_calls(&client, &startup_token).await;
    });
}

#[test]
fn connection_client_fails_without_backoff_on_a_real_authentication_failure() {
    let (_server, base_url, _startup_token) = start_server("blocking");
    let config = ConnectionConfig {
        base_url: base_url.clone(),
        startup_token_source: Box::new(|| Ok(StartupToken::new("wrong-token"))),
        keep_alive: KeepAliveTiming::default(),
        expected_environment_identity: None,
    };
    let (client, updates) = ConnectionClient::start(config).expect("start client");
    client
        .set_server_ready_at(&base_url)
        .expect("set server ready");
    let first = updates.recv_timeout(WAIT).expect("first update");
    assert_eq!(first.state, ConnectionState::Connecting);
    let failed = recv_state(&updates, ConnectionState::Failed);
    assert!(
        failed
            .failure
            .as_ref()
            .is_some_and(ClientError::is_blocking)
    );
    assert!(failed.retry_delay.is_none());
    assert!(updates.recv_timeout(QUIET).is_err(), "failure retried");
    client.retry().expect("manual retry");
    assert!(
        recv_state(&updates, ConnectionState::Connecting)
            .failure
            .is_none()
    );
    assert!(
        recv_state(&updates, ConnectionState::Failed)
            .failure
            .is_some()
    );
    client.shutdown().expect("shutdown");
}
