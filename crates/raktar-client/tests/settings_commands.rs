mod common;

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use common::start_real_client;
use raktar_client::{
    BindingProblem, BindingReply, BindingRule, ClientErrorKind, HttpClient,
    ServerSettingsResetReply, ServerSettingsView,
};
use raktar_wire::{
    Envelope, EnvelopeKind, ErrorReason, ErrorTag, KEYBOARD_BINDING_RESET, KEYBOARD_BINDING_SAVE,
    SERVER_SETTINGS_RESET, SERVER_SETTINGS_SAVE, SETTINGS_FILE_NOT_REJECTED, SessionToken,
    decode_http, encode_http,
};
use serde_json::{Value, json};

const LOOPBACK_HOST: &str = "127.0.0.1";
const EXCHANGE_WAIT: Duration = Duration::from_secs(5);
const THREAD_ACTION: &str = "new_thread";
const THREAD_CONDITION: &str = "terminal_not_focused";
const PRIMARY_CHORD: &str = "primary+n";
const THREAD_OTHER_CHORD: &str = "primary+m";
const OTHER_ACTION: &str = "other";
const OTHER_CHORD: &str = "primary+o";
const PROBLEM_MESSAGE: &str = "binding rule for action stop_work is not readable: chord.";
const SESSION_TOKEN_VALUE: &str = "session-token";
const RESET_SERVER_LABEL: &str = "settings-reset-not-rejected";
const RESET_CMD_OK: &str = "cmd-5";
const RESET_CMD_BAD: &str = "cmd-6";
const RESET_CMD_REFUSED: &str = "cmd-7";
const RESET_CURSOR: i64 = 4;

struct Exchange {
    name: &'static str,
    payload: Value,
    reply: Value,
}

fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("test runtime")
        .block_on(future)
}

fn read_request(stream: &mut std::net::TcpStream) -> Envelope {
    let mut raw = Vec::new();
    let mut buffer = [0_u8; 1024];
    let header_end = loop {
        let count = stream.read(&mut buffer).expect("read request");
        assert!(count > 0, "request ended early");
        raw.extend_from_slice(&buffer[..count]);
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

fn spawn_scripted_server(
    exchanges: Vec<Exchange>,
) -> (String, mpsc::Receiver<()>, thread::JoinHandle<()>) {
    let listener = TcpListener::bind((LOOPBACK_HOST, 0)).expect("bind scripted server");
    let port = listener.local_addr().expect("local addr").port();
    let (done_tx, done_rx) = mpsc::channel();
    let handle = thread::spawn(move || {
        for exchange in exchanges {
            let (mut stream, _) = listener.accept().expect("accept");
            let request = read_request(&mut stream);
            assert_eq!(request.kind, EnvelopeKind::Command);
            assert_eq!(request.name, exchange.name);
            assert_eq!(request.payload, exchange.payload);
            let reply = Envelope::new(
                EnvelopeKind::Reply,
                request.id,
                exchange.name,
                exchange.reply,
            )
            .expect("reply envelope");
            let body = encode_http(&reply).expect("encode reply");
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            stream.write_all(head.as_bytes()).expect("write head");
            stream.write_all(&body).expect("write body");
            stream.flush().expect("flush");
            done_tx.send(()).expect("report exchange");
        }
    });
    (format!("http://{LOOPBACK_HOST}:{port}"), done_rx, handle)
}

fn wait_exchanges(done_rx: &mpsc::Receiver<()>, count: usize, handle: thread::JoinHandle<()>) {
    for _ in 0..count {
        done_rx
            .recv_timeout(EXCHANGE_WAIT)
            .expect("scripted exchange completed");
    }
    handle.join().expect("scripted server thread");
}

fn rule(action: &str, chord: &str, condition: Option<&str>) -> BindingRule {
    BindingRule {
        action: action.to_string(),
        chord: chord.to_string(),
        condition: condition.map(str::to_string),
    }
}

fn rule_json(action: &str, chord: &str, condition: Option<&str>) -> Value {
    match condition {
        Some(condition) => json!({"action": action, "chord": chord, "condition": condition}),
        None => json!({"action": action, "chord": chord}),
    }
}

#[test]
fn client_settings_calls_use_command_route_names_and_payload_fields() {
    let save_reply = json!({"cursor": 1, "settings": {"display_name": "Work Desk"}});
    let exchanges = vec![
        Exchange {
            name: SERVER_SETTINGS_SAVE,
            payload: json!({"display_name": "Work Desk"}),
            reply: save_reply.clone(),
        },
        Exchange {
            name: SERVER_SETTINGS_SAVE,
            payload: json!({}),
            reply: save_reply.clone(),
        },
    ];
    let (base, done_rx, handle) = spawn_scripted_server(exchanges);
    block_on(async {
        let client = HttpClient::new(&base).expect("http client");
        let session = SessionToken::new("session-token");
        let saved = client
            .save_server_settings(&session, "cmd-1", Some("Work Desk"))
            .await
            .expect("server settings save");
        assert_eq!(saved, save_reply);
        let omitted = client
            .save_server_settings(&session, "cmd-2", None)
            .await
            .expect("server settings omission");
        assert_eq!(omitted, save_reply);
    });
    wait_exchanges(&done_rx, 2, handle);
}

#[test]
fn client_keyboard_binding_save_sends_and_reads_new_reply_form() {
    let binding = rule(THREAD_ACTION, THREAD_OTHER_CHORD, Some(THREAD_CONDITION));
    let default = rule(THREAD_ACTION, PRIMARY_CHORD, Some(THREAD_CONDITION));
    let other = rule(OTHER_ACTION, OTHER_CHORD, None);
    let saved_json = rule_json(THREAD_ACTION, THREAD_OTHER_CHORD, Some(THREAD_CONDITION));
    let problem = json!({
        "kind": "unreadable-rule",
        "place": 1,
        "message": PROBLEM_MESSAGE,
    });
    let reply = json!({
        "cursor": 2,
        "effective": [saved_json.clone(), rule_json(THREAD_ACTION, PRIMARY_CHORD, Some(THREAD_CONDITION))],
        "problems": [problem],
    });
    let exchange = Exchange {
        name: KEYBOARD_BINDING_SAVE,
        payload: json!({"binding": saved_json, "replaced_binding": rule_json(OTHER_ACTION, OTHER_CHORD, None)}),
        reply: reply.clone(),
    };
    let (base, done_rx, handle) = spawn_scripted_server(vec![exchange]);
    let result = block_on(async {
        let client = HttpClient::new(&base).expect("http client");
        let session = SessionToken::new("session-token");
        client
            .save_keyboard_binding(&session, "cmd-3", &binding, Some(&other))
            .await
    });
    assert_eq!(
        result.expect("keyboard binding save"),
        BindingReply {
            cursor: 2,
            effective: vec![binding, default],
            problems: vec![BindingProblem {
                kind: "unreadable-rule".to_string(),
                place: 1,
                message: PROBLEM_MESSAGE.to_string(),
            }],
        }
    );
    wait_exchanges(&done_rx, 1, handle);
}

#[test]
fn client_keyboard_binding_reset_sends_and_reads_new_reply_form() {
    let default = rule(THREAD_ACTION, PRIMARY_CHORD, Some(THREAD_CONDITION));
    let binding = rule(THREAD_ACTION, THREAD_OTHER_CHORD, Some(THREAD_CONDITION));
    let default_json = rule_json(THREAD_ACTION, PRIMARY_CHORD, Some(THREAD_CONDITION));
    let saved_json = rule_json(THREAD_ACTION, THREAD_OTHER_CHORD, Some(THREAD_CONDITION));
    let reply = json!({"cursor": 3, "effective": [default_json.clone()], "problems": []});
    let exchange = Exchange {
        name: KEYBOARD_BINDING_RESET,
        payload: json!({"default_binding": default_json, "replaced_binding": saved_json}),
        reply: reply.clone(),
    };
    let (base, done_rx, handle) = spawn_scripted_server(vec![exchange]);
    let result = block_on(async {
        let client = HttpClient::new(&base).expect("http client");
        let session = SessionToken::new("session-token");
        client
            .reset_keyboard_binding(&session, "cmd-4", &default, &binding)
            .await
    });
    assert_eq!(
        result.expect("keyboard binding reset"),
        BindingReply {
            cursor: 3,
            effective: vec![default],
            problems: Vec::new(),
        }
    );
    wait_exchanges(&done_rx, 1, handle);
}

#[test]
fn b175_b181_client_server_settings_reset_sends_empty_object_and_reads_reply() {
    let reply = json!({"cursor": RESET_CURSOR, "settings": {"display_name": ""}});
    let exchange = Exchange {
        name: SERVER_SETTINGS_RESET,
        payload: json!({}),
        reply,
    };
    let (base, done_rx, handle) = spawn_scripted_server(vec![exchange]);
    let result = block_on(async {
        let client = HttpClient::new(&base).expect("http client");
        let session = SessionToken::new(SESSION_TOKEN_VALUE);
        client.reset_server_settings(&session, RESET_CMD_OK).await
    });
    assert_eq!(
        result.expect("server settings reset"),
        ServerSettingsResetReply {
            cursor: RESET_CURSOR,
            settings: ServerSettingsView {
                display_name: String::new(),
                problem: None,
            },
        }
    );
    wait_exchanges(&done_rx, 1, handle);
}

#[test]
fn e26_client_server_settings_reset_rejects_malformed_reply() {
    let exchange = Exchange {
        name: SERVER_SETTINGS_RESET,
        payload: json!({}),
        reply: json!({"cursor": "bad"}),
    };
    let (base, done_rx, handle) = spawn_scripted_server(vec![exchange]);
    let result = block_on(async {
        let client = HttpClient::new(&base).expect("http client");
        let session = SessionToken::new(SESSION_TOKEN_VALUE);
        client.reset_server_settings(&session, RESET_CMD_BAD).await
    });
    let error = result.expect_err("malformed reset reply must fail");
    assert_eq!(error.kind(), &ClientErrorKind::Protocol);
    wait_exchanges(&done_rx, 1, handle);
}

#[test]
fn a50_e25_connection_client_server_settings_reset_returns_not_rejected_against_real_server() {
    let (_server, client) = start_real_client(RESET_SERVER_LABEL);
    let error = block_on(client.reset_server_settings(RESET_CMD_REFUSED))
        .expect_err("reset without rejected file must fail");
    let refusal = error.refusal().expect("server refusal");
    assert_eq!(refusal.tag, ErrorTag::Conflict);
    assert_eq!(
        refusal.reason,
        Some(ErrorReason::Other(SETTINGS_FILE_NOT_REJECTED.to_string()))
    );
    client.shutdown().expect("shutdown");
}
