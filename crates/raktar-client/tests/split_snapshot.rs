//! Split snapshot join tests of spec 02 A41 and A42 on the client side.

use std::time::Instant;

mod common;

use common::{
    TestWebSocket, WAIT, accept_environment_handshake, accept_websocket, answer_http,
    peek_request_line, read_envelope, send_envelope, spawn_scripted, start_client, wait_connected,
};
use raktar_client::{
    CatalogEvent, CatalogPhase, CatalogStreamEvent, CatalogView, CatchUp, HttpClient, Socket,
    ThreadStreamEvent,
};
use raktar_wire::{
    CatalogSnapshot, Envelope, EnvelopeKind, SnapshotSplitter, SubscribeRequest, ThreadSnapshot,
};
use serde_json::{Value, json};

const SNAPSHOT_ROW_COUNT: usize = 50;
const SNAPSHOT_TITLE_BYTES: usize = 100 * 1024;
const SNAPSHOT_TEXT_BYTES: usize = 9 * 1024 * 1024;

fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("test runtime")
        .block_on(future)
}

fn large_catalog_snapshot() -> CatalogSnapshot {
    let project_title = format!("project-title-{}", "p".repeat(SNAPSHOT_TITLE_BYTES));
    let thread_title = format!("thread-title-{}", "t".repeat(SNAPSHOT_TITLE_BYTES));
    let projects = (0..SNAPSHOT_ROW_COUNT)
        .map(|index| json!({"id": format!("project-{index}"), "title": project_title}))
        .collect();
    let threads = (0..SNAPSHOT_ROW_COUNT)
        .map(|index| json!({"id": format!("thread-{index}"), "title": thread_title}))
        .collect();
    CatalogSnapshot {
        cursor: 7,
        projects,
        threads,
        retired_threads: Vec::new(),
    }
}

fn split_frames(envelope: &Envelope) -> Vec<Envelope> {
    let mut splitter = SnapshotSplitter::new(envelope)
        .expect("splitter")
        .expect("snapshot above the frame limit splits");
    let mut frames = Vec::new();
    while let Some(frame) = splitter.next_part().expect("next part") {
        frames.push(frame);
    }
    assert!(frames.len() >= 2);
    frames
}

fn send_split_snapshot(ws: &mut TestWebSocket, id: &str, name: &str, payload: Value) {
    let envelope = Envelope::new(EnvelopeKind::Snapshot, Some(id.to_string()), name, payload)
        .expect("snapshot envelope");
    for frame in split_frames(&envelope) {
        send_envelope(ws, &frame);
    }
}

fn marker(id: &str, name: &str) -> Envelope {
    Envelope::new(EnvelopeKind::Marker, Some(id.to_string()), name, json!({})).expect("marker")
}

fn send_catalog_snapshot_and_marker(
    ws: &mut TestWebSocket,
    id: &str,
    snapshot: &CatalogSnapshot,
    update_cursor: Option<u64>,
) {
    let payload = serde_json::to_value(snapshot).expect("snapshot value");
    send_split_snapshot(ws, id, "catalog", payload);
    send_envelope(ws, &marker(id, "catalog"));
    if let Some(cursor) = update_cursor {
        let update = Envelope::new(
            EnvelopeKind::Update,
            Some(id.to_string()),
            "catalog",
            json!({"cursor": cursor}),
        )
        .expect("update");
        send_envelope(ws, &update);
    }
}

async fn next_catalog_event(
    subscription: &mut raktar_client::Subscription<CatalogStreamEvent>,
) -> CatalogStreamEvent {
    tokio::time::timeout(WAIT, subscription.next())
        .await
        .expect("event wait")
        .expect("event")
}

fn spawn_catalog_snapshot_server(
    snapshot: CatalogSnapshot,
    update_cursor: Option<u64>,
    with_environment: bool,
) -> String {
    spawn_scripted(move |mut stream| {
        if peek_request_line(&stream).starts_with("GET /v1/socket") {
            let mut ws = accept_websocket(stream);
            if with_environment {
                let _ = accept_environment_handshake(&mut ws);
            }
            let subscribe = read_envelope(&mut ws);
            let id = subscribe.id.expect("subscription id");
            send_catalog_snapshot_and_marker(&mut ws, &id, &snapshot, update_cursor);
        } else {
            answer_http(&mut stream);
        }
    })
}

fn spawn_thread_snapshot_server(payload: Value) -> String {
    spawn_scripted(move |mut stream| {
        if peek_request_line(&stream).starts_with("GET /v1/socket") {
            let mut ws = accept_websocket(stream);
            let _ = accept_environment_handshake(&mut ws);
            let subscribe = read_envelope(&mut ws);
            let id = subscribe.id.expect("subscription id");
            send_split_snapshot(&mut ws, &id, "thread", payload.clone());
            send_envelope(&mut ws, &marker(&id, "thread"));
        } else {
            answer_http(&mut stream);
        }
    })
}

fn assert_catalog_view_has_rows(snapshot: CatalogSnapshot) {
    let (mut view, _) = CatalogView::new().apply(CatalogEvent::ViewOpened, Instant::now());
    let (next, _) = view.apply(
        CatalogEvent::Snapshot {
            snapshot,
            server_version: "test".to_string(),
            migration_head: Some(1),
        },
        Instant::now(),
    );
    view = next;
    let (next, _) = view.apply(CatalogEvent::Marker(None), Instant::now());
    view = next;
    assert_eq!(view.phase(), CatalogPhase::Live);
    assert_eq!(view.projects().len(), SNAPSHOT_ROW_COUNT);
    assert_eq!(view.threads().len(), SNAPSHOT_ROW_COUNT);
}

#[test]
fn a41_b192_client_joins_split_catalog_snapshot_with_every_row() {
    let snapshot = large_catalog_snapshot();
    let expected = snapshot.clone();
    let base = spawn_catalog_snapshot_server(snapshot.clone(), None, true);
    let (client, updates) = start_client(base);
    wait_connected(&updates);
    let mut subscription = client.subscribe_catalog(None).expect("subscribe catalog");
    let (snapshot_event, marker_event) = block_on(async {
        let snapshot_event = next_catalog_event(&mut subscription).await;
        let marker_event = next_catalog_event(&mut subscription).await;
        (snapshot_event, marker_event)
    });
    let CatalogStreamEvent::Snapshot(joined) = snapshot_event else {
        panic!("expected joined snapshot event");
    };
    assert_eq!(joined, expected);
    assert_eq!(joined.projects.len(), SNAPSHOT_ROW_COUNT);
    assert_eq!(joined.threads.len(), SNAPSHOT_ROW_COUNT);
    assert!(joined.projects.iter().all(|project| {
        project["title"]
            .as_str()
            .is_some_and(|title| title.starts_with("project-title-"))
    }));
    assert_eq!(marker_event, CatalogStreamEvent::Marker(None));
    assert_catalog_view_has_rows(joined);
    client.shutdown().expect("shutdown");
}

#[test]
fn a42_b184_b193_client_joins_split_catalog_before_marker_and_update() {
    let snapshot = large_catalog_snapshot();
    let expected = snapshot.clone();
    let update_cursor = snapshot.cursor + 1;
    let base = spawn_catalog_snapshot_server(snapshot.clone(), Some(update_cursor), true);
    let (client, updates) = start_client(base);
    wait_connected(&updates);
    let mut subscription = client.subscribe_catalog(None).expect("subscribe catalog");
    let events = block_on(async {
        let mut events = Vec::new();
        for _ in 0..3 {
            events.push(next_catalog_event(&mut subscription).await);
        }
        events
    });
    assert!(matches!(
        events.first(),
        Some(CatalogStreamEvent::Snapshot(joined)) if *joined == expected
    ));
    assert_eq!(events.get(1), Some(&CatalogStreamEvent::Marker(None)));
    assert!(matches!(
        events.get(2),
        Some(CatalogStreamEvent::Update(update)) if update.cursor == expected.cursor + 1
    ));
    client.shutdown().expect("shutdown");
}

#[test]
fn a42_b184_socket_receive_until_marker_joins_split_catalog_snapshot() {
    let snapshot = large_catalog_snapshot();
    let expected = serde_json::to_value(&snapshot).expect("snapshot value");
    let base = spawn_catalog_snapshot_server(snapshot.clone(), None, false);
    block_on(async {
        let http = HttpClient::new(&base).expect("http client");
        let session = http
            .start_session(&raktar_wire::StartupToken::new("startup-token"))
            .await
            .expect("session")
            .session_token;
        let pass = http.request_pass(&session).await.expect("pass").pass;
        let mut socket = Socket::open(&base, &pass).await.expect("socket");
        let request = SubscribeRequest {
            cursor: None,
            thread_id: None,
            stream_text: None,
            wait_for_marker: Some(true),
        };
        socket
            .subscribe("sub", "catalog", &request)
            .await
            .expect("subscribe");
        let catch: CatchUp = tokio::time::timeout(WAIT, socket.receive_until_marker("sub"))
            .await
            .expect("catch up wait")
            .expect("catch up");
        assert_eq!(catch.frames.len(), 1);
        assert_eq!(catch.frames[0].payload, expected);
        assert_eq!(catch.marker.cursor, None);
    });
}

#[test]
fn a42_b184_client_joins_split_thread_snapshot_with_runs_and_plans() {
    let projection = json!({
        "thread_id": "thread-1",
        "messages": [{"id": "message-1", "text": "m".repeat(SNAPSHOT_TEXT_BYTES)}],
        "runs": [{"id": "run-1", "attempts": [{"id": "attempt-1"}]}],
        "plans": [{"id": "plan-1", "steps": ["one", "two"]}]
    });
    let snapshot = ThreadSnapshot {
        cursor: 11,
        projection: projection.clone(),
        older_page_token: None,
        has_older_items: Some(true),
    };
    let server_payload = serde_json::to_value(&snapshot).expect("snapshot value");
    let base = spawn_thread_snapshot_server(server_payload);
    let (client, updates) = start_client(base);
    wait_connected(&updates);
    let mut subscription = client
        .subscribe_thread("thread-1", None, true)
        .expect("subscribe thread");
    let events = block_on(async {
        let mut events = Vec::new();
        for _ in 0..2 {
            events.push(
                tokio::time::timeout(WAIT, subscription.next())
                    .await
                    .expect("event wait")
                    .expect("event"),
            );
        }
        events
    });
    assert!(matches!(
        events.first(),
        Some(ThreadStreamEvent::Snapshot(joined))
            if joined.cursor == 11 && joined.projection == projection
    ));
    assert_eq!(events.get(1), Some(&ThreadStreamEvent::Marker));
    client.shutdown().expect("shutdown");
}
