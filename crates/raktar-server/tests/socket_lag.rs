mod common;

use std::time::Duration;

use common::http::{issue_pass, start_session};
use common::rig::{Rig, TestClock, token_for_seconds};
use common::ws::{Handshake, WebSocketClient, WsRead, connect};
use common::{QUIET_WAIT, TempHome};
use raktar_messages::{Event, VALUE_VERSION, Value, to_text};
use raktar_server::command_task::{LIVE_SUBSCRIBER_CAPACITY, LiveEvent};
use raktar_server::state_home;
use raktar_store::{CommandStatus, CommitRequest, NewEvent, Store, TargetKind};
use raktar_wire::{Envelope, EnvelopeKind};
use serde_json::json;

const BASE_SECONDS: i64 = 1_798_761_600;
const FRAME_TIMEOUT: Duration = Duration::from_secs(5);
const LAG_EVENTS: usize = LIVE_SUBSCRIBER_CAPACITY * 2 + 1;
const OVERFLOW_EVENTS: usize = 1_001;
const SEED_STREAM: &str = "environment:seed";
const SEED_EVENT_TYPE: &str = "environment.display_name_set";

fn seed_event(index: usize) -> NewEvent {
    let event_id = format!("seed-event-{index}");
    let stream_position = u64::try_from(index + 1).expect("position");
    let event = Event {
        event_sequence: 0,
        event_id: event_id.clone(),
        command_id: None,
        stream: SEED_STREAM.to_string(),
        stream_position,
        event_type: SEED_EVENT_TYPE.to_string(),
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

fn live_event(index: usize, sequence: i64) -> LiveEvent {
    let stream_position = u64::try_from(index + 1).expect("position");
    LiveEvent {
        sequence,
        event: Event {
            event_sequence: u64::try_from(sequence).expect("sequence"),
            event_id: format!("seed-event-{index}"),
            command_id: None,
            stream: SEED_STREAM.to_string(),
            stream_position,
            event_type: SEED_EVENT_TYPE.to_string(),
            occurred_at: "2027-01-01T00:00:00Z".to_string(),
            run_id: None,
            turn_step_id: None,
            payload: Value::Record(vec![(
                "display_name".to_string(),
                Value::Text(format!("Desk {index}")),
            )]),
        },
    }
}

fn seed_live_events(home: &TempHome, count: usize) -> Vec<LiveEvent> {
    let mut store = Store::open(state_home::database_path(&home.path)).expect("open seed store");
    let events: Vec<NewEvent> = (0..count).map(seed_event).collect();
    let result = store
        .commit(CommitRequest {
            command_id: "seed-command".to_string(),
            target_kind: TargetKind::Project,
            target: "seed".to_string(),
            target_stream: SEED_STREAM.to_string(),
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
    let count_i64 = i64::try_from(count).expect("count");
    let last_sequence = result.outcome_sequence;
    let first_sequence = last_sequence
        .checked_sub(count_i64 - 1)
        .expect("first sequence");
    (0..count)
        .map(|index| {
            let offset = i64::try_from(index).expect("offset");
            live_event(index, first_sequence + offset)
        })
        .collect()
}

async fn run_blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    match tokio::task::spawn_blocking(work).await {
        Ok(value) => value,
        Err(_) => panic!("blocking task failed"),
    }
}

async fn open_subscribed_client(port: u16, startup_token: String) -> WebSocketClient {
    run_blocking(move || {
        let response = start_session(port, &startup_token);
        assert_eq!(response.status, 200);
        let session = response.json()["payload"]["session_token"]
            .as_str()
            .expect("session token")
            .to_string();
        let response = issue_pass(port, &session);
        assert_eq!(response.status, 200);
        let pass = response.json()["payload"]["pass"]
            .as_str()
            .expect("pass")
            .to_string();
        let mut client = match connect(port, &format!("/v1/socket?pass={pass}")) {
            Handshake::Open(client) => client,
            Handshake::Rejected(response) => panic!("socket rejected: {:?}", response.json()),
        };
        client.send_envelope(
            EnvelopeKind::Subscribe,
            Some("sub"),
            "catalog",
            json!({"cursor": 0, "wait_for_marker": true}),
        );
        match client.recv(FRAME_TIMEOUT) {
            WsRead::Frame(frame) => assert_eq!(frame.kind, EnvelopeKind::Marker),
            WsRead::Closed => panic!("socket closed before the marker"),
            WsRead::Timeout => panic!("timed out waiting for the marker"),
        }
        client
    })
    .await
}

fn broadcast_all(rig: &Rig, live: Vec<LiveEvent>) {
    let handle = rig.system.handle();
    for event in live {
        assert!(handle.broadcast_live_for_test(event));
    }
}

fn expect_frame(client: &mut WebSocketClient) -> Envelope {
    match client.recv(FRAME_TIMEOUT) {
        WsRead::Frame(envelope) => envelope,
        WsRead::Closed => panic!("socket closed while waiting for a frame"),
        WsRead::Timeout => panic!("timed out waiting for a frame"),
    }
}

fn assert_update_in_order(frames: &[Envelope]) {
    assert_eq!(frames.len(), LAG_EVENTS);
    for (index, frame) in frames.iter().enumerate() {
        let cursor = u64::try_from(index + 1).expect("cursor");
        assert_eq!(frame.kind, EnvelopeKind::Update);
        assert_eq!(frame.id.as_deref(), Some("sub"));
        assert_eq!(frame.name, "catalog");
        assert_eq!(frame.payload, json!({"cursor": cursor}));
    }
}

fn assert_window_full_error(frame: &Envelope) {
    assert_eq!(frame.kind, EnvelopeKind::Error);
    assert_eq!(frame.id.as_deref(), Some("sub"));
    assert_eq!(frame.name, "catalog");
    assert_eq!(frame.payload["tag"], "internal-error");
    assert_eq!(frame.payload["retryable"], true);
    assert_eq!(frame.payload["details"]["reason"], "window-full");
}

fn current_thread_runtime() -> tokio::runtime::Runtime {
    match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(_) => panic!("build runtime"),
    }
}

#[test]
fn a39_b188_lag_fills_gap_in_order_without_gap_copy_or_snapshot() {
    let runtime = current_thread_runtime();
    runtime.block_on(async {
        let home = TempHome::new("socket-a39-fill");
        let rig = Rig::spawn_in(home, TestClock::new(BASE_SECONDS))
            .await
            .ready()
            .await;
        let token = token_for_seconds(BASE_SECONDS);
        let port = rig.port;
        let mut client = open_subscribed_client(port, token).await;
        let events = seed_live_events(&rig.home, LAG_EVENTS);
        broadcast_all(&rig, events);
        let frames = run_blocking(move || {
            let frames: Vec<Envelope> = std::iter::from_fn(|| Some(expect_frame(&mut client)))
                .take(LAG_EVENTS)
                .collect();
            assert!(
                matches!(client.recv(QUIET_WAIT), WsRead::Timeout),
                "unexpected extra frame after the lag fill"
            );
            (client, frames)
        })
        .await
        .1;
        assert_update_in_order(&frames);
        rig.shutdown().await;
    });
}

#[test]
fn a39_b188_lag_over_window_ends_subscription_with_window_full() {
    let runtime = current_thread_runtime();
    runtime.block_on(async {
        let home = TempHome::new("socket-a39-overflow");
        let rig = Rig::spawn_in(home, TestClock::new(BASE_SECONDS))
            .await
            .ready()
            .await;
        let token = token_for_seconds(BASE_SECONDS);
        let port = rig.port;
        let mut client = open_subscribed_client(port, token).await;
        let events = seed_live_events(&rig.home, OVERFLOW_EVENTS);
        broadcast_all(&rig, events);
        let (mut client, error) = run_blocking(move || {
            let error = expect_frame(&mut client);
            (client, error)
        })
        .await;
        assert_window_full_error(&error);
        let (client, snapshot) = run_blocking(move || {
            client.send_envelope(EnvelopeKind::Subscribe, Some("after"), "catalog", json!({}));
            let snapshot = expect_frame(&mut client);
            (client, snapshot)
        })
        .await;
        assert_eq!(snapshot.kind, EnvelopeKind::Snapshot);
        assert_eq!(snapshot.id.as_deref(), Some("after"));
        assert_eq!(
            snapshot.payload["cursor"],
            u64::try_from(OVERFLOW_EVENTS).expect("cursor")
        );
        drop(client);
        rig.shutdown().await;
    });
}
