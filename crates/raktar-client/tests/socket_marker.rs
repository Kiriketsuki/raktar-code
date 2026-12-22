use std::net::TcpListener;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use raktar_client::{CatchUp, Socket};
use raktar_wire::{
    ConnectionPass, Envelope, EnvelopeKind, Marker, SubscribeRequest, decode_socket, encode_socket,
};
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;

const HOST: &str = "127.0.0.1";
const WAIT: Duration = Duration::from_secs(10);
const PASS_TEXT: &str = "pass-marker";

fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("test runtime")
        .block_on(future)
}

fn frame(kind: EnvelopeKind, id: &str, name: &str, payload: Value) -> Envelope {
    Envelope::new(kind, Some(id.to_string()), name, payload).expect("envelope")
}

fn serve_subscription<F>(reply: F) -> (String, mpsc::Receiver<(Option<String>, String, Value)>)
where
    F: FnOnce() -> Vec<Envelope> + Send + 'static,
{
    let listener = TcpListener::bind((HOST, 0)).expect("bind scripted server");
    let port = listener.local_addr().expect("local addr").port();
    let (seen_tx, seen_rx) = mpsc::channel();
    thread::spawn(move || {
        let (stream, _) = listener.accept().expect("accept connection");
        let mut ws = tokio_tungstenite::tungstenite::accept(stream).expect("accept websocket");
        let Message::Text(text) = ws.read().expect("read subscribe") else {
            panic!("expected a text subscribe frame");
        };
        let envelope = decode_socket(text.as_bytes()).expect("decode subscribe");
        seen_tx
            .send((envelope.id, envelope.name, envelope.payload))
            .expect("report subscribe");
        for reply_frame in reply() {
            let bytes = encode_socket(&reply_frame).expect("encode reply frame");
            let text = String::from_utf8(bytes).expect("utf8 reply frame");
            ws.send(Message::Text(text.into()))
                .expect("send reply frame");
        }
        ws.flush().expect("flush reply frames");
        // Hold the scripted socket open until the client ends. The read result does not matter.
        let _ = ws.read();
    });
    (format!("http://{HOST}:{port}"), seen_rx)
}

#[test]
fn b119_b143_b147_catalog_subscribe_sets_wait_for_marker_and_reports_replay_marker() {
    let (base, seen) = serve_subscription(|| {
        vec![
            frame(
                EnvelopeKind::Update,
                "sub-cat",
                "catalog",
                json!({"cursor": 7}),
            ),
            frame(
                EnvelopeKind::Marker,
                "sub-cat",
                "catalog",
                json!({"cursor": 7}),
            ),
        ]
    });
    let request = SubscribeRequest {
        wait_for_marker: Some(true),
        ..SubscribeRequest::default()
    };
    let catch_up = block_on(async {
        tokio::time::timeout(WAIT, async {
            let pass = ConnectionPass::new(PASS_TEXT);
            let mut socket = Socket::open(&base, &pass).await.expect("open socket");
            socket
                .subscribe("sub-cat", "catalog", &request)
                .await
                .expect("send subscribe");
            socket
                .receive_until_marker("sub-cat")
                .await
                .expect("receive catch up")
        })
        .await
        .expect("catalog marker wait timed out")
    });
    assert_eq!(catch_up.marker, Marker { cursor: Some(7) });
    assert_eq!(catch_up.frames.len(), 1);
    assert_eq!(catch_up.frames[0].kind, EnvelopeKind::Update);
    assert_eq!(catch_up.frames[0].payload["cursor"], 7);
    let (id, name, payload) = seen.recv_timeout(WAIT).expect("seen subscribe");
    assert_eq!(id.as_deref(), Some("sub-cat"));
    assert_eq!(name, "catalog");
    assert_eq!(payload, json!({"wait_for_marker": true}));
}

#[test]
fn b120_b145_b147_thread_subscribe_sets_wait_for_marker_and_reports_bare_marker() {
    let (base, seen) = serve_subscription(|| {
        vec![
            frame(
                EnvelopeKind::Snapshot,
                "sub-thread",
                "thread",
                json!({"cursor": 3, "projection": {}}),
            ),
            frame(EnvelopeKind::Marker, "sub-thread", "thread", json!({})),
        ]
    });
    let request = SubscribeRequest {
        thread_id: Some("thread-1".into()),
        wait_for_marker: Some(true),
        ..SubscribeRequest::default()
    };
    let catch_up: CatchUp = block_on(async {
        tokio::time::timeout(WAIT, async {
            let pass = ConnectionPass::new(PASS_TEXT);
            let mut socket = Socket::open(&base, &pass).await.expect("open socket");
            socket
                .subscribe("sub-thread", "thread", &request)
                .await
                .expect("send subscribe");
            socket
                .receive_until_marker("sub-thread")
                .await
                .expect("receive catch up")
        })
        .await
        .expect("thread marker wait timed out")
    });
    assert_eq!(catch_up.marker, Marker { cursor: None });
    assert_eq!(catch_up.frames.len(), 1);
    assert_eq!(catch_up.frames[0].kind, EnvelopeKind::Snapshot);
    let (id, name, payload) = seen.recv_timeout(WAIT).expect("seen subscribe");
    assert_eq!(id.as_deref(), Some("sub-thread"));
    assert_eq!(name, "thread");
    assert_eq!(
        payload,
        json!({"thread_id": "thread-1", "wait_for_marker": true})
    );
}
