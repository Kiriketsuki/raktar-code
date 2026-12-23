mod common;

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use common::catalog::{
    BASE_SECONDS, PROJECT_ID, SUBSCRIPTION_ID, attach_catalog_socket, seed_ready_project,
    subscribe_catalog,
};
use common::http::{issue_pass, start_session};
use common::rig::{RIG_SECRET, Rig, TestClock, token_for_seconds};
use common::thread_support::{MutableClock, accepted_cursor, rename_thread};
use common::ws::{Handshake, WebSocketClient, WsRead, connect};
use common::{TempHome, WAIT_TIMEOUT};
use raktar_core::{
    ApprovalRequestEnded, ApprovalRequestPending, DecisionState, DeliveryChoice,
    THREAD_CATALOG_RECORD_KIND, TurnStarted, apply, decide_approval_request_ended,
    decide_approval_request_pending, decide_turn_started, thread_stream,
};
use raktar_messages::{
    ApprovalRequestOutcome, Event, ReadModelChange as MessageReadModelChange, VALUE_VERSION,
    to_text,
};
use raktar_server::command_task::{CommandHandle, CommandSystem, LiveEvent, RunCommandOutcome};
use raktar_server::follow_up_task::FollowUpConfig;
use raktar_server::http::{HttpServer, HttpState};
use raktar_server::identity::load_or_create_environment_identity;
use raktar_server::runtime::RuntimeState;
use raktar_server::state_home;
use raktar_server::timestamp::Clock;
use raktar_store::{
    CommandStatus, CommitRequest, NewEvent, ReadModelChange as StoreReadModelChange, Store,
    TargetKind,
};
use raktar_wire::{CATALOG_CHANGE_THREAD_CHANGED, Envelope, EnvelopeKind};
use serde_json::{Value as JsonValue, json};

const THREAD_ID: &str = "thread-1";
const SECOND_THREAD_ID: &str = "thread-2";
const FIXED_TIME: &str = "2027-01-01T00:00:00Z";
const FRAME_TIMEOUT: Duration = Duration::from_secs(10);
const CATALOG_MIGRATION_NAME: &str = "thread-catalog-row-v1";

fn open_socket(port: u16) -> WebSocketClient {
    let token = token_for_seconds(BASE_SECONDS);
    let response = start_session(port, &token);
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
    match connect(port, &format!("/v1/socket?pass={pass}")) {
        Handshake::Open(client) => client,
        Handshake::Rejected(response) => panic!("socket rejected: {:?}", response.json()),
    }
}

fn recv_frame(client: &mut WebSocketClient) -> Envelope {
    match client.recv(FRAME_TIMEOUT) {
        WsRead::Frame(frame) => frame,
        WsRead::Closed => panic!("socket closed while waiting for a frame"),
        WsRead::Timeout => panic!("timed out waiting for a catalog frame"),
    }
}

fn subscribe_snapshot(client: &mut WebSocketClient) -> JsonValue {
    subscribe_catalog(client, SUBSCRIPTION_ID, json!({}));
    let frame = recv_frame(client);
    assert_eq!(frame.kind, EnvelopeKind::Snapshot);
    assert_eq!(frame.name, "catalog");
    frame.payload
}

fn row_in_snapshot(snapshot: &JsonValue, thread_id: &str) -> JsonValue {
    snapshot["threads"]
        .as_array()
        .expect("threads")
        .iter()
        .find(|row| row["id"] == thread_id)
        .cloned()
        .expect("thread row")
}

fn next_thread_change(client: &mut WebSocketClient, thread_id: &str) -> JsonValue {
    loop {
        let frame = recv_frame(client);
        assert_eq!(frame.kind, EnvelopeKind::Update);
        assert_eq!(frame.name, "catalog");
        let Some(change) = frame.payload.get("change") else {
            continue;
        };
        if change["type"] == CATALOG_CHANGE_THREAD_CHANGED && change["record"]["id"] == thread_id {
            return change.clone();
        }
    }
}

fn next_thread_row(client: &mut WebSocketClient, thread_id: &str) -> JsonValue {
    next_thread_change(client, thread_id)["record"].clone()
}

async fn send_message_cursor(
    handle: &CommandHandle,
    command_id: &str,
    thread_id: &str,
    message_id: &str,
    text: &str,
    delivery: DeliveryChoice,
) -> i64 {
    let reply = tokio::time::timeout(
        WAIT_TIMEOUT,
        handle.send_message(command_id, thread_id, message_id, text, delivery),
    )
    .await
    .expect("send timeout")
    .expect("send result");
    match reply.outcome {
        RunCommandOutcome::Accepted { cursor, .. } => cursor,
        other => panic!("send rejected: {other:?}"),
    }
}

async fn stop_cursor(handle: &CommandHandle, command_id: &str, thread_id: &str) -> i64 {
    let reply = tokio::time::timeout(WAIT_TIMEOUT, handle.stop_thread(command_id, thread_id))
        .await
        .expect("stop timeout")
        .expect("stop result");
    match reply.outcome {
        RunCommandOutcome::Accepted { cursor, .. } => cursor,
        other => panic!("stop rejected: {other:?}"),
    }
}

async fn spawn_rig_with_command_clock(home: TempHome, command_clock: Arc<dyn Clock>) -> Rig {
    let identity = load_or_create_environment_identity(&home.path).expect("identity");
    let store = Store::open(state_home::database_path(&home.path)).expect("open store");
    let config = FollowUpConfig {
        clock: command_clock,
        ..FollowUpConfig::default()
    };
    let system =
        CommandSystem::start_with_follow_up(store, identity.clone(), config).expect("system");
    let state = HttpState::new(
        home.path.clone(),
        identity,
        RuntimeState::new(RIG_SECRET.to_string()),
        TestClock::new(BASE_SECONDS),
    );
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("bind listener");
    let port = listener.local_addr().expect("local addr").port();
    let server = HttpServer::spawn(listener, state.clone());
    Rig {
        home,
        state,
        server,
        port,
        system,
    }
    .ready()
    .await
}

fn new_event(event: &Event) -> NewEvent {
    NewEvent {
        event_id: event.event_id.clone(),
        stream: event.stream.clone(),
        stream_position: i64::try_from(event.stream_position).expect("stream position"),
        event_type: event.event_type.clone(),
        occurred_at: 1,
        run_id: event.run_id.clone(),
        turn_step_id: event.turn_step_id.clone(),
        payload: to_text(event).expect("event text"),
        schema_version: i64::try_from(VALUE_VERSION).expect("value version"),
    }
}

fn convert_change(change: &MessageReadModelChange) -> StoreReadModelChange {
    match change {
        MessageReadModelChange::Put {
            kind,
            key,
            record_text,
            thread_id,
            place,
        } => {
            let place = match place {
                Some(value) => Some(i64::try_from(*value).expect("place fits")),
                None => None,
            };
            StoreReadModelChange::Put {
                kind: kind.clone(),
                key: key.clone(),
                record_text: record_text.clone(),
                thread_id: thread_id.clone(),
                place,
            }
        }
        MessageReadModelChange::Delete { kind, key } => StoreReadModelChange::Delete {
            kind: kind.clone(),
            key: key.clone(),
        },
    }
}

async fn commit_events(
    rig: &Rig,
    command_id: &str,
    events: &[Event],
    changes: &[MessageReadModelChange],
) {
    let request = CommitRequest {
        command_id: command_id.to_string(),
        target_kind: TargetKind::Thread,
        target: THREAD_ID.to_string(),
        target_stream: thread_stream(THREAD_ID),
        command_name: "test".to_string(),
        accepted_at: 1,
        status: CommandStatus::Accepted,
        error: None,
        reply_text: None,
        events: events.iter().map(new_event).collect(),
        read_model_changes: changes.iter().map(convert_change).collect(),
        queued_actions: Vec::new(),
    };
    let result = rig
        .system
        .store_handle()
        .commit(request)
        .await
        .expect("commit events");
    for event in events {
        let stored = result
            .events
            .iter()
            .find(|row| row.event_id == event.event_id)
            .expect("stored event");
        let mut live = event.clone();
        live.event_sequence = u64::try_from(stored.seq).expect("sequence");
        assert!(rig.system.handle().broadcast_live_for_test(LiveEvent {
            sequence: stored.seq,
            event: live,
        }));
    }
}

fn apply_all(state: DecisionState, events: &[Event]) -> DecisionState {
    let mut next = state;
    for event in events {
        next = apply(next, event).expect("apply event");
    }
    next
}

async fn start_direct_turn(
    rig: &Rig,
    client: &mut WebSocketClient,
    handle: &CommandHandle,
) -> (DecisionState, String) {
    send_message_cursor(
        handle,
        "cmd-send-pending",
        THREAD_ID,
        "message-pending",
        "Hello",
        DeliveryChoice::Automatic,
    )
    .await;
    let _starting = next_thread_row(client, THREAD_ID);
    let state = handle.decision_state().await.expect("decision state");
    let run = state
        .runs()
        .find(|run| run.thread_id == THREAD_ID)
        .cloned()
        .expect("run");
    let attempt_id = run.current_attempt.clone().expect("attempt");
    let input = TurnStarted {
        command_id: "cmd-turn-start".to_string(),
        event_id: "evt-turn-start".to_string(),
        occurred_at: FIXED_TIME.to_string(),
        run_id: run.run_id.clone(),
        attempt_id,
        provider_conversation_id: Some("conv-1".to_string()),
    };
    let decision = decide_turn_started(&state, &input).expect("turn started");
    let next = apply_all(state, &decision.events);
    commit_events(
        rig,
        "cmd-turn-start",
        &decision.events,
        &decision.read_model_changes,
    )
    .await;
    let _running = next_thread_row(client, THREAD_ID);
    (next, run.run_id)
}

async fn apply_pending_request(
    rig: &Rig,
    client: &mut WebSocketClient,
    state: DecisionState,
    run_id: &str,
    request_id: &str,
    time: &str,
) -> DecisionState {
    let input = ApprovalRequestPending {
        command_id: format!("cmd-pending-{request_id}"),
        event_id: format!("evt-pending-{request_id}"),
        occurred_at: time.to_string(),
        run_id: run_id.to_string(),
        request_id: request_id.to_string(),
        kind: "command".to_string(),
    };
    let decision = decide_approval_request_pending(&state, &input).expect("pending request");
    let next = apply_all(state, &decision.events);
    commit_events(
        rig,
        &input.command_id,
        &decision.events,
        &decision.read_model_changes,
    )
    .await;
    let row = next_thread_row(client, THREAD_ID);
    assert_eq!(row["pending_request"]["request_id"], request_id);
    next
}

async fn end_pending_request(
    rig: &Rig,
    client: &mut WebSocketClient,
    state: DecisionState,
    request_id: &str,
    expected: Option<&str>,
) -> DecisionState {
    let input = ApprovalRequestEnded {
        command_id: format!("cmd-end-{request_id}"),
        event_id: format!("evt-end-{request_id}"),
        occurred_at: "2027-01-01T00:00:30Z".to_string(),
        thread_id: THREAD_ID.to_string(),
        request_id: request_id.to_string(),
        outcome: ApprovalRequestOutcome::Resolved,
    };
    let decision = decide_approval_request_ended(&state, &input).expect("end request");
    let next = apply_all(state, &decision.events);
    commit_events(
        rig,
        &input.command_id,
        &decision.events,
        &decision.read_model_changes,
    )
    .await;
    let row = next_thread_row(client, THREAD_ID);
    match expected {
        Some(id) => assert_eq!(row["pending_request"]["request_id"], id),
        None => assert_eq!(row["pending_request"], JsonValue::Null),
    }
    next
}

fn expect_resume_row(client: &mut WebSocketClient, final_cursor: u64) -> JsonValue {
    let mut last_row = None;
    let mut last_cursor = 0_u64;
    loop {
        let frame = recv_frame(client);
        assert_eq!(frame.kind, EnvelopeKind::Update);
        assert_eq!(frame.name, "catalog");
        let cursor = frame.payload["cursor"].as_u64().expect("cursor");
        assert!(cursor > last_cursor, "resume cursor must grow");
        last_cursor = cursor;
        if let Some(change) = frame.payload.get("change")
            && change["type"] == CATALOG_CHANGE_THREAD_CHANGED
            && change["record"]["id"] == THREAD_ID
        {
            last_row = Some(change["record"].clone());
        }
        if cursor == final_cursor {
            return last_row.expect("resume row");
        }
    }
}

fn start_manual_system(home: &TempHome) -> CommandSystem {
    let identity = load_or_create_environment_identity(&home.path).expect("identity");
    let store = Store::open(state_home::database_path(&home.path)).expect("open store");
    CommandSystem::start(store, identity).expect("start command system")
}

fn read_rename_rows(
    client: &mut WebSocketClient,
    second_cursor: u64,
    third_cursor: u64,
) -> JsonValue {
    let mut final_row = None;
    loop {
        let frame = recv_frame(client);
        assert_eq!(frame.kind, EnvelopeKind::Update);
        let cursor = frame.payload["cursor"].as_u64().expect("cursor");
        if let Some(change) = frame.payload.get("change") {
            let title = change["record"]["title"].as_str().expect("title");
            if cursor >= second_cursor {
                assert!(matches!(title, "Second" | "Third"));
            }
            if cursor >= third_cursor {
                assert_eq!(title, "Third");
            }
            final_row = Some(change["record"].clone());
        }
        if cursor == third_cursor {
            return final_row.expect("final row");
        }
    }
}

fn assert_kept_presented_run(
    first_row: &JsonValue,
    queued_row: &JsonValue,
    stopped_row: &JsonValue,
) {
    assert_eq!(
        stopped_row["last_person_message_at"],
        queued_row["last_person_message_at"]
    );
    assert_eq!(
        stopped_row["presented_run"]["run_id"],
        first_row["presented_run"]["run_id"]
    );
    assert_ne!(stopped_row["presented_run"]["status"], "queued");
}

fn assert_idle_catalog_row(row: &JsonValue) {
    assert!(row.get("last_person_message_at").is_none());
    assert_eq!(row["presented_run"], JsonValue::Null);
    assert_eq!(row["pending_request"], JsonValue::Null);
    assert!(row.get("revived_at").is_none());
}

fn assert_sent_catalog_row(row: &JsonValue) {
    assert!(row["last_person_message_at"].is_string());
    assert_eq!(row["presented_run"]["status"], "starting");
    assert!(row["presented_run"]["run_id"].is_string());
    assert!(row["presented_run"]["requested_at"].is_string());
    assert_eq!(row["presented_run"]["started_at"], JsonValue::Null);
    assert_eq!(row["presented_run"]["completed_at"], JsonValue::Null);
}

async fn seed_manual_thread(system: &CommandSystem, folder: &Path) {
    common::thread_support::seed_provider(
        &system.handle(),
        "cmd-provider",
        raktar_core::ProviderCheckResult::CheckSuccess {
            agent_version: None,
            models: None,
        },
    )
    .await;
    let root = folder.to_string_lossy().into_owned();
    let reply = system
        .handle()
        .create_project("cmd-project", PROJECT_ID, "Work", &root, false)
        .await
        .expect("project");
    assert!(matches!(
        reply.outcome,
        raktar_server::command_task::CommandOutcome::Accepted { .. }
    ));
    let handle = system.handle();
    common::catalog::create_thread_with_cursor(
        &handle,
        "cmd-thread",
        THREAD_ID,
        PROJECT_ID,
        "Thread",
    )
    .await;
    send_message_cursor(
        &handle,
        "cmd-send",
        THREAD_ID,
        "message-1",
        "Hello",
        DeliveryChoice::Automatic,
    )
    .await;
}

fn delete_catalog_rows_and_marker(home_path: &Path) {
    let connection =
        rusqlite::Connection::open(state_home::database_path(home_path)).expect("raw open");
    connection
        .execute(
            "DELETE FROM read_models WHERE kind = ?1",
            rusqlite::params![THREAD_CATALOG_RECORD_KIND],
        )
        .expect("delete catalog rows");
    connection
        .execute(
            "DELETE FROM data_migrations WHERE name = ?1",
            rusqlite::params![CATALOG_MIGRATION_NAME],
        )
        .expect("delete migration marker");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b3_b210_retired_and_reactivated_row_sets_revived_at() {
    let rig = Rig::spawn_in(
        TempHome::new("catalog-row-revived"),
        TestClock::new(BASE_SECONDS),
    )
    .await
    .ready()
    .await;
    seed_ready_project(&rig, PROJECT_ID, "Work").await;
    let handle = rig.system.handle();
    common::catalog::create_thread_with_cursor(
        &handle,
        "cmd-thread",
        SECOND_THREAD_ID,
        PROJECT_ID,
        "Second",
    )
    .await;
    let mut client = attach_catalog_socket(&rig);
    let _snapshot = subscribe_snapshot(&mut client);
    let retired =
        common::thread_support::retire_thread(&handle, "cmd-retire", SECOND_THREAD_ID).await;
    assert!(accepted_cursor(&retired) > 0);
    let retired_change = next_thread_change(&mut client, SECOND_THREAD_ID);
    assert_eq!(retired_change["location"], "retired");
    assert!(retired_change["record"].get("revived_at").is_none());
    send_message_cursor(
        &handle,
        "cmd-reactivate",
        SECOND_THREAD_ID,
        "message-reactivate",
        "Back",
        DeliveryChoice::Automatic,
    )
    .await;
    let active_change = next_thread_change(&mut client, SECOND_THREAD_ID);
    assert_eq!(active_change["location"], "active");
    assert!(active_change["record"]["revived_at"].is_string());
    assert!(active_change["record"]["last_person_message_at"].is_string());
    assert_eq!(
        active_change["record"]["presented_run"]["status"],
        "starting"
    );
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b14_b2_held_queued_message_updates_person_time_and_keeps_presented_run() {
    let clock = MutableClock::new(FIXED_TIME, BASE_SECONDS);
    let rig =
        spawn_rig_with_command_clock(TempHome::new("catalog-held-queue"), clock.clone()).await;
    seed_ready_project(&rig, PROJECT_ID, "Work").await;
    let handle = rig.system.handle();
    common::catalog::create_thread_with_cursor(
        &handle,
        "cmd-thread",
        THREAD_ID,
        PROJECT_ID,
        "Thread",
    )
    .await;
    let mut client = attach_catalog_socket(&rig);
    let _snapshot = subscribe_snapshot(&mut client);
    clock.set("2027-01-01T00:00:10Z", BASE_SECONDS + 10);
    send_message_cursor(
        &handle,
        "cmd-send-1",
        THREAD_ID,
        "message-1",
        "First",
        DeliveryChoice::Automatic,
    )
    .await;
    let first_row = next_thread_row(&mut client, THREAD_ID);
    assert_eq!(first_row["last_person_message_at"], "2027-01-01T00:00:10Z");
    clock.set("2027-01-01T00:00:20Z", BASE_SECONDS + 20);
    send_message_cursor(
        &handle,
        "cmd-send-2",
        THREAD_ID,
        "message-2",
        "Queued",
        DeliveryChoice::Queue,
    )
    .await;
    let queued_row = next_thread_row(&mut client, THREAD_ID);
    assert_eq!(queued_row["last_person_message_at"], "2027-01-01T00:00:20Z");
    clock.set("2027-01-01T00:00:30Z", BASE_SECONDS + 30);
    stop_cursor(&handle, "cmd-stop", THREAD_ID).await;
    let stopped_row = next_thread_row(&mut client, THREAD_ID);
    assert_kept_presented_run(&first_row, &queued_row, &stopped_row);
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b14_b18_pending_request_sets_clears_and_shows_newest() {
    let rig = Rig::spawn_in(
        TempHome::new("catalog-pending"),
        TestClock::new(BASE_SECONDS),
    )
    .await
    .ready()
    .await;
    seed_ready_project(&rig, PROJECT_ID, "Work").await;
    let handle = rig.system.handle();
    common::catalog::create_thread_with_cursor(
        &handle,
        "cmd-thread",
        THREAD_ID,
        PROJECT_ID,
        "Thread",
    )
    .await;
    let mut client = attach_catalog_socket(&rig);
    let _snapshot = subscribe_snapshot(&mut client);
    let (state, run_id) = start_direct_turn(&rig, &mut client, &handle).await;
    let state = apply_pending_request(
        &rig,
        &mut client,
        state,
        &run_id,
        "request-1",
        "2027-01-01T00:00:10Z",
    )
    .await;
    let state = apply_pending_request(
        &rig,
        &mut client,
        state,
        &run_id,
        "request-2",
        "2027-01-01T00:00:20Z",
    )
    .await;
    let state = end_pending_request(&rig, &mut client, state, "request-1", Some("request-2")).await;
    let _state = end_pending_request(&rig, &mut client, state, "request-2", None).await;
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b33_b35_resume_rows_match_live_and_snapshot() {
    let rig = Rig::spawn_in(
        TempHome::new("catalog-resume"),
        TestClock::new(BASE_SECONDS),
    )
    .await
    .ready()
    .await;
    seed_ready_project(&rig, PROJECT_ID, "Work").await;
    let handle = rig.system.handle();
    common::catalog::create_thread_with_cursor(
        &handle,
        "cmd-thread",
        THREAD_ID,
        PROJECT_ID,
        "First",
    )
    .await;
    let mut live = attach_catalog_socket(&rig);
    let snapshot = subscribe_snapshot(&mut live);
    let base = snapshot["cursor"].as_u64().expect("cursor");
    send_message_cursor(
        &handle,
        "cmd-send",
        THREAD_ID,
        "message-1",
        "Hello",
        DeliveryChoice::Automatic,
    )
    .await;
    let _starting = next_thread_row(&mut live, THREAD_ID);
    let renamed = rename_thread(&handle, "cmd-rename", THREAD_ID, "Renamed").await;
    let final_cursor = u64::try_from(accepted_cursor(&renamed)).expect("cursor");
    let final_row = next_thread_row(&mut live, THREAD_ID);
    let mut resumed = attach_catalog_socket(&rig);
    subscribe_catalog(&mut resumed, SUBSCRIPTION_ID, json!({"cursor": base}));
    let resumed_row = expect_resume_row(&mut resumed, final_cursor);
    assert_eq!(resumed_row, final_row);
    let mut fresh = attach_catalog_socket(&rig);
    let fresh_snapshot = subscribe_snapshot(&mut fresh);
    assert_eq!(row_in_snapshot(&fresh_snapshot, THREAD_ID), final_row);
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b34_older_store_without_catalog_rows_opens_and_rebuilds_same_rows() {
    let home = TempHome::new("catalog-old-store");
    let folder = home.path.join("work");
    fs::create_dir_all(&folder).expect("work folder");
    let mut system = start_manual_system(&home);
    seed_manual_thread(&system, &folder).await;
    let before = system
        .store_handle()
        .read_model_rows(THREAD_CATALOG_RECORD_KIND)
        .await
        .expect("catalog rows");
    assert_eq!(before.len(), 1);
    system.shutdown().await;
    delete_catalog_rows_and_marker(&home.path);
    let mut reopened = start_manual_system(&home);
    let after = reopened
        .store_handle()
        .read_model_rows(THREAD_CATALOG_RECORD_KIND)
        .await
        .expect("rebuilt catalog rows");
    assert_eq!(after, before);
    reopened.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b30_b14_b210_catalog_row_has_new_fields_and_rename_keeps_times() {
    let rig = Rig::spawn_in(
        TempHome::new("catalog-row-fields"),
        TestClock::new(BASE_SECONDS),
    )
    .await
    .ready()
    .await;
    seed_ready_project(&rig, PROJECT_ID, "Work").await;
    let handle = rig.system.handle();
    let cursor = common::catalog::create_thread_with_cursor(
        &handle,
        "cmd-thread",
        THREAD_ID,
        PROJECT_ID,
        "First",
    )
    .await;
    assert!(cursor > 0);
    let mut client = attach_catalog_socket(&rig);
    let snapshot = subscribe_snapshot(&mut client);
    let idle_row = row_in_snapshot(&snapshot, THREAD_ID);
    assert_idle_catalog_row(&idle_row);
    send_message_cursor(
        &handle,
        "cmd-send",
        THREAD_ID,
        "message-1",
        "Hello",
        DeliveryChoice::Automatic,
    )
    .await;
    let sent_row = next_thread_row(&mut client, THREAD_ID);
    assert_sent_catalog_row(&sent_row);
    rename_thread(&handle, "cmd-rename", THREAD_ID, "Renamed").await;
    let renamed_row = next_thread_row(&mut client, THREAD_ID);
    assert_eq!(renamed_row["title"], "Renamed");
    assert_eq!(
        renamed_row["last_person_message_at"],
        sent_row["last_person_message_at"]
    );
    assert_eq!(renamed_row["presented_run"], sent_row["presented_run"]);
    assert_eq!(renamed_row["revived_at"], sent_row["revived_at"]);
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b30_live_row_is_never_older_than_its_cursor() {
    let rig = Rig::spawn_in(
        TempHome::new("catalog-row-cursor"),
        TestClock::new(BASE_SECONDS),
    )
    .await
    .ready()
    .await;
    seed_ready_project(&rig, PROJECT_ID, "Work").await;
    let handle = rig.system.handle();
    common::catalog::create_thread_with_cursor(
        &handle,
        "cmd-thread",
        THREAD_ID,
        PROJECT_ID,
        "First",
    )
    .await;
    let mut client = attach_catalog_socket(&rig);
    let _snapshot = subscribe_snapshot(&mut client);
    let second = rename_thread(&handle, "cmd-rename-2", THREAD_ID, "Second").await;
    let second_cursor = u64::try_from(accepted_cursor(&second)).expect("cursor");
    let third = rename_thread(&handle, "cmd-rename-3", THREAD_ID, "Third").await;
    let third_cursor = u64::try_from(accepted_cursor(&third)).expect("cursor");
    let final_row = read_rename_rows(&mut client, second_cursor, third_cursor);
    let mut fresh = attach_catalog_socket(&rig);
    let snapshot = subscribe_snapshot(&mut fresh);
    assert_eq!(final_row, row_in_snapshot(&snapshot, THREAD_ID));
    rig.shutdown().await;
}
