//! Command call rules of spec 14 B144, B145, E46 and A42, A43.

use std::net::TcpStream;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

mod common;

use common::{
    PASS_TEXT, SESSION_TEXT, TIMESTAMP_TEXT, WAIT, accept_environment_handshake, accept_websocket,
    answer_environment_card, peek_request_line, read_http_request, reply_for, spawn_scripted,
    start_client, wait_connected, write_http,
};
use raktar_client::ClientErrorKind;
use raktar_wire::{Envelope, SEND_MESSAGE, SERVER_SETTINGS_SAVE};
use serde_json::json;

fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("test runtime")
        .block_on(future)
}

fn answer_session_or_pass(stream: &mut TcpStream, request: &Envelope) -> bool {
    let payload = match request.name.as_str() {
        "session-start" => json!({
            "session_token": SESSION_TEXT,
            "scopes": ["state-read", "state-operate"],
            "expires_at": TIMESTAMP_TEXT,
        }),
        "connection-pass" => json!({"pass": PASS_TEXT, "expires_at": TIMESTAMP_TEXT}),
        _ => return false,
    };
    write_http(stream, &reply_for(request, payload));
    true
}

struct RetryState {
    attempts: AtomicUsize,
    ids: Mutex<Vec<String>>,
    drop_tx: mpsc::Sender<()>,
    dropped_tx: mpsc::Sender<()>,
    reconnected_tx: mpsc::Sender<()>,
    drop_rx: Mutex<mpsc::Receiver<()>>,
    dropped_rx: Mutex<mpsc::Receiver<()>>,
    reconnected_rx: Mutex<mpsc::Receiver<()>>,
}

impl RetryState {
    fn new() -> Self {
        let (drop_tx, drop_rx) = mpsc::channel();
        let (dropped_tx, dropped_rx) = mpsc::channel();
        let (reconnected_tx, reconnected_rx) = mpsc::channel();
        Self {
            attempts: AtomicUsize::new(0),
            ids: Mutex::new(Vec::new()),
            drop_tx,
            dropped_tx,
            reconnected_tx,
            drop_rx: Mutex::new(drop_rx),
            dropped_rx: Mutex::new(dropped_rx),
            reconnected_rx: Mutex::new(reconnected_rx),
        }
    }
}

fn spawn_retry_server(state: Arc<RetryState>) -> String {
    spawn_scripted(move |stream| serve_retry_connection(stream, Arc::clone(&state)))
}

fn serve_retry_connection(mut stream: TcpStream, state: Arc<RetryState>) {
    if peek_request_line(&stream).starts_with("GET /v1/socket") {
        serve_retry_socket(stream, &state);
        return;
    }
    if answer_environment_card(&mut stream, "env-1") {
        return;
    }
    let request = read_http_request(&mut stream);
    if answer_session_or_pass(&mut stream, &request) {
        return;
    }
    serve_retry_command(&mut stream, &request, &state);
}

fn serve_retry_socket(stream: TcpStream, state: &RetryState) {
    let attempt = state.attempts.fetch_add(1, Ordering::SeqCst) + 1;
    let mut ws = accept_websocket(stream);
    let _ = accept_environment_handshake(&mut ws);
    if attempt == 1 {
        let receiver = state.drop_rx.lock().expect("drop receiver");
        let _ = receiver.recv_timeout(WAIT);
        drop(receiver);
        drop(ws);
        let _ = state.dropped_tx.send(());
        return;
    }
    let _ = state.reconnected_tx.send(());
    loop {
        match ws.read() {
            Ok(tokio_tungstenite::tungstenite::Message::Close(_)) | Err(_) => break,
            Ok(_) => {}
        }
    }
}

fn serve_retry_command(stream: &mut TcpStream, request: &Envelope, state: &RetryState) {
    let id = request.id.clone().expect("command id");
    let count = {
        let mut list = state.ids.lock().expect("ids");
        list.push(id);
        list.len()
    };
    if count == 1 {
        let _ = state.drop_tx.send(());
        let receiver = state.dropped_rx.lock().expect("dropped receiver");
        let _ = receiver.recv_timeout(WAIT);
        drop(receiver);
        return;
    }
    let receiver = state.reconnected_rx.lock().expect("reconnected receiver");
    let _ = receiver.recv_timeout(WAIT);
    drop(receiver);
    write_http(stream, &reply_for(request, json!({"cursor": 2})));
}

#[test]
fn b144_send_message_repeats_same_command_id_after_break() {
    let state = Arc::new(RetryState::new());
    let base = spawn_retry_server(Arc::clone(&state));
    let (client, updates) = start_client(base);
    wait_connected(&updates);
    let reply = block_on(async {
        tokio::time::timeout(
            WAIT,
            client.command(
                "cmd-send",
                SEND_MESSAGE,
                json!({"thread_id": "t1", "text": "hi"}),
            ),
        )
        .await
        .expect("command wait")
        .expect("command reply")
    });
    assert_eq!(reply, json!({"cursor": 2}));
    let ids = state.ids.lock().expect("ids").clone();
    assert_eq!(ids, vec!["cmd-send".to_string(), "cmd-send".to_string()]);
    assert!(state.attempts.load(Ordering::SeqCst) >= 2);
    client.shutdown().expect("shutdown");
}

struct DropState {
    ids: Mutex<Vec<String>>,
    drop_tx: mpsc::Sender<()>,
    release_rx: Mutex<mpsc::Receiver<()>>,
    drop_rx: Mutex<mpsc::Receiver<()>>,
}

fn spawn_drop_server(state: Arc<DropState>) -> String {
    spawn_scripted(move |stream| serve_drop_connection(stream, Arc::clone(&state)))
}

fn serve_drop_connection(mut stream: TcpStream, state: Arc<DropState>) {
    if peek_request_line(&stream).starts_with("GET /v1/socket") {
        serve_drop_socket(stream, &state);
        return;
    }
    if answer_environment_card(&mut stream, "env-1") {
        return;
    }
    let request = read_http_request(&mut stream);
    if answer_session_or_pass(&mut stream, &request) {
        return;
    }
    state
        .ids
        .lock()
        .expect("ids")
        .push(request.id.clone().expect("command id"));
    let _ = state.drop_tx.send(());
    let receiver = state.release_rx.lock().expect("release receiver");
    let _ = receiver.recv_timeout(WAIT);
    drop(receiver);
}

fn serve_drop_socket(stream: TcpStream, state: &DropState) {
    let mut ws = accept_websocket(stream);
    let _ = accept_environment_handshake(&mut ws);
    let receiver = state.drop_rx.lock().expect("drop receiver");
    let _ = receiver.recv_timeout(WAIT);
    drop(receiver);
    drop(ws);
}

#[test]
fn b145_other_command_ends_when_the_connection_drops() {
    let (drop_tx, drop_rx) = mpsc::channel::<()>();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let state = Arc::new(DropState {
        ids: Mutex::new(Vec::<String>::new()),
        drop_tx,
        release_rx: Mutex::new(release_rx),
        drop_rx: Mutex::new(drop_rx),
    });
    let base = spawn_drop_server(Arc::clone(&state));
    let (client, updates) = start_client(base);
    wait_connected(&updates);
    let started = Instant::now();
    let error = block_on(async {
        tokio::time::timeout(
            WAIT,
            client.command(
                "cmd-other",
                SERVER_SETTINGS_SAVE,
                json!({"display_name": "Work Desk"}),
            ),
        )
        .await
        .expect("command wait")
        .expect_err("dropped connection must end the command")
    });
    assert!(started.elapsed() < Duration::from_secs(5));
    assert_eq!(error.kind(), &ClientErrorKind::Transport);
    assert!(!error.is_blocking());
    assert!(error.message().contains("dropped"));
    assert_eq!(
        state.ids.lock().expect("ids").clone(),
        vec!["cmd-other".to_string()]
    );
    let _ = release_tx.send(());
    client.shutdown().expect("shutdown");
}
