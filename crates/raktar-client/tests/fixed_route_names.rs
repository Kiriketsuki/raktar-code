//! Client tests for the fixed route envelope names.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use raktar_client::HttpClient;
use raktar_wire::{
    CONNECTION_PASS, ENVIRONMENT_CARD_REQUEST, Envelope, EnvelopeKind, SESSION_START, StartupToken,
    decode_http, encode_http,
};
use serde_json::{Value, json};

const HOST: &str = "127.0.0.1";
const WAIT: Duration = Duration::from_secs(10);
const TIMESTAMP_TEXT: &str = "2026-12-22T00:00:00Z";
const PASS_TEXT: &str = "pass-one";
const SESSION_TEXT: &str = "session-one";

fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("test runtime")
        .block_on(future)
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

fn read_http_request(stream: &mut TcpStream) -> (String, Vec<u8>) {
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
    let target = head
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .expect("request target")
        .to_string();
    let content_length = head
        .lines()
        .filter_map(|line| line.split_once(':'))
        .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, value)| value.trim().parse::<usize>().ok())
        .unwrap_or(0);
    while raw.len() < header_end + content_length {
        let count = stream.read(&mut buffer).expect("read body");
        assert!(count > 0, "request body ended early");
        raw.extend_from_slice(&buffer[..count]);
    }
    (
        target,
        raw[header_end..header_end + content_length].to_vec(),
    )
}

fn write_http(stream: &mut TcpStream, body: &[u8]) {
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes()).expect("write head");
    stream.write_all(body).expect("write body");
    stream.flush().expect("flush response");
}

fn reply_named(name: &str, id: Option<String>, payload: Value) -> Vec<u8> {
    let envelope = Envelope::new(EnvelopeKind::Reply, id, name, payload).expect("reply envelope");
    encode_http(&envelope).expect("encode reply")
}

fn serve_fixed_route_request(mut stream: TcpStream, seen: mpsc::Sender<(String, String)>) {
    let (target, body) = read_http_request(&mut stream);
    let (name, id, payload) = match target.as_str() {
        "/v1/environment/card" => (
            ENVIRONMENT_CARD_REQUEST.to_string(),
            None,
            json!({"environment_identity": "env-1", "protocol_version": 1}),
        ),
        "/v1/session/start" | "/v1/session/pass" => {
            let envelope = decode_http(&body).expect("request envelope");
            let payload = if target == "/v1/session/start" {
                json!({
                    "session_token": SESSION_TEXT,
                    "scopes": ["state-read"],
                    "expires_at": TIMESTAMP_TEXT,
                })
            } else {
                json!({"pass": PASS_TEXT, "expires_at": TIMESTAMP_TEXT})
            };
            (envelope.name, envelope.id, payload)
        }
        other => panic!("unexpected route {other}"),
    };
    seen.send((target, name.clone())).expect("report request");
    write_http(&mut stream, &reply_named(&name, id, payload));
}

#[test]
fn fixed_route_calls_use_the_operation_envelope_names() {
    let (seen_tx, seen_rx) = mpsc::channel();
    let base = spawn_scripted(move |stream| {
        serve_fixed_route_request(stream, seen_tx.clone());
    });
    let client = HttpClient::new(&base).expect("http client");
    let (card, session, pass) = block_on(async {
        let card = client.environment_card().await.expect("environment card");
        let session = client
            .start_session(&StartupToken::new("startup-token"))
            .await
            .expect("session start");
        let pass = client
            .request_pass(&session.session_token)
            .await
            .expect("pass request");
        (card, session, pass)
    });
    assert_eq!(card["protocol_version"], 1);
    assert_eq!(session.session_token.expose(), SESSION_TEXT);
    assert_eq!(pass.pass.expose(), PASS_TEXT);
    let card_request = seen_rx.recv_timeout(WAIT).expect("card request");
    let start_request = seen_rx.recv_timeout(WAIT).expect("session request");
    let pass_request = seen_rx.recv_timeout(WAIT).expect("pass request");
    assert_eq!(card_request.0, "/v1/environment/card");
    assert_eq!(card_request.1, ENVIRONMENT_CARD_REQUEST);
    assert_eq!(
        start_request,
        ("/v1/session/start".to_string(), SESSION_START.to_string())
    );
    assert_eq!(
        pass_request,
        ("/v1/session/pass".to_string(), CONNECTION_PASS.to_string())
    );
}
