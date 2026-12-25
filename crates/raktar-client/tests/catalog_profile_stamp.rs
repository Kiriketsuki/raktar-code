//! Tests for catalog snapshot profile stamps of spec 14 B12, B15, A6 and 01 B13.

mod common;

use std::net::TcpStream;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use common::{
    CARD_IDENTITY, accept_websocket, answer_http, block_on, peek_request_line, read_envelope,
    send_envelope, spawn_scripted, start_client, start_real_client, wait_connected,
};
use raktar_client::{
    CatalogAction, CatalogEvent, CatalogStreamEvent, CatalogView, ConnectionState, ProfileStamp,
    SNAPSHOT_RESUME_MAX_AGE, SnapshotStamp,
};
use raktar_wire::{CatalogSnapshot, Envelope, EnvelopeKind, EnvironmentPart, EnvironmentUpdate};
use serde_json::{Value, json};

const FIRST_VERSION: &str = "2.4.1";
const SECOND_VERSION: &str = "2.5.0";
const FIRST_MIGRATION: Option<i64> = Some(19);
const SECOND_MIGRATION: Option<i64> = Some(20);
const BASE_CURSOR: u64 = 12;
const ONE_SECOND: Duration = Duration::from_secs(1);
const TWELVE_HOURS: Duration = Duration::from_secs(12 * 3_600);
const SOCKET_PATH_PREFIX: &str = "GET /v1/socket";

fn environment_snapshot(
    id: &str,
    identity: &str,
    server_version: &str,
    migration_head: Option<i64>,
) -> Envelope {
    let mut profile = json!({
        "environment_identity": identity,
        "display_name": "Workstation",
        "server_version": server_version,
        "protocol_version": 1,
    });
    if let Some(head) = migration_head {
        profile["migration_head"] = json!(head);
    }
    Envelope::new(
        EnvelopeKind::Snapshot,
        Some(id.to_string()),
        "environment",
        json!({
            "environment_profile": profile,
            "server_settings": {"display_name": "Workstation"},
            "keyboard_bindings": {"effective": [], "problems": []},
            "provider_records": [],
            "local_agent_settings": [],
            "startup_report": null,
        }),
    )
    .expect("environment snapshot")
}

fn answer_handshake(
    stream: TcpStream,
    version: &str,
    migration: Option<i64>,
    close_signal: Option<mpsc::Receiver<()>>,
) {
    let mut ws = accept_websocket(stream);
    let subscribe = read_envelope(&mut ws);
    assert_eq!(subscribe.kind, EnvelopeKind::Subscribe);
    assert_eq!(subscribe.name, "environment");
    let id = subscribe.id.expect("environment subscription id");
    let snapshot = environment_snapshot(&id, CARD_IDENTITY, version, migration);
    send_envelope(&mut ws, &snapshot);
    let unsubscribe = read_envelope(&mut ws);
    assert_eq!(unsubscribe.kind, EnvelopeKind::Unsubscribe);
    if let Some(signal) = close_signal {
        let _ = signal.recv_timeout(common::WAIT);
        let _ = ws.close(None);
        return;
    }
    while ws.read().is_ok() {}
}

fn wait_state(
    updates: &std::sync::mpsc::Receiver<raktar_client::ConnectionUpdate>,
    expected: ConnectionState,
) {
    let deadline = Instant::now() + common::WAIT;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(!remaining.is_zero(), "timed out waiting for {expected:?}");
        let update = updates.recv_timeout(remaining).expect("connection update");
        if update.state == expected {
            return;
        }
    }
}

fn catalog_snapshot(cursor: u64) -> CatalogSnapshot {
    CatalogSnapshot {
        cursor,
        projects: vec![json!({"id": "p1", "title": "Work"})],
        threads: vec![json!({"id": "t1", "title": "Alpha"})],
        retired_threads: Vec::new(),
    }
}

#[test]
fn b15_01_b13_profile_stamp_reads_version_and_migration_head_with_boundary_checks() {
    let full = json!({
        "environment_identity": CARD_IDENTITY,
        "server_version": FIRST_VERSION,
        "migration_head": FIRST_MIGRATION,
    });
    assert_eq!(
        ProfileStamp::from_environment_profile(&full),
        Some(ProfileStamp {
            server_version: FIRST_VERSION.to_string(),
            migration_head: FIRST_MIGRATION,
        })
    );

    let without_head = json!({
        "environment_identity": CARD_IDENTITY,
        "server_version": FIRST_VERSION,
    });
    assert_eq!(
        ProfileStamp::from_environment_profile(&without_head),
        Some(ProfileStamp {
            server_version: FIRST_VERSION.to_string(),
            migration_head: None,
        })
    );

    let blank_version = json!({"server_version": "   ", "migration_head": 1});
    assert_eq!(ProfileStamp::from_environment_profile(&blank_version), None);

    let bad_head = json!({"server_version": FIRST_VERSION, "migration_head": "bad"});
    assert_eq!(ProfileStamp::from_environment_profile(&bad_head), None);
    assert_eq!(ProfileStamp::from_environment_profile(&Value::Null), None);
}

#[test]
fn b12_b15_a6_catalog_view_stores_stamp_and_rejects_blank_version_resume() {
    assert_eq!(SNAPSHOT_RESUME_MAX_AGE, TWELVE_HOURS);
    let t0 = Instant::now();
    let (view, action) = CatalogView::new().apply(CatalogEvent::ViewOpened, t0);
    assert_eq!(action, CatalogAction::Open(None));
    assert_eq!(view.stamp(), None);

    let (view, _) = view.apply(
        CatalogEvent::Snapshot {
            snapshot: catalog_snapshot(BASE_CURSOR),
            server_version: FIRST_VERSION.to_string(),
            migration_head: FIRST_MIGRATION,
        },
        t0,
    );
    assert_eq!(
        view.stamp(),
        Some(&SnapshotStamp {
            server_version: FIRST_VERSION.to_string(),
            migration_head: FIRST_MIGRATION,
            loaded_at: t0,
        })
    );

    let (blank, _) = CatalogView::new().apply(CatalogEvent::ViewOpened, t0);
    let (blank, _) = blank.apply(
        CatalogEvent::Snapshot {
            snapshot: catalog_snapshot(BASE_CURSOR),
            server_version: String::new(),
            migration_head: None,
        },
        t0,
    );
    assert_eq!(blank.stamp(), None);
    let (blank, _) = blank.apply(CatalogEvent::StreamClosed, t0);
    let (_, action) = blank.apply(
        CatalogEvent::Reconnect {
            server_version: String::new(),
            migration_head: None,
        },
        t0 + ONE_SECOND,
    );
    assert_eq!(action, CatalogAction::Open(None));
}

#[test]
fn b15_01_b13_connection_client_reads_live_profile_stamp_across_reconnect() {
    let attempts = Arc::new(AtomicUsize::new(0));
    let attempts_for_server = Arc::clone(&attempts);
    let (drop_tx, drop_rx) = mpsc::channel();
    let drop_slot = Arc::new(Mutex::new(Some(drop_rx)));
    let base = spawn_scripted(move |mut stream| {
        if peek_request_line(&stream).starts_with(SOCKET_PATH_PREFIX) {
            let count = attempts_for_server.fetch_add(1, Ordering::SeqCst);
            if count == 0 {
                let signal = drop_slot.lock().expect("drop lock").take();
                answer_handshake(stream, FIRST_VERSION, FIRST_MIGRATION, signal);
            } else {
                answer_handshake(stream, SECOND_VERSION, SECOND_MIGRATION, None);
            }
        } else {
            answer_http(&mut stream);
        }
    });

    let (client, updates) = start_client(base);
    wait_connected(&updates);
    let (first_generation, first_stamp) = client.profile_stamp_with_generation();
    assert_ne!(first_generation, 0);
    assert_eq!(
        first_stamp,
        Some(ProfileStamp {
            server_version: FIRST_VERSION.to_string(),
            migration_head: FIRST_MIGRATION,
        })
    );

    drop_tx.send(()).expect("signal first socket close");
    wait_state(&updates, ConnectionState::Reconnecting);
    wait_connected(&updates);
    let (second_generation, second_stamp) = client.profile_stamp_with_generation();
    assert!(second_generation > first_generation);
    assert_eq!(
        second_stamp,
        Some(ProfileStamp {
            server_version: SECOND_VERSION.to_string(),
            migration_head: SECOND_MIGRATION,
        })
    );
    client.shutdown().expect("shutdown client");
}

#[test]
fn b15_01_b13_real_server_exposes_live_server_version_and_migration_head() {
    let (_server, client) = start_real_client("catalog-profile-stamp");
    let stamp = client.profile_stamp().expect("live profile stamp");
    assert!(!stamp.server_version.trim().is_empty());
    assert!(stamp.migration_head.is_some());
    client.shutdown().expect("shutdown client");
}

fn spawn_disconnect_server(drop_rx: mpsc::Receiver<()>, hold_rx: mpsc::Receiver<()>) -> String {
    let drop_slot = Arc::new(Mutex::new(Some(drop_rx)));
    let hold_slot = Arc::new(Mutex::new(Some(hold_rx)));
    let attempts = Arc::new(AtomicUsize::new(0));
    spawn_scripted(move |mut stream| {
        if !peek_request_line(&stream).starts_with(SOCKET_PATH_PREFIX) {
            answer_http(&mut stream);
            return;
        }
        let count = attempts.fetch_add(1, Ordering::SeqCst);
        if count == 0 {
            answer_handshake(stream, FIRST_VERSION, FIRST_MIGRATION, None);
        } else if count == 1 {
            let signal = drop_slot.lock().expect("drop lock").take();
            answer_handshake(stream, FIRST_VERSION, FIRST_MIGRATION, signal);
        } else {
            if let Some(rx) = hold_slot.lock().expect("hold lock").take() {
                let _ = rx.recv_timeout(common::WAIT);
            }
            answer_handshake(stream, SECOND_VERSION, SECOND_MIGRATION, None);
        }
    })
}

#[test]
fn b15_01_b13_profile_stamp_clears_on_disconnect_and_not_ready() {
    let (drop_tx, drop_rx) = mpsc::channel();
    let (hold_tx, hold_rx) = mpsc::channel();
    let base = spawn_disconnect_server(drop_rx, hold_rx);
    let (client, updates) = start_client(base.clone());
    wait_connected(&updates);
    let expected_first = ProfileStamp {
        server_version: FIRST_VERSION.to_string(),
        migration_head: FIRST_MIGRATION,
    };
    assert_eq!(client.profile_stamp(), Some(expected_first.clone()));

    client.set_server_not_ready().expect("set not ready");
    wait_state(&updates, ConnectionState::Reconnecting);
    assert_eq!(client.profile_stamp(), None);

    client.set_server_ready_at(&base).expect("set ready again");
    wait_connected(&updates);
    assert_eq!(client.profile_stamp(), Some(expected_first));

    drop_tx.send(()).expect("close socket");
    wait_state(&updates, ConnectionState::Reconnecting);
    assert_eq!(client.profile_stamp(), None);
    let _ = hold_tx.send(());
    client.shutdown().expect("shutdown client");
}

fn send_catalog_snapshot_and_close(stream: TcpStream, version: &str, migration: Option<i64>) {
    let mut ws = accept_websocket(stream);
    let env_sub = read_envelope(&mut ws);
    let env_id = env_sub.id.expect("env sub id");
    send_envelope(
        &mut ws,
        &environment_snapshot(&env_id, CARD_IDENTITY, version, migration),
    );
    let _ = read_envelope(&mut ws);
    let cat_sub = read_envelope(&mut ws);
    assert_eq!(cat_sub.kind, EnvelopeKind::Subscribe);
    assert_eq!(cat_sub.name, "catalog");
    let cat_id = cat_sub.id.expect("catalog sub id");
    let payload = serde_json::to_value(catalog_snapshot(BASE_CURSOR)).expect("catalog value");
    let frame = Envelope::new(EnvelopeKind::Snapshot, Some(cat_id), "catalog", payload)
        .expect("catalog frame");
    send_envelope(&mut ws, &frame);
    let _ = ws.close(None);
}

#[test]
fn b15_01_b13_queued_catalog_subscription_keeps_delivering_connection_profile() {
    let attempts = Arc::new(AtomicUsize::new(0));
    let attempts_for_server = Arc::clone(&attempts);
    let base = spawn_scripted(move |mut stream| {
        if !peek_request_line(&stream).starts_with(SOCKET_PATH_PREFIX) {
            answer_http(&mut stream);
            return;
        }
        let count = attempts_for_server.fetch_add(1, Ordering::SeqCst);
        if count == 0 {
            send_catalog_snapshot_and_close(stream, FIRST_VERSION, FIRST_MIGRATION);
        } else {
            answer_handshake(stream, SECOND_VERSION, SECOND_MIGRATION, None);
        }
    });

    let (client, updates) = start_client(base);
    let mut subscription = client.subscribe_catalog(None).expect("subscribe catalog");
    wait_connected(&updates);
    wait_state(&updates, ConnectionState::Reconnecting);
    wait_connected(&updates);
    assert_eq!(
        client.profile_stamp(),
        Some(ProfileStamp {
            server_version: SECOND_VERSION.to_string(),
            migration_head: SECOND_MIGRATION,
        })
    );
    assert_eq!(
        subscription.profile_stamp(),
        Some(ProfileStamp {
            server_version: FIRST_VERSION.to_string(),
            migration_head: FIRST_MIGRATION,
        })
    );
    let first_event = block_on(async {
        tokio::time::timeout(common::WAIT, subscription.next())
            .await
            .expect("catalog snapshot wait")
    });
    assert!(matches!(
        first_event,
        Some(CatalogStreamEvent::Snapshot(ref snap)) if snap.cursor == BASE_CURSOR
    ));
    client.shutdown().expect("shutdown client");
}

fn live_profile_json(version: &str, migration: Option<i64>) -> Value {
    let mut profile = json!({
        "environment_identity": CARD_IDENTITY,
        "display_name": "Workstation",
        "server_version": version,
        "protocol_version": 1,
    });
    if let Some(head) = migration {
        profile["migration_head"] = json!(head);
    }
    profile
}

fn run_same_connection_update_socket(stream: TcpStream, drop_rx: mpsc::Receiver<()>) {
    let mut ws = accept_websocket(stream);
    let env_sub = read_envelope(&mut ws);
    let env_id = env_sub.id.expect("handshake id");
    send_envelope(
        &mut ws,
        &environment_snapshot(&env_id, CARD_IDENTITY, FIRST_VERSION, FIRST_MIGRATION),
    );
    let _ = read_envelope(&mut ws);
    let (mut cat_seen, mut live_env_id) = (false, None);
    while !cat_seen || live_env_id.is_none() {
        let frame = read_envelope(&mut ws);
        if frame.kind == EnvelopeKind::Subscribe && frame.name == "catalog" {
            cat_seen = true;
        } else if frame.kind == EnvelopeKind::Subscribe && frame.name == "environment" {
            let id = frame.id.expect("live env id");
            send_envelope(
                &mut ws,
                &environment_snapshot(&id, CARD_IDENTITY, FIRST_VERSION, FIRST_MIGRATION),
            );
            live_env_id = Some(id);
        }
    }
    let update = EnvironmentUpdate {
        part: EnvironmentPart::EnvironmentProfile,
        value: live_profile_json(FIRST_VERSION, SECOND_MIGRATION),
    };
    let frame = Envelope::new(
        EnvelopeKind::Update,
        live_env_id,
        "environment",
        serde_json::to_value(update).expect("update value"),
    )
    .expect("update frame");
    send_envelope(&mut ws, &frame);
    let _ = drop_rx.recv_timeout(common::WAIT);
    let _ = ws.close(None);
}

#[test]
fn b15_01_b13_live_profile_update_updates_open_subscription_without_crossing_connections() {
    let (drop_tx, drop_rx) = mpsc::channel();
    let drop_slot = Arc::new(Mutex::new(Some(drop_rx)));
    let attempts = Arc::new(AtomicUsize::new(0));
    let base = spawn_scripted(move |mut stream| {
        if !peek_request_line(&stream).starts_with(SOCKET_PATH_PREFIX) {
            answer_http(&mut stream);
            return;
        }
        if attempts.fetch_add(1, Ordering::SeqCst) == 0 {
            let rx = drop_slot
                .lock()
                .expect("drop lock")
                .take()
                .expect("drop rx");
            run_same_connection_update_socket(stream, rx);
        } else {
            answer_handshake(stream, SECOND_VERSION, FIRST_MIGRATION, None);
        }
    });

    let (client, updates) = start_client(base);
    wait_connected(&updates);
    let catalog_sub = client.subscribe_catalog(None).expect("subscribe catalog");
    let mut env_sub = client.subscribe_environment().expect("subscribe env");
    let _ = block_on(async { tokio::time::timeout(common::WAIT, env_sub.next()).await })
        .expect("env snapshot");
    let _ = block_on(async { tokio::time::timeout(common::WAIT, env_sub.next()).await })
        .expect("env update");
    let updated_on_conn1 = ProfileStamp {
        server_version: FIRST_VERSION.to_string(),
        migration_head: SECOND_MIGRATION,
    };
    assert_eq!(catalog_sub.profile_stamp(), Some(updated_on_conn1.clone()));

    drop_tx.send(()).expect("drop conn1");
    wait_state(&updates, ConnectionState::Reconnecting);
    wait_connected(&updates);
    assert_eq!(
        client.profile_stamp(),
        Some(ProfileStamp {
            server_version: SECOND_VERSION.to_string(),
            migration_head: FIRST_MIGRATION,
        })
    );
    assert_eq!(catalog_sub.profile_stamp(), Some(updated_on_conn1));
    client.shutdown().expect("shutdown client");
}
