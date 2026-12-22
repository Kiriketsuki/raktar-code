use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use raktar_client::{HttpClient, KeyboardBindingRule};
use raktar_wire::{
    Envelope, EnvelopeKind, KEYBOARD_BINDING_RESET, KEYBOARD_BINDING_SAVE, SERVER_SETTINGS_SAVE,
    SessionToken, decode_http, encode_http,
};
use serde_json::{Value, json};

const LOOPBACK_HOST: &str = "127.0.0.1";
const EXCHANGE_WAIT: Duration = Duration::from_secs(5);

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

#[test]
fn client_settings_calls_use_command_route_names_and_payload_fields() {
    let save_reply = json!({"cursor": 1, "settings": {"display_name": "Work Desk"}});
    let saved_binding_reply = json!({"cursor": 2, "binding": {
        "action": "new_thread",
        "chord": "primary+m",
        "condition": "terminal_not_focused",
    }});
    let reset_reply = json!({"cursor": 3, "binding": {
        "action": "new_thread",
        "chord": "primary+n",
        "condition": "terminal_not_focused",
    }});
    let binding = KeyboardBindingRule {
        action: "new_thread".to_string(),
        chord: "primary+m".to_string(),
        condition: Some("terminal_not_focused".to_string()),
    };
    let other = KeyboardBindingRule {
        action: "other".to_string(),
        chord: "primary+o".to_string(),
        condition: None,
    };
    let default = KeyboardBindingRule {
        action: "new_thread".to_string(),
        chord: "primary+n".to_string(),
        condition: Some("terminal_not_focused".to_string()),
    };
    let saved_rule = json!({
        "action": "new_thread",
        "chord": "primary+m",
        "condition": "terminal_not_focused",
    });
    let default_rule = json!({
        "action": "new_thread",
        "chord": "primary+n",
        "condition": "terminal_not_focused",
    });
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
        Exchange {
            name: KEYBOARD_BINDING_SAVE,
            payload: json!({
                "binding": saved_rule,
                "replaced_binding": {"action": "other", "chord": "primary+o"},
            }),
            reply: saved_binding_reply.clone(),
        },
        Exchange {
            name: KEYBOARD_BINDING_RESET,
            payload: json!({
                "default_binding": default_rule,
                "replaced_binding": saved_rule,
            }),
            reply: reset_reply.clone(),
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
        let bound = client
            .save_keyboard_binding(&session, "cmd-3", &binding, Some(&other))
            .await
            .expect("keyboard binding save");
        assert_eq!(bound, saved_binding_reply);
        let reset = client
            .reset_keyboard_binding(&session, "cmd-4", &default, &binding)
            .await
            .expect("keyboard binding reset");
        assert_eq!(reset, reset_reply);
    });
    for _ in 0..4 {
        done_rx
            .recv_timeout(EXCHANGE_WAIT)
            .expect("scripted exchange completed");
    }
    handle.join().expect("scripted server thread");
}
