//! Subscription calls against a scripted server and catalog resume against the real server.

use std::net::TcpStream;
use std::sync::mpsc;
use std::time::Instant;

mod common;

use common::{
    TIMESTAMP_TEXT, TestWebSocket, WAIT, accept_environment_handshake, accept_websocket,
    answer_http, peek_request_line, read_envelope, send_envelope, spawn_scripted, start_client,
    start_server, wait_connected,
};
use raktar_client::{
    CatalogAction, CatalogEvent, CatalogPhase, CatalogStreamEvent, CatalogView, CatchUp,
    HttpClient, Socket, ThreadStreamEvent,
};
use raktar_wire::{
    CatalogSnapshot, CatalogUpdate, Envelope, EnvelopeKind, SERVER_SETTINGS_SAVE, SessionToken,
    SubscribeRequest,
};
use serde_json::json;

fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("test runtime")
        .block_on(future)
}

fn spawn_thread_stream_server() -> (String, mpsc::Receiver<Envelope>, mpsc::Receiver<Envelope>) {
    let (seen_tx, seen_rx) = mpsc::channel::<Envelope>();
    let (unsub_tx, unsub_rx) = mpsc::channel::<Envelope>();
    let base = spawn_scripted(move |mut stream| {
        if peek_request_line(&stream).starts_with("GET /v1/socket") {
            serve_thread_stream(stream, &seen_tx, &unsub_tx);
        } else {
            answer_http(&mut stream);
        }
    });
    (base, seen_rx, unsub_rx)
}

fn serve_thread_stream(
    stream: TcpStream,
    seen_tx: &mpsc::Sender<Envelope>,
    unsub_tx: &mpsc::Sender<Envelope>,
) {
    let mut ws: TestWebSocket = accept_websocket(stream);
    let _ = accept_environment_handshake(&mut ws);
    let subscribe = read_envelope(&mut ws);
    let _ = seen_tx.send(subscribe.clone());
    let id = subscribe.id.clone().expect("subscription id");
    let snapshot = Envelope::new(
        EnvelopeKind::Snapshot,
        Some(id.clone()),
        "thread",
        json!({"cursor": 5, "projection": {"messages": []}}),
    )
    .expect("snapshot");
    send_envelope(&mut ws, &snapshot);
    let marker =
        Envelope::new(EnvelopeKind::Marker, Some(id.clone()), "thread", json!({})).expect("marker");
    send_envelope(&mut ws, &marker);
    let update = Envelope::new(
        EnvelopeKind::Update,
        Some(id.clone()),
        "thread",
        json!({"cursor": 6, "text_chunk": {
            "target_kind": "message",
            "target_id": "m1",
            "offset": 0,
            "chunk": "hello",
            "recorded_at": TIMESTAMP_TEXT,
        }}),
    )
    .expect("update");
    send_envelope(&mut ws, &update);
    let unknown = Envelope::new(
        EnvelopeKind::Update,
        Some(id),
        "thread",
        json!({"cursor": 7, "event": {"type": "future.kind"}}),
    )
    .expect("unknown update");
    send_envelope(&mut ws, &unknown);
    let unsubscribe = read_envelope(&mut ws);
    let _ = unsub_tx.send(unsubscribe);
}

#[test]
fn thread_subscription_streams_snapshot_marker_and_updates_and_unsubscribes() {
    let (base, seen_rx, unsub_rx) = spawn_thread_stream_server();
    let (client, updates) = start_client(base);
    wait_connected(&updates);
    let mut subscription = client
        .subscribe_thread("thread-1", None, true)
        .expect("subscribe thread");
    assert!(subscription.id().starts_with("sub-"));
    let subscribed = seen_rx.recv_timeout(WAIT).expect("subscribe frame");
    assert_eq!(subscribed.kind, EnvelopeKind::Subscribe);
    assert_eq!(subscribed.name, "thread");
    assert_eq!(
        subscribed.payload,
        json!({"thread_id": "thread-1", "stream_text": true, "wait_for_marker": true})
    );
    let events = block_on(collect_thread_events(&mut subscription));
    assert!(matches!(events[0], ThreadStreamEvent::Snapshot(ref s) if s.cursor == 5));
    assert_eq!(events[1], ThreadStreamEvent::Marker);
    assert!(matches!(events[2], ThreadStreamEvent::Update(ref u) if u.cursor == 6));
    assert!(matches!(events[3], ThreadStreamEvent::Update(ref u) if u.cursor == 7));
    subscription.unsubscribe().expect("unsubscribe");
    let unsubscribe = unsub_rx.recv_timeout(WAIT).expect("unsubscribe frame");
    assert_eq!(unsubscribe.kind, EnvelopeKind::Unsubscribe);
    assert_eq!(unsubscribe.name, "thread");
    client.shutdown().expect("shutdown");
}

async fn collect_thread_events(
    subscription: &mut raktar_client::Subscription<ThreadStreamEvent>,
) -> Vec<ThreadStreamEvent> {
    let mut events = Vec::new();
    for _ in 0..4 {
        let event = tokio::time::timeout(WAIT, subscription.next())
            .await
            .expect("event wait")
            .expect("event");
        events.push(event);
    }
    events
}

#[test]
fn catalog_subscription_asks_for_the_marker_and_decodes_its_cursor() {
    let (seen_tx, seen_rx) = mpsc::channel::<Envelope>();
    let base = spawn_scripted(move |mut stream| {
        if peek_request_line(&stream).starts_with("GET /v1/socket") {
            let mut ws = accept_websocket(stream);
            let _ = accept_environment_handshake(&mut ws);
            let subscribe = read_envelope(&mut ws);
            let _ = seen_tx.send(subscribe.clone());
            let id = subscribe.id.clone().expect("subscription id");
            let snapshot = Envelope::new(
                EnvelopeKind::Snapshot,
                Some(id.clone()),
                "catalog",
                json!({"cursor": 3, "projects": [], "threads": [], "retired_threads": []}),
            )
            .expect("snapshot");
            send_envelope(&mut ws, &snapshot);
            let marker = Envelope::new(EnvelopeKind::Marker, Some(id), "catalog", json!({}))
                .expect("marker");
            send_envelope(&mut ws, &marker);
        } else {
            answer_http(&mut stream);
        }
    });
    let (client, updates) = start_client(base);
    wait_connected(&updates);
    let mut subscription = client.subscribe_catalog(None).expect("subscribe catalog");
    let subscribed = seen_rx.recv_timeout(WAIT).expect("subscribe frame");
    assert_eq!(subscribed.name, "catalog");
    assert_eq!(subscribed.payload, json!({"wait_for_marker": true}));
    let (snapshot, marker) = block_on(async {
        let snapshot = tokio::time::timeout(WAIT, subscription.next())
            .await
            .expect("snapshot wait")
            .expect("snapshot");
        let marker = tokio::time::timeout(WAIT, subscription.next())
            .await
            .expect("marker wait")
            .expect("marker");
        (snapshot, marker)
    });
    assert!(matches!(snapshot, CatalogStreamEvent::Snapshot(ref s) if s.cursor == 3));
    assert_eq!(marker, CatalogStreamEvent::Marker(None));
    client.shutdown().expect("shutdown");
}

fn catalog_request(cursor: Option<u64>) -> SubscribeRequest {
    SubscribeRequest {
        cursor,
        thread_id: None,
        stream_text: None,
        wait_for_marker: Some(true),
    }
}

async fn open_catalog_socket(
    base: &str,
    session: &SessionToken,
    id: &str,
    cursor: Option<u64>,
) -> (Socket, CatchUp) {
    let pass = HttpClient::new(base)
        .expect("http client")
        .request_pass(session)
        .await
        .expect("pass")
        .pass;
    let mut socket = Socket::open(base, &pass).await.expect("catalog socket");
    socket
        .subscribe(id, "catalog", &catalog_request(cursor))
        .await
        .expect("subscribe");
    let catch = tokio::time::timeout(WAIT, socket.receive_until_marker(id))
        .await
        .expect("catch up wait")
        .expect("catch up");
    (socket, catch)
}

fn view_from_snapshot(t0: Instant, catch: &CatchUp) -> CatalogView {
    let snapshot: CatalogSnapshot = catch
        .frames
        .first()
        .and_then(|frame| serde_json::from_value(frame.payload.clone()).ok())
        .expect("catalog snapshot");
    let (mut view, _) = CatalogView::new().apply(CatalogEvent::ViewOpened, t0);
    let (next, _) = view.apply(
        CatalogEvent::Snapshot {
            snapshot,
            server_version: "test".to_string(),
            migration_head: Some(1),
        },
        t0,
    );
    view = next;
    let (next, _) = view.apply(CatalogEvent::Marker(None), t0);
    next
}

async fn send_display_name(http: &HttpClient, session: &SessionToken, id: &str, name: &str) {
    http.send_command(
        session,
        id,
        SERVER_SETTINGS_SAVE,
        json!({"display_name": name}),
    )
    .await
    .expect("command");
}

fn decode_catalog_update(payload: serde_json::Value) -> CatalogUpdate {
    serde_json::from_value(payload).expect("catalog update")
}

#[test]
fn catalog_resume_after_socket_drop_has_no_gap_and_no_duplicate() {
    let (_server, base, startup) = start_server("resume");
    let t0 = Instant::now();
    block_on(async {
        let http = HttpClient::new(&base).expect("http client");
        let session = http
            .start_session(&startup)
            .await
            .expect("session")
            .session_token;
        let (mut socket, catch) = open_catalog_socket(&base, &session, "sub-1", None).await;
        assert_eq!(catch.marker.cursor, None);
        let mut view = view_from_snapshot(t0, &catch);
        // The server commits provider ready records at start before this snapshot.
        let baseline = view.cursor().expect("snapshot cursor");
        send_display_name(&http, &session, "cmd-1", "First").await;
        let update = decode_catalog_update(socket.receive().await.expect("first update").payload);
        assert_eq!(update.cursor, baseline + 1);
        let (next, action) = view.apply(CatalogEvent::Update(update), t0);
        view = next;
        assert_eq!(action, CatalogAction::None);
        assert_eq!(view.cursor(), Some(baseline + 1));
        drop(socket);

        send_display_name(&http, &session, "cmd-2", "Second").await;
        let (_, catch) = open_catalog_socket(&base, &session, "sub-2", view.cursor()).await;
        assert_eq!(catch.marker.cursor, Some(baseline + 2));
        assert_eq!(catch.frames.len(), 1, "expected only the missed update");
        let missed = decode_catalog_update(catch.frames[0].payload.clone());
        assert_eq!(missed.cursor, baseline + 2);
        let (next, _) = view.apply(CatalogEvent::Update(missed), t0);
        view = next;
        let (next, _) = view.apply(CatalogEvent::Marker(Some(baseline + 2)), t0);
        view = next;
        assert_eq!(view.cursor(), Some(baseline + 2));
        assert_eq!(view.phase(), CatalogPhase::Live);
    });
}
