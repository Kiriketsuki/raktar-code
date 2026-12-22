//! Command call rules of spec 14 B144, B145, E46 and A42, A43.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

mod common;

use common::{
    PASS_TEXT, SESSION_TEXT, TIMESTAMP_TEXT, WAIT, accept_websocket, peek_request_line,
    read_http_request, reply_for, spawn_scripted, start_client, wait_connected, write_http,
};
use raktar_client::ClientErrorKind;
use raktar_wire::{SEND_MESSAGE, SERVER_SETTINGS_SAVE};
use serde_json::json;

fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("test runtime")
        .block_on(future)
}

#[test]
fn b144_send_message_repeats_same_command_id_after_break() {
    let attempts = Arc::new(AtomicUsize::new(0));
    let ids = Arc::new(Mutex::new(Vec::<String>::new()));
    let (drop_tx, drop_rx) = mpsc::channel::<()>();
    let drop_rx = Arc::new(Mutex::new(drop_rx));
    let (dropped_tx, dropped_rx) = mpsc::channel::<()>();
    let dropped_rx = Arc::new(Mutex::new(dropped_rx));
    let (reconnected_tx, reconnected_rx) = mpsc::channel::<()>();
    let reconnected_rx = Arc::new(Mutex::new(reconnected_rx));
    let attempts_for_server = Arc::clone(&attempts);
    let ids_for_server = Arc::clone(&ids);
    let base = spawn_scripted(move |mut stream| {
        if peek_request_line(&stream).starts_with("GET /v1/socket") {
            let attempt = attempts_for_server.fetch_add(1, Ordering::SeqCst) + 1;
            let mut ws = accept_websocket(stream);
            if attempt == 1 {
                let receiver = drop_rx.lock().expect("drop receiver");
                let _ = receiver.recv_timeout(WAIT);
                drop(receiver);
                drop(ws);
                let _ = dropped_tx.send(());
            } else {
                let _ = reconnected_tx.send(());
                loop {
                    match ws.read() {
                        Ok(tokio_tungstenite::tungstenite::Message::Close(_)) | Err(_) => break,
                        Ok(_) => {}
                    }
                }
            }
            return;
        }
        let request = read_http_request(&mut stream);
        match request.name.as_str() {
            "session-start" => write_http(
                &mut stream,
                &reply_for(
                    &request,
                    json!({
                        "session_token": SESSION_TEXT,
                        "scopes": ["state-read", "state-operate"],
                        "expires_at": TIMESTAMP_TEXT,
                    }),
                ),
            ),
            "connection-pass" => write_http(
                &mut stream,
                &reply_for(
                    &request,
                    json!({"pass": PASS_TEXT, "expires_at": TIMESTAMP_TEXT}),
                ),
            ),
            _ => {
                let id = request.id.clone().expect("command id");
                let count = {
                    let mut list = ids_for_server.lock().expect("ids");
                    list.push(id);
                    list.len()
                };
                if count == 1 {
                    let _ = drop_tx.send(());
                    let receiver = dropped_rx.lock().expect("dropped receiver");
                    let _ = receiver.recv_timeout(WAIT);
                    drop(receiver);
                    drop(stream);
                } else {
                    let receiver = reconnected_rx.lock().expect("reconnected receiver");
                    let _ = receiver.recv_timeout(WAIT);
                    drop(receiver);
                    write_http(&mut stream, &reply_for(&request, json!({"cursor": 2})));
                }
            }
        }
    });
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
    let ids = ids.lock().expect("ids").clone();
    assert_eq!(ids, vec!["cmd-send".to_string(), "cmd-send".to_string()]);
    assert!(attempts.load(Ordering::SeqCst) >= 2);
    client.shutdown().expect("shutdown");
}

#[test]
fn b145_other_command_ends_when_the_connection_drops() {
    let (drop_tx, drop_rx) = mpsc::channel::<()>();
    let drop_rx = Arc::new(Mutex::new(drop_rx));
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let release_rx = Arc::new(Mutex::new(release_rx));
    let ids = Arc::new(Mutex::new(Vec::<String>::new()));
    let ids_for_server = Arc::clone(&ids);
    let base = spawn_scripted(move |mut stream| {
        if peek_request_line(&stream).starts_with("GET /v1/socket") {
            let ws = accept_websocket(stream);
            let receiver = drop_rx.lock().expect("drop receiver");
            let _ = receiver.recv_timeout(WAIT);
            drop(receiver);
            drop(ws);
            return;
        }
        let request = read_http_request(&mut stream);
        match request.name.as_str() {
            "session-start" => write_http(
                &mut stream,
                &reply_for(
                    &request,
                    json!({
                        "session_token": SESSION_TEXT,
                        "scopes": ["state-read", "state-operate"],
                        "expires_at": TIMESTAMP_TEXT,
                    }),
                ),
            ),
            "connection-pass" => write_http(
                &mut stream,
                &reply_for(
                    &request,
                    json!({"pass": PASS_TEXT, "expires_at": TIMESTAMP_TEXT}),
                ),
            ),
            _ => {
                ids_for_server
                    .lock()
                    .expect("ids")
                    .push(request.id.clone().expect("command id"));
                let _ = drop_tx.send(());
                let receiver = release_rx.lock().expect("release receiver");
                let _ = receiver.recv_timeout(WAIT);
                drop(receiver);
            }
        }
    });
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
        ids.lock().expect("ids").clone(),
        vec!["cmd-other".to_string()]
    );
    let _ = release_tx.send(());
    client.shutdown().expect("shutdown");
}
