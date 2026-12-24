mod common;

use std::time::{Duration, Instant};

use common::http::{issue_pass, request, send_command, start_session};
use common::rig::{Rig, TestClock, token_for_seconds};
use common::ws::{Handshake, WebSocketClient, WsRead, connect};
use common::{
    QUIET_WAIT, TempHome, WAIT_TIMEOUT, derive_token, free_loopback_port, spawn_ready_with_token,
    unique_secret,
};
use raktar_messages::{Event, ThreadRecord, ToValue, VALUE_VERSION, Value, to_text};
use raktar_server::command_task::LiveEvent;
use raktar_server::state_home;
use raktar_store::{CommandStatus, CommitRequest, NewEvent, Store, TargetKind};
use raktar_wire::{
    CATALOG_REPLAY_MAX_EVENTS, Envelope, EnvelopeKind, HISTORY_PAGE, MAX_SOCKET_FRAME_BYTES,
    SERVER_SETTINGS_SAVE, SOCKET_LABEL,
};
use serde_json::{Value as JsonValue, json};

const HOST: &str = "127.0.0.1";
const FRAME_TIMEOUT: Duration = Duration::from_secs(5);
const BASE_SECONDS: i64 = 1_798_761_600;
/// A catalog row carries a thread record with a large title.
/// One row frame is about 16 KiB, so the 8 MiB window holds about 508 rows.
const LARGE_ROW_BYTES: usize = 16 * 1024;
const FIRST_BATCH_ROWS: usize = 440;
/// The second batch is over the broadcast capacity, so the stream task
/// fills it from the store in one pass before the client reads any frame.
const SECOND_BATCH_ROWS: usize = 450;
const TOTAL_ROWS: usize = FIRST_BATCH_ROWS + SECOND_BATCH_ROWS;
const TEXT_OPCODE: u8 = 0x1;

fn spawn_test_server(home: &TempHome) -> (common::ServerProcess, u16, String) {
    let port = free_loopback_port(HOST);
    let secret = unique_secret("socket-secret");
    let token = derive_token(&secret);
    let process = spawn_ready_with_token(&home.path, HOST, port, &secret, &token);
    let port = process.port();
    (process, port, token)
}

fn latest_sequence(home: &TempHome) -> u64 {
    let connection =
        rusqlite::Connection::open(state_home::database_path(&home.path)).expect("raw db");
    connection
        .busy_timeout(Duration::from_secs(10))
        .expect("busy timeout");
    let latest: i64 = connection
        .query_row("SELECT COALESCE(MAX(seq), 0) FROM events", [], |row| {
            row.get(0)
        })
        .expect("latest event sequence");
    u64::try_from(latest).expect("latest sequence")
}

fn start_token(port: u16, startup_token: &str) -> String {
    let response = start_session(port, startup_token);
    assert_eq!(response.status, 200);
    response.json()["payload"]["session_token"]
        .as_str()
        .expect("session token")
        .to_string()
}

fn pass_for(port: u16, session: &str) -> String {
    let response = issue_pass(port, session);
    assert_eq!(response.status, 200);
    response.json()["payload"]["pass"]
        .as_str()
        .expect("pass")
        .to_string()
}

fn open_socket(port: u16, pass: &str) -> WebSocketClient {
    match connect(port, &format!("/v1/socket?pass={pass}")) {
        Handshake::Open(client) => client,
        Handshake::Rejected(response) => panic!("socket rejected: {:?}", response.json()),
    }
}

fn expect_frame(client: &mut WebSocketClient, timeout: Duration) -> Envelope {
    match client.recv(timeout) {
        WsRead::Frame(envelope) => envelope,
        WsRead::Closed => panic!("socket closed while waiting for a frame"),
        WsRead::Timeout => panic!("timed out waiting for a frame"),
    }
}

fn expect_timeout(client: &mut WebSocketClient, timeout: Duration) {
    match client.recv(timeout) {
        WsRead::Timeout => {}
        WsRead::Frame(envelope) => panic!("unexpected frame: {envelope:?}"),
        WsRead::Closed => panic!("socket closed while expecting quiet"),
    }
}

fn expect_closed(client: &mut WebSocketClient, timeout: Duration) {
    let deadline = Instant::now() + timeout;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(!remaining.is_zero(), "timed out waiting for close");
        match client.recv(remaining) {
            WsRead::Closed => return,
            WsRead::Frame(_) => {}
            WsRead::Timeout => panic!("timed out waiting for close"),
        }
    }
}

fn send_catalog_subscribe(client: &mut WebSocketClient, id: &str, payload: JsonValue) {
    client.send_envelope(EnvelopeKind::Subscribe, Some(id), "catalog", payload);
}

fn send_thread_subscribe(
    client: &mut WebSocketClient,
    id: &str,
    thread_id: &str,
    cursor: Option<u64>,
) {
    let payload = match cursor {
        Some(cursor) => json!({"thread_id": thread_id, "cursor": cursor}),
        None => json!({"thread_id": thread_id}),
    };
    client.send_envelope(EnvelopeKind::Subscribe, Some(id), "thread", payload);
}

fn send_unsubscribe(client: &mut WebSocketClient, id: &str, name: &str) {
    client.send_envelope(EnvelopeKind::Unsubscribe, Some(id), name, json!({}));
}

fn set_display_name(port: u16, session: &str, command_id: &str, name: &str) -> u64 {
    let response = send_command(
        port,
        session,
        command_id,
        SERVER_SETTINGS_SAVE,
        json!({"display_name": name}),
    );
    assert_eq!(response.status, 200);
    response.json()["payload"]["cursor"]
        .as_u64()
        .expect("reply cursor")
}

fn assert_error(
    envelope: &Envelope,
    id: Option<&str>,
    name: &str,
    tag: &str,
    retryable: bool,
    reason: Option<&str>,
) {
    assert_eq!(envelope.version, 1);
    assert_eq!(envelope.kind, EnvelopeKind::Error);
    assert_eq!(envelope.id.as_deref(), id);
    assert_eq!(envelope.name, name);
    assert_eq!(envelope.payload["tag"], tag);
    assert_eq!(envelope.payload["retryable"], retryable);
    if let Some(reason) = reason {
        assert_eq!(envelope.payload["details"]["reason"], reason);
    }
}

fn assert_catalog_update(envelope: &Envelope, id: &str, cursor: u64) {
    assert_eq!(envelope.version, 1);
    assert_eq!(envelope.kind, EnvelopeKind::Update);
    assert_eq!(envelope.id.as_deref(), Some(id));
    assert_eq!(envelope.name, "catalog");
    assert_eq!(envelope.payload, json!({"cursor": cursor}));
}

fn assert_catalog_snapshot(envelope: &Envelope, id: &str, cursor: u64) {
    assert_eq!(envelope.version, 1);
    assert_eq!(envelope.kind, EnvelopeKind::Snapshot);
    assert_eq!(envelope.id.as_deref(), Some(id));
    assert_eq!(envelope.name, "catalog");
    assert_eq!(
        envelope.payload,
        json!({"cursor": cursor, "projects": [], "threads": [], "retired_threads": []})
    );
}

#[test]
fn a9_catalog_snapshot_is_empty_and_thread_subscription_gets_unknown_thread() {
    let home = TempHome::new("socket-a9");
    let (process, port, startup_token) = spawn_test_server(&home);
    let base = latest_sequence(&home);
    let session = start_token(port, &startup_token);
    let pass = pass_for(port, &session);
    let mut client = open_socket(port, &pass);
    send_catalog_subscribe(&mut client, "sub-catalog", json!({}));
    let snapshot = expect_frame(&mut client, FRAME_TIMEOUT);
    assert_catalog_snapshot(&snapshot, "sub-catalog", base);
    send_thread_subscribe(&mut client, "sub-thread", "missing-thread", None);
    let error = expect_frame(&mut client, FRAME_TIMEOUT);
    assert_error(
        &error,
        Some("sub-thread"),
        "thread",
        "not-found",
        false,
        Some("unknown-thread"),
    );
    send_catalog_subscribe(&mut client, "sub-after", json!({}));
    assert_catalog_snapshot(&expect_frame(&mut client, FRAME_TIMEOUT), "sub-after", base);
    let _ = process.finish();
}

#[test]
fn a6_replacement_closes_the_bound_socket_and_refuses_the_old_token() {
    let home = TempHome::new("socket-a6");
    let (process, port, startup_token) = spawn_test_server(&home);
    let base = latest_sequence(&home);
    let first = start_token(port, &startup_token);
    let pass = pass_for(port, &first);
    let mut client = open_socket(port, &pass);
    send_catalog_subscribe(&mut client, "sub-first", json!({}));
    assert_catalog_snapshot(&expect_frame(&mut client, FRAME_TIMEOUT), "sub-first", base);

    let replacement = start_session(port, &startup_token);
    assert_eq!(replacement.status, 200);
    let second = replacement.json()["payload"]["session_token"]
        .as_str()
        .expect("second token")
        .to_string();
    assert_eq!(issue_pass(port, &first).status, 401);
    expect_closed(&mut client, WAIT_TIMEOUT);
    assert_eq!(issue_pass(port, &second).status, 200);
    let _ = process.finish();
}

#[test]
fn a7_one_pass_opens_two_sockets_and_bad_or_missing_passes_get_401() {
    let home = TempHome::new("socket-a7");
    let (process, port, startup_token) = spawn_test_server(&home);
    let base = latest_sequence(&home);
    let session = start_token(port, &startup_token);
    let pass = pass_for(port, &session);
    let mut first = open_socket(port, &pass);
    let mut second = open_socket(port, &pass);
    send_catalog_subscribe(&mut first, "sub-one", json!({}));
    assert_catalog_snapshot(&expect_frame(&mut first, FRAME_TIMEOUT), "sub-one", base);
    send_catalog_subscribe(&mut second, "sub-two", json!({}));
    assert_catalog_snapshot(&expect_frame(&mut second, FRAME_TIMEOUT), "sub-two", base);

    for path in ["/v1/socket?pass=wrong-pass", "/v1/socket"] {
        match connect(port, path) {
            Handshake::Rejected(response) => {
                assert_eq!(response.status, 401);
                let envelope = response.json();
                assert_eq!(envelope["kind"], "error");
                assert_eq!(envelope["name"], SOCKET_LABEL);
                assert_eq!(envelope["payload"]["tag"], "unauthenticated");
                assert_eq!(envelope["payload"]["retryable"], false);
            }
            Handshake::Open(_) => panic!("bad socket connection opened for {path}"),
        }
    }
    assert_eq!(issue_pass(port, "wrong-session-token").status, 401);
    drop(first);
    send_catalog_subscribe(&mut second, "sub-three", json!({}));
    assert_catalog_snapshot(&expect_frame(&mut second, FRAME_TIMEOUT), "sub-three", base);
    let _ = process.finish();
}

#[test]
fn a11_resume_replays_missing_updates_without_gap_or_duplicate() {
    let home = TempHome::new("socket-a11");
    let (process, port, startup_token) = spawn_test_server(&home);
    let base = latest_sequence(&home);
    let session = start_token(port, &startup_token);
    assert_eq!(set_display_name(port, &session, "cmd-1", "One"), base + 1);
    assert_eq!(set_display_name(port, &session, "cmd-2", "Two"), base + 2);
    let pass = pass_for(port, &session);
    let mut client = open_socket(port, &pass);

    send_catalog_subscribe(&mut client, "old", json!({"cursor": base}));
    assert_catalog_update(&expect_frame(&mut client, FRAME_TIMEOUT), "old", base + 1);
    assert_catalog_update(&expect_frame(&mut client, FRAME_TIMEOUT), "old", base + 2);
    send_catalog_subscribe(&mut client, "mid", json!({"cursor": base + 1}));
    assert_catalog_update(&expect_frame(&mut client, FRAME_TIMEOUT), "mid", base + 2);
    send_catalog_subscribe(&mut client, "last", json!({"cursor": base + 2}));
    expect_timeout(&mut client, QUIET_WAIT);

    assert_eq!(set_display_name(port, &session, "cmd-3", "Three"), base + 3);
    let mut ids = Vec::new();
    for _ in 0..3 {
        let frame = expect_frame(&mut client, FRAME_TIMEOUT);
        assert_eq!(frame.kind, EnvelopeKind::Update);
        assert_eq!(frame.payload["cursor"], base + 3);
        ids.push(frame.id.expect("subscription id"));
    }
    ids.sort();
    assert_eq!(ids, vec!["last", "mid", "old"]);
    let _ = process.finish();
}

#[test]
fn a11_ahead_and_malformed_cursors_get_snapshot_or_invalid_request() {
    let home = TempHome::new("socket-a11-cursor");
    let (process, port, startup_token) = spawn_test_server(&home);
    let base = latest_sequence(&home);
    let session = start_token(port, &startup_token);
    assert_eq!(
        set_display_name(port, &session, "cmd-warm", "Warm"),
        base + 1
    );
    let pass = pass_for(port, &session);
    let mut client = open_socket(port, &pass);
    send_catalog_subscribe(&mut client, "ahead", json!({"cursor": 99}));
    assert_catalog_snapshot(&expect_frame(&mut client, FRAME_TIMEOUT), "ahead", base + 1);
    send_catalog_subscribe(&mut client, "bad", json!({"cursor": "bad"}));
    let error = expect_frame(&mut client, FRAME_TIMEOUT);
    assert_error(
        &error,
        Some("bad"),
        "catalog",
        "invalid-request",
        false,
        Some("invalid-cursor"),
    );
    send_catalog_subscribe(&mut client, "after", json!({}));
    assert_catalog_snapshot(&expect_frame(&mut client, FRAME_TIMEOUT), "after", base + 1);
    let _ = process.finish();
}

fn seed_event(index: usize) -> NewEvent {
    let event_id = format!("seed-event-{index}");
    let stream_position = u64::try_from(index + 1).expect("position");
    let event = Event {
        event_sequence: 0,
        event_id: event_id.clone(),
        command_id: None,
        stream: "environment:seed".to_string(),
        stream_position,
        event_type: raktar_core::DISPLAY_NAME_SET_EVENT.to_string(),
        occurred_at: "2027-01-01T00:00:00Z".to_string(),
        run_id: None,
        turn_step_id: None,
        payload: Value::Record(vec![(
            "display_name".to_string(),
            Value::Text(format!("Desk {index}")),
        )]),
    };
    let payload = to_text(&event).expect("event text");
    NewEvent {
        event_id,
        stream: event.stream,
        stream_position: i64::try_from(stream_position).expect("position fits"),
        event_type: event.event_type,
        occurred_at: 1,
        run_id: None,
        turn_step_id: None,
        payload,
        schema_version: i64::try_from(VALUE_VERSION).expect("version fits"),
    }
}

fn seed_display_name_events(home: &TempHome, count: usize) {
    let mut store = Store::open(state_home::database_path(&home.path)).expect("open seed store");
    let events: Vec<NewEvent> = (0..count).map(seed_event).collect();
    store
        .commit(CommitRequest {
            command_id: "seed-command".to_string(),
            target_kind: TargetKind::Project,
            target: "seed".to_string(),
            target_stream: "environment:seed".to_string(),
            command_name: "seed".to_string(),
            accepted_at: 1,
            status: CommandStatus::Accepted,
            error: None,
            reply_text: None,
            events,
            read_model_changes: Vec::new(),
            queued_actions: Vec::new(),
        })
        .expect("seed commit");
}

#[test]
fn a11_old_cursor_beyond_the_event_replay_bound_gets_a_fresh_snapshot() {
    let home = TempHome::new("socket-a11-bound");
    seed_display_name_events(&home, CATALOG_REPLAY_MAX_EVENTS + 1);
    let (process, port, startup_token) = spawn_test_server(&home);
    let latest = latest_sequence(&home);
    let session = start_token(port, &startup_token);
    let pass = pass_for(port, &session);
    let mut client = open_socket(port, &pass);
    send_catalog_subscribe(&mut client, "old", json!({"cursor": 0}));
    assert_catalog_snapshot(&expect_frame(&mut client, FRAME_TIMEOUT), "old", latest);
    let _ = process.finish();
}

#[test]
fn a12_unsubscribe_has_no_reply_and_stream_error_keeps_socket_open() {
    let home = TempHome::new("socket-a12");
    let (process, port, startup_token) = spawn_test_server(&home);
    let base = latest_sequence(&home);
    let session = start_token(port, &startup_token);
    let pass = pass_for(port, &session);
    let mut client = open_socket(port, &pass);
    send_catalog_subscribe(&mut client, "sub-one", json!({}));
    assert_catalog_snapshot(&expect_frame(&mut client, FRAME_TIMEOUT), "sub-one", base);
    send_unsubscribe(&mut client, "sub-one", "catalog");
    expect_timeout(&mut client, QUIET_WAIT);
    assert_eq!(set_display_name(port, &session, "cmd-1", "Desk"), base + 1);
    expect_timeout(&mut client, QUIET_WAIT);

    send_thread_subscribe(&mut client, "bad-sub", "unknown-thread", None);
    let error = expect_frame(&mut client, FRAME_TIMEOUT);
    assert_error(
        &error,
        Some("bad-sub"),
        "thread",
        "not-found",
        false,
        Some("unknown-thread"),
    );
    send_catalog_subscribe(&mut client, "sub-after", json!({}));
    assert_catalog_snapshot(
        &expect_frame(&mut client, FRAME_TIMEOUT),
        "sub-after",
        base + 1,
    );
    let _ = process.finish();
}

fn assert_frame_error_then_close(
    port: u16,
    pass: &str,
    send: impl FnOnce(&mut WebSocketClient),
    tag: &str,
) {
    let mut client = open_socket(port, pass);
    send(&mut client);
    let frame = expect_frame(&mut client, FRAME_TIMEOUT);
    assert_eq!(frame.kind, EnvelopeKind::Error);
    assert_eq!(frame.version, 1);
    assert_eq!(frame.id, None);
    assert_eq!(frame.name, SOCKET_LABEL);
    assert_eq!(frame.payload["tag"], tag);
    assert_eq!(frame.payload["retryable"], false);
    expect_closed(&mut client, FRAME_TIMEOUT);
}

#[test]
fn a2_malformed_wrong_version_and_large_socket_frames_close_the_socket() {
    let home = TempHome::new("socket-a2-frames");
    let (process, port, startup_token) = spawn_test_server(&home);
    let session = start_token(port, &startup_token);
    let pass = pass_for(port, &session);
    assert_frame_error_then_close(
        port,
        &pass,
        |client| client.send_raw_text("{not json"),
        "invalid-request",
    );
    let wrong_version = json!({
        "version": 2, "kind": "subscribe", "id": "sub", "name": "catalog", "payload": {}
    })
    .to_string();
    assert_frame_error_then_close(
        port,
        &pass,
        move |client| client.send_raw_text(&wrong_version),
        "version-unsupported",
    );
    let oversized = vec![b'a'; MAX_SOCKET_FRAME_BYTES + 1];
    assert_frame_error_then_close(
        port,
        &pass,
        move |client| client.send_frame(TEXT_OPCODE, &oversized),
        "payload-too-large",
    );
    let _ = process.finish();
}

fn large_thread_record(index: usize) -> ThreadRecord {
    ThreadRecord {
        thread_id: format!("large-row-{index}"),
        project_id: "project-1".to_string(),
        title: "x".repeat(LARGE_ROW_BYTES),
        status: raktar_core::THREAD_STATUS_IDLE.to_string(),
        provider: raktar_core::LOCAL_PROVIDER_ID.to_string(),
        model: "default".to_string(),
        permission_mode: raktar_core::PERMISSION_MODE_UNRESTRICTED.to_string(),
        work_style: raktar_core::WORK_STYLE_NORMAL.to_string(),
        retired: false,
        retired_at: None,
        created_at: "2027-01-01T00:00:00Z".to_string(),
        updated_at: "2027-01-01T00:00:00Z".to_string(),
        last_visited_at: None,
        deleted_at: None,
    }
}

fn large_row_event(index: usize, sequence: u64) -> Event {
    let record = large_thread_record(index);
    Event {
        event_sequence: sequence,
        event_id: format!("large-row-event-{index}"),
        command_id: None,
        stream: format!("thread:{}", record.thread_id),
        stream_position: 1,
        event_type: raktar_core::THREAD_CREATED_EVENT.to_string(),
        occurred_at: "2027-01-01T00:00:00Z".to_string(),
        run_id: None,
        turn_step_id: None,
        payload: record.to_value(),
    }
}

fn new_large_row_event(event: &Event) -> NewEvent {
    NewEvent {
        event_id: event.event_id.clone(),
        stream: event.stream.clone(),
        stream_position: i64::try_from(event.stream_position).expect("position fits"),
        event_type: event.event_type.clone(),
        occurred_at: 1,
        run_id: None,
        turn_step_id: None,
        payload: to_text(event).expect("event text"),
        schema_version: i64::try_from(VALUE_VERSION).expect("version fits"),
    }
}

async fn seed_large_rows(rig: &Rig, first_index: usize, count: usize) -> Vec<LiveEvent> {
    let events: Vec<Event> = (0..count)
        .map(|offset| large_row_event(first_index + offset, 0))
        .collect();
    let request = CommitRequest {
        command_id: format!("seed-large-rows-{first_index}"),
        target_kind: TargetKind::Project,
        target: "seed".to_string(),
        target_stream: "thread:large-row".to_string(),
        command_name: "seed".to_string(),
        accepted_at: 1,
        status: CommandStatus::Accepted,
        error: None,
        reply_text: None,
        events: events.iter().map(new_large_row_event).collect(),
        read_model_changes: Vec::new(),
        queued_actions: Vec::new(),
    };
    let result = rig
        .system
        .store_handle()
        .commit(request)
        .await
        .expect("seed commit");
    let count_i64 = i64::try_from(count).expect("count");
    let first_sequence = result
        .outcome_sequence
        .checked_sub(count_i64 - 1)
        .expect("first sequence");
    events
        .into_iter()
        .enumerate()
        .map(|(offset, mut event)| {
            let sequence = first_sequence + i64::try_from(offset).expect("offset");
            event.event_sequence = u64::try_from(sequence).expect("sequence");
            LiveEvent { sequence, event }
        })
        .collect()
}

fn broadcast_large_rows(rig: &Rig, rows: Vec<LiveEvent>) {
    let handle = rig.system.handle();
    for row in rows {
        assert!(handle.broadcast_live_for_test(row));
    }
}

async fn spawn_big_window_rig(home: TempHome) -> (Rig, String, WebSocketClient) {
    let clock = TestClock::new(BASE_SECONDS);
    let rig = Rig::spawn_in(home, clock).await.ready().await;
    let startup_token = token_for_seconds(BASE_SECONDS);
    let response = start_session(rig.port, &startup_token);
    assert_eq!(response.status, 200);
    let session = response.json()["payload"]["session_token"]
        .as_str()
        .expect("session token")
        .to_string();
    let pass = pass_for(rig.port, &session);
    let client = open_socket(rig.port, &pass);
    (rig, session, client)
}

fn subscribe_big_and_read_snapshot(client: &mut WebSocketClient) {
    send_catalog_subscribe(client, "big", json!({}));
    let snapshot = expect_frame(client, FRAME_TIMEOUT);
    assert_catalog_snapshot(&snapshot, "big", 0);
}

fn expect_small_snapshot(client: &mut WebSocketClient, expected_cursor: u64) {
    let deadline = Instant::now() + WAIT_TIMEOUT;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(!remaining.is_zero(), "timed out waiting for small snapshot");
        match client.recv(remaining) {
            WsRead::Frame(frame)
                if frame.id.as_deref() == Some("small") && frame.kind == EnvelopeKind::Snapshot =>
            {
                assert_eq!(frame.name, "catalog");
                assert_eq!(frame.payload["cursor"], expected_cursor);
                return;
            }
            WsRead::Frame(_) => {}
            WsRead::Closed => panic!("socket closed before small snapshot"),
            WsRead::Timeout => panic!("timed out waiting for small snapshot"),
        }
    }
}

async fn subscribe_healthy_after_first_batch(rig: &Rig, client: &mut WebSocketClient) {
    let first = seed_large_rows(rig, 0, FIRST_BATCH_ROWS).await;
    broadcast_large_rows(rig, first);
    send_catalog_subscribe(client, "small", json!({}));
    let cursor = u64::try_from(FIRST_BATCH_ROWS).expect("small snapshot cursor");
    expect_small_snapshot(client, cursor);
}

async fn queue_second_batch(rig: &Rig) {
    let second = seed_large_rows(rig, FIRST_BATCH_ROWS, SECOND_BATCH_ROWS).await;
    broadcast_large_rows(rig, second);
}

struct SlowOutcome {
    big_id: String,
    big_error: Option<Envelope>,
    small_cursors: Vec<u64>,
    big_cursors: Vec<u64>,
}

fn record_slow_frame(outcome: &mut SlowOutcome, frame: Envelope) {
    let cursor = frame.payload["cursor"].as_u64();
    if frame.id.as_deref() == Some(outcome.big_id.as_str()) {
        match frame.kind {
            EnvelopeKind::Error => outcome.big_error = Some(frame),
            EnvelopeKind::Update => outcome.big_cursors.extend(cursor),
            _ => {}
        }
    } else if frame.id.as_deref() == Some("small") {
        outcome.small_cursors.extend(cursor);
    }
}

fn read_slow_outcome(client: &mut WebSocketClient, big_id: &str, target: u64) -> SlowOutcome {
    let deadline = Instant::now() + WAIT_TIMEOUT;
    let mut outcome = SlowOutcome {
        big_id: big_id.to_string(),
        big_error: None,
        small_cursors: Vec::new(),
        big_cursors: Vec::new(),
    };
    while outcome.big_error.is_none() || outcome.small_cursors.last().copied() != Some(target) {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(!remaining.is_zero(), "timed out waiting for slow outcome");
        let frame = match client.recv(remaining) {
            WsRead::Frame(frame) => frame,
            WsRead::Closed => panic!("socket closed before the slow subscription outcome"),
            WsRead::Timeout => panic!("timed out waiting for slow subscription outcome"),
        };
        record_slow_frame(&mut outcome, frame);
    }
    outcome
}

fn expect_small_frame(client: &mut WebSocketClient, id: &str) -> Envelope {
    let deadline = Instant::now() + WAIT_TIMEOUT;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(!remaining.is_zero(), "timed out waiting for small frame");
        match client.recv(remaining) {
            WsRead::Frame(envelope) if envelope.id.as_deref() == Some(id) => return envelope,
            WsRead::Frame(_) => {}
            WsRead::Closed => panic!("socket closed before small frame"),
            WsRead::Timeout => panic!("timed out waiting for small frame"),
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a2_b7_e16_byte_limit_fails_one_subscription_and_keeps_a_healthy_second() {
    let home = TempHome::new("socket-b7-bytes");
    let (rig, session, mut client) = spawn_big_window_rig(home).await;
    subscribe_big_and_read_snapshot(&mut client);
    subscribe_healthy_after_first_batch(&rig, &mut client).await;
    queue_second_batch(&rig).await;
    let target = u64::try_from(TOTAL_ROWS).expect("target");
    let outcome = read_slow_outcome(&mut client, "big", target);

    let error = outcome.big_error.as_ref().expect("big subscription error");
    assert_eq!(error.kind, EnvelopeKind::Error);
    assert_eq!(error.name, "catalog");
    assert_eq!(error.payload["tag"], "internal-error");
    assert_eq!(error.payload["retryable"], true);
    assert_eq!(error.payload["details"]["reason"], "window-full");
    assert!(outcome.big_cursors.iter().all(|&cursor| cursor < target));
    let healthy_first_update = u64::try_from(FIRST_BATCH_ROWS + 1).expect("healthy first update");
    assert_eq!(
        outcome.small_cursors,
        (healthy_first_update..=target).collect::<Vec<u64>>()
    );

    let next = set_display_name(rig.port, &session, "slow-cmd-extra", "Slow Extra");
    assert_eq!(next, target + 1);
    let update = expect_small_frame(&mut client, "small");
    assert_eq!(update.kind, EnvelopeKind::Update);
    assert_eq!(update.payload["cursor"], next);
    rig.shutdown().await;
}

fn get_history(port: u16, session: Option<&str>, query: Option<&str>) -> common::http::Response {
    let path = match query {
        Some(query) => format!("/v1/threads/thread-1/history?{query}"),
        None => "/v1/threads/thread-1/history".to_string(),
    };
    match session {
        Some(session) => {
            let authorization = format!("Bearer {session}");
            request(
                port,
                "GET",
                &path,
                &[("Authorization", authorization.as_str())],
                None,
            )
        }
        None => request(port, "GET", &path, &[], None),
    }
}

fn assert_history_error(response: &common::http::Response, status: u16, tag: &str, reason: &str) {
    assert_eq!(response.status, status);
    let envelope = response.json();
    assert_eq!(envelope["version"], 1);
    assert_eq!(envelope["kind"], "error");
    assert_eq!(envelope["name"], HISTORY_PAGE);
    assert_eq!(envelope["payload"]["tag"], tag);
    assert_eq!(envelope["payload"]["retryable"], false);
    assert_eq!(envelope["payload"]["details"]["reason"], reason);
}

#[test]
fn a13_history_route_rejects_invalid_cursor_and_returns_unknown_thread() {
    let home = TempHome::new("socket-a13-history");
    let (process, port, startup_token) = spawn_test_server(&home);
    let session = start_token(port, &startup_token);
    let unauth = get_history(port, None, None);
    assert_eq!(unauth.status, 401);
    assert_eq!(unauth.json()["payload"]["tag"], "unauthenticated");
    let unknown = get_history(port, Some(&session), None);
    assert_history_error(&unknown, 404, "not-found", "unknown-thread");
    let invalid = get_history(port, Some(&session), Some("cursor=not-a-number"));
    assert_history_error(&invalid, 400, "invalid-request", "invalid-cursor");
    let numeric = get_history(port, Some(&session), Some("cursor=12"));
    assert_history_error(&numeric, 404, "not-found", "unknown-thread");
    let _ = process.finish();
}

#[test]
fn a13_e18_idle_disconnect_keeps_the_session() {
    let home = TempHome::new("socket-e18");
    let (process, port, startup_token) = spawn_test_server(&home);
    let session = start_token(port, &startup_token);
    let pass = pass_for(port, &session);
    let client = open_socket(port, &pass);
    drop(client);
    assert_eq!(issue_pass(port, &session).status, 200);
    let command = send_command(
        port,
        &session,
        "cmd-after-idle",
        SERVER_SETTINGS_SAVE,
        json!({"display_name": "Still Here"}),
    );
    assert_eq!(command.status, 200);
    let _ = process.finish();
}
