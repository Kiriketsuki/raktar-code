//! Server command and subscription isolation tests for issue 729.

mod common;

use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use common::{
    HOST, TIMESTAMP_TEXT, WAIT, accept_environment_handshake_for, accept_websocket, block_on,
    peek_request_line, read_http_head, reply_for, send_envelope, server_binary, spawn_scripted,
    start_client, wait_connected, wait_ready, write_card_reply, write_http,
};
use raktar_client::{
    ClientErrorKind, ConnectionClient, ConnectionConfig, ConnectionState, ConnectionUpdate,
    CreateProjectInput, CreateThreadInput, EnvironmentStreamEvent, FailureReason, KeepAliveTiming,
    MessageDelivery, PermissionMode, SendMessageInput, ThreadStreamEvent, WorkStyle,
};
use raktar_launch::{STARTUP_WINDOW_SECONDS, derive_startup_token};
use raktar_wire::{
    CONNECTION_PASS, CREATE_THREAD, Envelope, EnvelopeKind, SEND_MESSAGE, SESSION_START,
    StartupToken,
};
use serde_json::json;
use tokio_tungstenite::tungstenite::Message;

const THREAD_ID: &str = "t1";
const ENV_A: &str = "env-a";
const ENV_B: &str = "env-b";
const TOKEN_A: &str = "token-server-a";
const TOKEN_B: &str = "token-server-b";
const PASS_A: &str = "pass-server-a";
const PASS_B: &str = "pass-server-b";
const WAIT_BEFORE_SWITCH: Duration = Duration::from_millis(120);
const LOCAL_PROVIDER_ID: &str = "local-acp";
const MODEL: &str = "default";
const REPEATED_TEXT: &str = "Hello once";
const THREAD_SUB_CURSOR: u64 = 5;

struct ScriptedServer {
    identity: &'static str,
    token: &'static str,
    pass: &'static str,
    auths: Mutex<Vec<Option<String>>>,
    commands: Mutex<Vec<String>>,
    thread_subscribes: AtomicUsize,
}

impl ScriptedServer {
    fn new(identity: &'static str, token: &'static str, pass: &'static str) -> Arc<Self> {
        Arc::new(Self {
            identity,
            token,
            pass,
            auths: Mutex::new(Vec::new()),
            commands: Mutex::new(Vec::new()),
            thread_subscribes: AtomicUsize::new(0),
        })
    }

    fn auths(&self) -> Vec<Option<String>> {
        self.auths.lock().expect("auths").clone()
    }

    fn commands(&self) -> Vec<String> {
        self.commands.lock().expect("commands").clone()
    }
}

fn header_value(head: &str, target: &str) -> Option<String> {
    head.split("\r\n")
        .filter_map(|line| line.split_once(':'))
        .find(|(name, _)| name.trim().eq_ignore_ascii_case(target))
        .map(|(_, value)| value.trim().to_string())
}

fn read_auth_and_envelope(stream: &mut TcpStream) -> (Option<String>, Envelope) {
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
    let auth = header_value(&head, "authorization");
    let length = header_value(&head, "content-length")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0);
    while raw.len() < header_end + length {
        let count = stream.read(&mut buffer).expect("read body");
        assert!(count > 0, "request body ended early");
        raw.extend_from_slice(&buffer[..count]);
    }
    let envelope =
        raktar_wire::decode_http(&raw[header_end..header_end + length]).expect("request envelope");
    (auth, envelope)
}

fn answer_auth_http(stream: &mut TcpStream, server: &ScriptedServer) -> Option<Envelope> {
    if peek_request_line(stream).starts_with("GET /v1/environment/card") {
        let head = read_http_head(stream);
        server
            .auths
            .lock()
            .expect("auths")
            .push(header_value(&head, "authorization"));
        write_card_reply(stream, server.identity);
        return None;
    }
    let (auth, request) = read_auth_and_envelope(stream);
    server.auths.lock().expect("auths").push(auth);
    let payload = match request.name.as_str() {
        SESSION_START => json!({
            "session_token": server.token,
            "scopes": ["state-read", "state-operate"],
            "expires_at": TIMESTAMP_TEXT,
        }),
        CONNECTION_PASS => json!({"pass": server.pass, "expires_at": TIMESTAMP_TEXT}),
        _ => return Some(request),
    };
    write_http(stream, &reply_for(&request, payload));
    None
}

fn send_env_snapshot(ws: &mut common::TestWebSocket, id: String, identity: &str) {
    let snapshot = Envelope::new(
        EnvelopeKind::Snapshot,
        Some(id),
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
}

fn serve_steady_socket(stream: TcpStream, server: &ScriptedServer) {
    let mut ws = accept_websocket(stream);
    let _ = accept_environment_handshake_for(&mut ws, server.identity);
    loop {
        match ws.read() {
            Ok(Message::Text(text)) => {
                let Ok(envelope) = raktar_wire::decode_socket(text.as_bytes()) else {
                    continue;
                };
                if envelope.kind == EnvelopeKind::Subscribe && envelope.name == "thread" {
                    server.thread_subscribes.fetch_add(1, Ordering::SeqCst);
                } else if envelope.kind == EnvelopeKind::Subscribe
                    && envelope.name == "environment"
                    && let Some(id) = envelope.id
                {
                    send_env_snapshot(&mut ws, id, server.identity);
                }
            }
            Ok(Message::Close(_)) | Err(_) => break,
            Ok(_) => {}
        }
    }
}

fn spawn_steady_server(server: Arc<ScriptedServer>) -> String {
    spawn_scripted(move |mut stream| {
        if peek_request_line(&stream).starts_with("GET /v1/socket") {
            serve_steady_socket(stream, &server);
            return;
        }
        if let Some(request) = answer_auth_http(&mut stream, &server) {
            server.commands.lock().expect("commands").push(request.name);
        }
    })
}

fn wait_not_connected(updates: &Receiver<ConnectionUpdate>) {
    let deadline = Instant::now() + WAIT;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(!remaining.is_zero(), "connection stayed connected");
        let update = updates.recv_timeout(remaining).expect("connection update");
        if update.state != ConnectionState::Connected {
            return;
        }
    }
}

#[test]
fn case_1_waiting_command_ends_when_server_address_changes() {
    let server_a = ScriptedServer::new(ENV_A, TOKEN_A, PASS_A);
    let server_b = ScriptedServer::new(ENV_B, TOKEN_B, PASS_B);
    let base_a = spawn_steady_server(Arc::clone(&server_a));
    let base_b = spawn_steady_server(Arc::clone(&server_b));
    let (client, updates) = start_client(base_a);
    wait_connected(&updates);
    client.set_server_not_ready().expect("set not ready");
    wait_not_connected(&updates);
    let (result, _) = block_on(async {
        let command = client.command("cmd-wait", CREATE_THREAD, json!({"thread_id": THREAD_ID}));
        let switch = async {
            tokio::time::sleep(WAIT_BEFORE_SWITCH).await;
            client.set_server_ready_at(&base_b).expect("switch to b");
        };
        tokio::join!(command, switch)
    });
    let error = result.expect_err("waiting command must end on address change");
    assert_eq!(error.kind(), &ClientErrorKind::Protocol);
    assert_eq!(error.reason(), Some(FailureReason::EnvironmentMismatch));
    wait_connected(&updates);
    assert!(server_a.commands().is_empty());
    assert!(
        !server_a
            .auths()
            .contains(&Some(format!("Bearer {TOKEN_B}")))
    );
    assert!(server_b.commands().is_empty());
    client.shutdown().expect("shutdown");
}

#[test]
fn race_identity_bound_command_rejected_after_switch_to_other_server() {
    let server_a = ScriptedServer::new(ENV_A, TOKEN_A, PASS_A);
    let server_b = ScriptedServer::new(ENV_B, TOKEN_B, PASS_B);
    let base_a = spawn_steady_server(Arc::clone(&server_a));
    let base_b = spawn_steady_server(Arc::clone(&server_b));
    let (client, updates) = start_client(base_a);
    let client = Arc::new(client);
    wait_connected(&updates);
    client.set_server_ready_at(&base_b).expect("switch to b");
    wait_connected(&updates);
    let bound = client.for_identity(ENV_A);
    let input = SendMessageInput {
        thread_id: THREAD_ID.to_string(),
        message_id: "msg-stale".to_string(),
        text: "stale".to_string(),
        delivery: MessageDelivery::Automatic,
    };
    let error = block_on(bound.send_message("cmd-stale-id", input)).expect_err("must reject");
    assert_eq!(error.kind(), &ClientErrorKind::Protocol);
    assert_eq!(error.reason(), Some(FailureReason::EnvironmentMismatch));
    assert!(server_b.commands().is_empty());
    drop(bound);
    Arc::try_unwrap(client)
        .ok()
        .expect("sole owner")
        .shutdown()
        .expect("shutdown");
}

struct Case3Channels {
    drop_tx: Mutex<mpsc::Sender<()>>,
    drop_rx: Mutex<mpsc::Receiver<()>>,
    dropped_tx: Mutex<mpsc::Sender<()>>,
    release_rx: Mutex<mpsc::Receiver<()>>,
}

fn serve_case_3_socket(stream: TcpStream, server: &ScriptedServer, channels: &Case3Channels) {
    let mut ws = accept_websocket(stream);
    let _ = accept_environment_handshake_for(&mut ws, server.identity);
    let receiver = channels.drop_rx.lock().expect("drop rx");
    let _ = receiver.recv_timeout(WAIT);
    drop(receiver);
    drop(ws);
    let _ = channels.dropped_tx.lock().expect("dropped tx").send(());
}

fn spawn_case_3_server_a(server: Arc<ScriptedServer>, channels: Arc<Case3Channels>) -> String {
    spawn_scripted(move |mut stream| {
        if peek_request_line(&stream).starts_with("GET /v1/socket") {
            serve_case_3_socket(stream, &server, &channels);
            return;
        }
        if let Some(request) = answer_auth_http(&mut stream, &server) {
            server.commands.lock().expect("commands").push(request.name);
            let _ = channels.drop_tx.lock().expect("drop tx").send(());
            let receiver = channels.release_rx.lock().expect("release rx");
            let _ = receiver.recv_timeout(WAIT);
        }
    })
}

#[test]
fn case_3_repeated_send_never_pairs_new_token_with_old_server() {
    let (drop_tx, drop_rx) = mpsc::channel();
    let (dropped_tx, dropped_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let channels = Arc::new(Case3Channels {
        drop_tx: Mutex::new(drop_tx),
        drop_rx: Mutex::new(drop_rx),
        dropped_tx: Mutex::new(dropped_tx),
        release_rx: Mutex::new(release_rx),
    });
    let server_a = ScriptedServer::new(ENV_A, TOKEN_A, PASS_A);
    let server_b = ScriptedServer::new(ENV_B, TOKEN_B, PASS_B);
    let base_a = spawn_case_3_server_a(Arc::clone(&server_a), Arc::clone(&channels));
    let base_b = spawn_steady_server(Arc::clone(&server_b));
    let (client, updates) = start_client(base_a);
    wait_connected(&updates);
    let client_ref = &client;
    let base_b_ref = base_b.as_str();
    let (result, updates) = thread::scope(|scope| {
        let switch = scope.spawn(move || {
            dropped_rx.recv_timeout(WAIT).expect("socket dropped");
            wait_not_connected(&updates);
            client_ref
                .set_server_address(base_b_ref)
                .expect("switch to b");
            updates
        });
        let outcome = block_on(client.command(
            "cmd-send",
            SEND_MESSAGE,
            json!({"thread_id": THREAD_ID, "text": "hi"}),
        ));
        let updates = switch.join().expect("switch thread");
        (outcome, updates)
    });
    let error = result.expect_err("send must stop when address changes");
    assert_eq!(error.kind(), &ClientErrorKind::Protocol);
    assert_eq!(error.reason(), Some(FailureReason::EnvironmentMismatch));
    wait_connected(&updates);
    let _ = release_tx.send(());
    let bearer_b = format!("Bearer {TOKEN_B}");
    assert!(!server_a.auths().contains(&Some(bearer_b)));
    assert_eq!(server_a.commands(), vec![SEND_MESSAGE.to_string()]);
    assert!(server_b.commands().is_empty());
    client.shutdown().expect("shutdown");
}

#[test]
fn case_4_thread_subscription_while_disconnected_closes_without_reaching_b() {
    let server_a = ScriptedServer::new(ENV_A, TOKEN_A, PASS_A);
    let server_b = ScriptedServer::new(ENV_B, TOKEN_B, PASS_B);
    let base_a = spawn_steady_server(Arc::clone(&server_a));
    let base_b = spawn_steady_server(Arc::clone(&server_b));
    let (client, updates) = start_client(base_a);
    wait_connected(&updates);
    client.set_server_not_ready().expect("set not ready");
    wait_not_connected(&updates);
    let mut sub = client
        .subscribe_thread(THREAD_ID, Some(THREAD_SUB_CURSOR), true)
        .expect("subscribe thread");
    let event = block_on(async { tokio::time::timeout(WAIT, sub.next()).await })
        .expect("close wait")
        .expect("close event");
    assert_eq!(event, ThreadStreamEvent::Closed);
    client.set_server_ready_at(&base_b).expect("switch to b");
    wait_connected(&updates);
    let mut env_sub = client.subscribe_environment().expect("subscribe env");
    let env_event = block_on(async { tokio::time::timeout(WAIT, env_sub.next()).await })
        .expect("env wait")
        .expect("env event");
    assert!(matches!(env_event, EnvironmentStreamEvent::Snapshot(_)));
    assert_eq!(server_b.thread_subscribes.load(Ordering::SeqCst), 0);
    client.shutdown().expect("shutdown");
}

struct SharedHome {
    path: PathBuf,
}

impl SharedHome {
    fn new(label: &str) -> Self {
        let path = std::env::temp_dir().join(format!("raktar-iso-{}-{label}", std::process::id()));
        fs::create_dir_all(&path).expect("create shared home");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for SharedHome {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

struct HomeServer {
    child: Child,
}

impl Drop for HomeServer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn start_server_with_home(home: &Path, label: &str) -> (HomeServer, String, StartupToken) {
    let listener = TcpListener::bind((HOST, 0)).expect("free port");
    let port = listener.local_addr().expect("local addr").port();
    drop(listener);
    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock after epoch");
    let window = elapsed.as_secs() / STARTUP_WINDOW_SECONDS;
    let secret = format!("raktar-iso-secret-{label}-0123456789abcdef");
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
    (
        HomeServer { child },
        format!("http://{HOST}:{port}"),
        StartupToken::new(token),
    )
}

fn create_project_and_thread(client: &ConnectionClient, home: &Path) {
    let root = home.join("workspace");
    fs::create_dir_all(&root).expect("create workspace");
    let project = CreateProjectInput {
        project_id: "project-1".to_string(),
        title: "Project".to_string(),
        workspace_root: root.to_string_lossy().into_owned(),
        create_folder: false,
    };
    block_on(client.create_project("cmd-project", project)).expect("create project");
    let thread = CreateThreadInput {
        thread_id: Some("thread-1".to_string()),
        project_id: "project-1".to_string(),
        title: "Thread".to_string(),
        provider_id: LOCAL_PROVIDER_ID.to_string(),
        model: MODEL.to_string(),
        permission_mode: PermissionMode::Unrestricted,
        work_style: WorkStyle::NormalWork,
        first_message: None,
    };
    block_on(client.create_thread("cmd-thread", thread)).expect("create thread");
}

fn count_thread_messages(client: &ConnectionClient, thread_id: &str, text: &str) -> usize {
    let mut sub = client
        .subscribe_thread(thread_id, None, false)
        .expect("subscribe thread");
    let deadline = Instant::now() + WAIT;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(!remaining.is_zero(), "timed out waiting for snapshot");
        let event = block_on(async { tokio::time::timeout(remaining, sub.next()).await })
            .expect("thread wait")
            .expect("thread event");
        match event {
            ThreadStreamEvent::Snapshot(snapshot) => {
                return snapshot.projection["items"]
                    .as_array()
                    .map(|items| {
                        items
                            .iter()
                            .filter(|item| item["body"]["text"] == text)
                            .count()
                    })
                    .unwrap_or(0);
            }
            ThreadStreamEvent::Marker | ThreadStreamEvent::Update(_) => {}
            other => panic!("unexpected thread event: {other:?}"),
        }
    }
}

fn repeated_send_input() -> SendMessageInput {
    SendMessageInput {
        thread_id: "thread-1".to_string(),
        message_id: "msg-1".to_string(),
        text: REPEATED_TEXT.to_string(),
        delivery: MessageDelivery::Automatic,
    }
}

fn draft_thread_input() -> CreateThreadInput {
    CreateThreadInput {
        thread_id: Some("thread-draft".to_string()),
        project_id: "project-1".to_string(),
        title: "Draft".to_string(),
        provider_id: LOCAL_PROVIDER_ID.to_string(),
        model: MODEL.to_string(),
        permission_mode: PermissionMode::Unrestricted,
        work_style: WorkStyle::NormalWork,
        first_message: None,
    }
}

#[test]
fn check_2_same_identity_new_address_delivers_repeated_send_once() {
    let home = SharedHome::new("check-2");
    let (server_a, base_a, token_a) = start_server_with_home(home.path(), "check-2-a");
    let token_cell = Arc::new(Mutex::new(token_a));
    let source_cell = Arc::clone(&token_cell);
    let config = ConnectionConfig {
        base_url: base_a.clone(),
        startup_token_source: Box::new(move || Ok(source_cell.lock().expect("token").clone())),
        keep_alive: KeepAliveTiming::default(),
        expected_environment_identity: None,
    };
    let (client, updates) = ConnectionClient::start(config).expect("start client");
    client.set_server_ready_at(&base_a).expect("ready at a");
    wait_connected(&updates);
    create_project_and_thread(&client, home.path());
    drop(server_a);
    wait_not_connected(&updates);
    let home_path = home.path().to_path_buf();
    let (first_send, first_draft, _server_b) = block_on(async {
        let send = client.send_message("cmd-inflight-send", repeated_send_input());
        let draft = client.create_thread("cmd-inflight-draft", draft_thread_input());
        let switch = async {
            tokio::time::sleep(WAIT_BEFORE_SWITCH).await;
            let (server_b, base_b, token_b) = tokio::task::spawn_blocking(move || {
                start_server_with_home(&home_path, "check-2-b")
            })
            .await
            .expect("spawn server b");
            *token_cell.lock().expect("token") = token_b;
            client.set_server_ready_at(&base_b).expect("switch to b");
            server_b
        };
        tokio::join!(send, draft, switch)
    });
    let first_send = first_send.expect("in-flight send on b");
    let first_draft = first_draft.expect("in-flight draft on b");
    assert!(first_send.cursor > 0 && !first_draft.repeat);
    let repeat_send = block_on(client.send_message("cmd-inflight-send", repeated_send_input()))
        .expect("repeat send");
    let repeat_draft = block_on(client.create_thread("cmd-inflight-draft", draft_thread_input()))
        .expect("repeat draft");
    assert_eq!(repeat_send.cursor, first_send.cursor);
    assert!(repeat_draft.repeat && repeat_draft.cursor == first_draft.cursor);
    assert_eq!(count_thread_messages(&client, "thread-1", REPEATED_TEXT), 1);
    client.shutdown().expect("shutdown");
}

#[test]
fn retry_clears_attempt_failure_so_command_waits_for_new_attempt() {
    let server_a = ScriptedServer::new(ENV_A, TOKEN_A, PASS_A);
    let base_a = spawn_steady_server(Arc::clone(&server_a));
    let (base_b, enter_rx, gate_tx, b_commands) =
        common::spawn_gated_retry_server(ENV_A, TOKEN_B, PASS_B);
    let (client, updates) = start_client(base_a);
    let client = Arc::new(client);
    wait_connected(&updates);
    client.set_server_ready_at(&base_b).expect("switch to b");
    common::wait_state(&updates, ConnectionState::Reconnecting);
    client.retry().expect("retry");
    let bound = client.for_identity(ENV_A);
    block_on(async {
        let cmd = bound.command("cmd-retry", CREATE_THREAD, json!({"thread_id": THREAD_ID}));
        tokio::pin!(cmd);
        tokio::task::spawn_blocking(move || enter_rx.recv_timeout(WAIT).expect("retry card"))
            .await
            .expect("join retry wait");
        let held = tokio::time::timeout(WAIT_BEFORE_SWITCH, &mut cmd).await;
        assert!(held.is_err(), "command must wait during retry attempt");
        let _ = gate_tx.send(());
        cmd.await.expect("command succeeds after retry");
    });
    assert_eq!(
        *b_commands.lock().expect("commands"),
        vec![CREATE_THREAD.to_string()]
    );
    drop(bound);
    Arc::try_unwrap(client)
        .ok()
        .expect("sole owner")
        .shutdown()
        .expect("shutdown");
}
