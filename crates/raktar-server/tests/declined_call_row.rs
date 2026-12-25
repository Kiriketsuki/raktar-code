mod common;
mod engine_support;

use std::time::Instant;

use common::TempHome;
use engine_support::{
    FRAME_TIMEOUT, command_payload, command_response, expect_frame, fake_agent_path, open_socket,
    process_session, project_payload, send_payload, spawn_process, subscribe,
};
use raktar_core::{
    ACTIVITY_ITEM_CHANGED_EVENT, ACTIVITY_ITEM_RECORD_KIND, ACTIVITY_ITEM_STATUS_CANCELLED,
    ACTIVITY_ITEM_STATUS_COMPLETED, ACTIVITY_ITEM_STATUS_INTERRUPTED, ACTIVITY_ITEM_STATUS_WAITING,
    ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST, APPROVAL_REQUEST_ENDED_EVENT,
    APPROVAL_REQUEST_PENDING_EVENT, APPROVAL_REQUEST_RECORD_KIND, Command, CreateProject,
    CreateThread, DecisionState, DeliveryChoice, LOCAL_PROVIDER_ID, PERMISSION_MODE_UNRESTRICTED,
    ProviderCheckResult, RecordProviderCheck, SendMessage, TurnEndState, TurnEnded, TurnStarted,
    WORK_STYLE_NORMAL, apply, approval_request_row_id, decide, decide_send_message,
    decide_turn_ended, decide_turn_started, record_provider_check, thread_stream,
};
use raktar_messages::{
    APPROVAL_ANSWER_STATE_LIVE, APPROVAL_DECISION_APPROVE, APPROVAL_DECISION_DECLINE,
    APPROVAL_REQUEST_STATE_PENDING, APPROVAL_REQUEST_STATE_RESOLVED, ActivityItemChanged,
    ActivityItemRecord, ApprovalRequestEnd, ApprovalRequestOutcome, ApprovalRequestRecord, Event,
    ReadModelChange as MessageChange, ToValue, VALUE_VERSION, Value as MessageValue, to_text,
};
use raktar_server::command_task::CommandSystem;
use raktar_server::identity::load_or_create_environment_identity;
use raktar_server::state_home;
use raktar_server::thread_parts::thread_projection;
use raktar_store::{
    CommandStatus, CommitRequest, NewEvent, ReadModelChange as StoreChange, Store, TargetKind,
};
use raktar_wire::{
    ANSWER_APPROVAL_REQUEST, CREATE_THREAD, Envelope, EnvelopeKind, LOCAL_AGENT_SETTINGS_UPDATE,
    PROJECT_CREATE, SEND_MESSAGE, STOP_THREAD,
};
use serde_json::{Value, json};

const PROJECT_ID: &str = "project-1";
const THREAD_ID: &str = "thread-1";
const RUN_ID: &str = "run-1";
const ATTEMPT_ID: &str = "attempt-1";
const MESSAGE_ID: &str = "message-1";
const OLD_REQUEST_ID: &str = "old-request-1";
const OLD_ROW_COMMAND_ID: &str = "cmd-old-row";
const OLD_REQ_PENDING_EVENT_ID: &str = "evt-old-req-pending";
const OLD_ROW_PENDING_EVENT_ID: &str = "evt-old-row-pending";
const OLD_REQ_ENDED_EVENT_ID: &str = "evt-old-req-ended";
const OLD_ROW_ENDED_EVENT_ID: &str = "evt-old-row-ended";
const FIXED_TIME: &str = "2027-01-01T00:00:00Z";
const OLD_DETAIL: &str = "echo old";
const ITEM_TYPE_COMMAND: &str = "command";
const STATUS_WAITING: &str = "waiting";
const STATUS_COMPLETED: &str = "completed";
const STATUS_INTERRUPTED: &str = "interrupted";
const APPROVE_CHOICE: &str = "Permission choice: allow-once";
const DECLINE_CHOICE: &str = "Permission choice: reject-once";
const FULL_ARGS: [&str; 2] = ["--turn-script", "full"];

struct LiveSession {
    home: TempHome,
    process: common::ServerProcess,
    port: u16,
    session: String,
    client: common::ws::WebSocketClient,
}

struct PendingState {
    request_id: String,
    command_item_id: String,
    row: Value,
}

fn agent_payload(executable: &str, arguments: &[&str]) -> Value {
    json!({
        "enabled": true,
        "executable": executable,
        "arguments": arguments,
        "environment_variables": [],
    })
}

fn ask_first_thread_payload() -> Value {
    json!({
        "thread_id": THREAD_ID,
        "project_id": PROJECT_ID,
        "title": "Declined call thread",
        "provider_id": LOCAL_PROVIDER_ID,
        "model": "default",
        "permission_mode": "ask_first",
        "work_style": "normal_work",
    })
}

fn wait_provider_ready(client: &mut common::ws::WebSocketClient) {
    let deadline = Instant::now() + FRAME_TIMEOUT;
    loop {
        assert!(Instant::now() < deadline, "provider ready timeout");
        let frame = expect_frame(client);
        let ready_snapshot = frame.kind == EnvelopeKind::Snapshot
            && frame.name == "environment"
            && frame.payload["provider_records"][0]["status"] == "ready";
        let ready_update = frame.kind == EnvelopeKind::Update
            && frame.name == "environment"
            && frame.payload["part"] == "provider_records"
            && frame.payload["value"][0]["status"] == "ready";
        if ready_snapshot || ready_update {
            return;
        }
    }
}

fn start_thread_client(port: u16, session: &str) -> common::ws::WebSocketClient {
    let mut client = open_socket(port, session);
    subscribe(
        &mut client,
        "thread-sub",
        "thread",
        json!({"thread_id": THREAD_ID, "stream_text": false}),
    );
    let snapshot = expect_frame(&mut client);
    assert_eq!(snapshot.kind, EnvelopeKind::Snapshot);
    client
}

fn setup_session(name: &str) -> LiveSession {
    let home = TempHome::new(name);
    let workspace = engine_support::workspace_folder(&home);
    let (process, port, startup_token) = spawn_process(&home);
    let session = process_session(port, &startup_token);
    let binary = fake_agent_path().to_string_lossy().into_owned();
    let mut env_client = open_socket(port, &session);
    subscribe(&mut env_client, "env-sub", "environment", json!({}));
    let env_snapshot = expect_frame(&mut env_client);
    assert_eq!(env_snapshot.kind, EnvelopeKind::Snapshot);
    let configured = command_response(
        port,
        &session,
        "cmd-agent",
        LOCAL_AGENT_SETTINGS_UPDATE,
        agent_payload(&binary, &FULL_ARGS),
    );
    assert_eq!(configured.status, 200);
    wait_provider_ready(&mut env_client);
    let _ = command_payload(
        port,
        &session,
        "cmd-project",
        PROJECT_CREATE,
        project_payload(PROJECT_ID, "Decline test", &workspace),
    );
    let _ = command_payload(
        port,
        &session,
        "cmd-thread",
        CREATE_THREAD,
        ask_first_thread_payload(),
    );
    let client = start_thread_client(port, &session);
    LiveSession {
        home,
        process,
        port,
        session,
        client,
    }
}

fn thread_event(frame: &Envelope) -> Option<&Value> {
    if frame.kind == EnvelopeKind::Update && frame.name == "thread" {
        frame.payload.get("event")
    } else {
        None
    }
}

fn wait_pending(client: &mut common::ws::WebSocketClient) -> PendingState {
    let deadline = Instant::now() + FRAME_TIMEOUT;
    let mut request_id = None;
    let mut command_item_id = None;
    let mut row = None;
    while request_id.is_none() || command_item_id.is_none() || row.is_none() {
        assert!(Instant::now() < deadline, "approval pending timeout");
        let frame = expect_frame(client);
        let Some(event) = thread_event(&frame) else {
            continue;
        };
        if event["type"] == "approval_request.pending" {
            let id = event["payload"]["request_id"].as_str().expect("request id");
            request_id = Some(id.to_string());
        }
        if event["type"] == "activity_item.changed" {
            let item = &event["payload"]["item"];
            if item["type"] == ITEM_TYPE_COMMAND {
                let id = item["item_id"].as_str().expect("command item id");
                command_item_id = Some(id.to_string());
            }
            if item["type"] == ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST
                && item["status"] == STATUS_WAITING
            {
                row = Some(item.clone());
            }
        }
    }
    let pending = PendingState {
        request_id: request_id.expect("request id"),
        command_item_id: command_item_id.expect("command item id"),
        row: row.expect("request row"),
    };
    assert_eq!(pending.row["body"]["request_id"], pending.request_id);
    pending
}

fn wait_run_completed(client: &mut common::ws::WebSocketClient, expected_choice: &str) {
    let deadline = Instant::now() + FRAME_TIMEOUT;
    let mut saw_choice = false;
    let mut run_completed = false;
    while !(saw_choice && run_completed) {
        assert!(Instant::now() < deadline, "answer completion timeout");
        let frame = expect_frame(client);
        let Some(event) = thread_event(&frame) else {
            continue;
        };
        if event["type"] == "activity_item.changed" {
            let item = &event["payload"]["item"];
            if item["body"]["maker"] == "agent"
                && item["body"]["text"]
                    .as_str()
                    .is_some_and(|text| text.contains(expected_choice))
            {
                saw_choice = true;
            }
        }
        if event["type"] == "run.updated" && event["payload"]["status"] == STATUS_COMPLETED {
            run_completed = true;
        }
    }
}

fn wait_run_interrupted(client: &mut common::ws::WebSocketClient) {
    let deadline = Instant::now() + FRAME_TIMEOUT;
    loop {
        assert!(Instant::now() < deadline, "run interrupted timeout");
        let frame = expect_frame(client);
        let Some(event) = thread_event(&frame) else {
            continue;
        };
        if event["type"] == "run.updated" && event["payload"]["status"] == STATUS_INTERRUPTED {
            return;
        }
    }
}

fn thread_snapshot(port: u16, session: &str) -> Value {
    let mut client = open_socket(port, session);
    subscribe(
        &mut client,
        "snap-sub",
        "thread",
        json!({"thread_id": THREAD_ID, "stream_text": false}),
    );
    let frame = expect_frame(&mut client);
    assert_eq!(frame.kind, EnvelopeKind::Snapshot);
    assert_eq!(frame.id.as_deref(), Some("snap-sub"));
    frame.payload["projection"].clone()
}

fn find_request_row(projection: &Value) -> &Value {
    projection["items"]
        .as_array()
        .expect("items")
        .iter()
        .find(|item| item["type"] == ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST)
        .expect("request row")
}

fn send_message(live: &LiveSession) {
    let sent = command_payload(
        live.port,
        &live.session,
        "cmd-send-1",
        SEND_MESSAGE,
        send_payload(THREAD_ID, MESSAGE_ID, "Run one turn", "automatic"),
    );
    assert!(sent["cursor"].as_i64().is_some());
}

fn answer_request(live: &LiveSession, request_id: &str, decision: &str) {
    let reply = command_response(
        live.port,
        &live.session,
        "cmd-answer",
        ANSWER_APPROVAL_REQUEST,
        json!({
            "thread_id": THREAD_ID,
            "request_id": request_id,
            "approval_decision": decision,
        }),
    );
    assert_eq!(reply.status, 200);
}

#[test]
fn declined_call_request_row_persists_decision_and_tool_item_id_across_restart() {
    let mut live = setup_session("declined-call-row-decline");
    send_message(&live);
    let pending = wait_pending(&mut live.client);
    assert_eq!(pending.row["body"]["tool_item_id"], pending.command_item_id);
    assert!(pending.row["body"].get("approval_decision").is_none());
    answer_request(&live, &pending.request_id, APPROVAL_DECISION_DECLINE);
    wait_run_completed(&mut live.client, DECLINE_CHOICE);
    let projection = thread_snapshot(live.port, &live.session);
    let row = find_request_row(&projection);
    assert_eq!(row["status"], ACTIVITY_ITEM_STATUS_CANCELLED);
    assert_eq!(row["body"]["approval_decision"], APPROVAL_DECISION_DECLINE);
    assert_eq!(row["body"]["tool_item_id"], pending.command_item_id);
    let _ = live.process.finish();
    let (second, port2, startup2) = spawn_process(&live.home);
    let session2 = process_session(port2, &startup2);
    let mut env2 = open_socket(port2, &session2);
    subscribe(&mut env2, "env-sub-2", "environment", json!({}));
    wait_provider_ready(&mut env2);
    let restarted = thread_snapshot(port2, &session2);
    let persisted = find_request_row(&restarted);
    assert_eq!(persisted["status"], ACTIVITY_ITEM_STATUS_CANCELLED);
    assert_eq!(
        persisted["body"]["approval_decision"],
        APPROVAL_DECISION_DECLINE
    );
    assert_eq!(persisted["body"]["tool_item_id"], pending.command_item_id);
    let _ = second.finish();
}

#[test]
fn approved_call_request_row_records_approve_decision() {
    let mut live = setup_session("declined-call-row-approve");
    send_message(&live);
    let pending = wait_pending(&mut live.client);
    assert_eq!(pending.row["body"]["tool_item_id"], pending.command_item_id);
    assert!(pending.row["body"].get("approval_decision").is_none());
    answer_request(&live, &pending.request_id, APPROVAL_DECISION_APPROVE);
    wait_run_completed(&mut live.client, APPROVE_CHOICE);
    let projection = thread_snapshot(live.port, &live.session);
    let row = find_request_row(&projection);
    assert_eq!(row["status"], ACTIVITY_ITEM_STATUS_COMPLETED);
    assert_eq!(row["body"]["approval_decision"], APPROVAL_DECISION_APPROVE);
    assert_eq!(row["body"]["tool_item_id"], pending.command_item_id);
    let _ = live.process.finish();
}

#[test]
fn stopped_request_row_omits_approval_decision() {
    let mut live = setup_session("declined-call-row-stop");
    send_message(&live);
    let pending = wait_pending(&mut live.client);
    assert_eq!(pending.row["body"]["tool_item_id"], pending.command_item_id);
    assert!(pending.row["body"].get("approval_decision").is_none());
    let stopped = command_response(
        live.port,
        &live.session,
        "cmd-stop",
        STOP_THREAD,
        json!({"thread_id": THREAD_ID}),
    );
    assert_eq!(stopped.status, 200);
    wait_run_interrupted(&mut live.client);
    let projection = thread_snapshot(live.port, &live.session);
    let row = find_request_row(&projection);
    assert_eq!(row["status"], ACTIVITY_ITEM_STATUS_INTERRUPTED);
    assert_eq!(row["body"]["tool_item_id"], pending.command_item_id);
    assert!(row["body"].get("approval_decision").is_none());
    let _ = live.process.finish();
}

fn new_event(event: &Event) -> NewEvent {
    NewEvent {
        event_id: event.event_id.clone(),
        stream: event.stream.clone(),
        stream_position: i64::try_from(event.stream_position).expect("position"),
        event_type: event.event_type.clone(),
        occurred_at: 1,
        run_id: event.run_id.clone(),
        turn_step_id: event.turn_step_id.clone(),
        payload: to_text(event).expect("encode event"),
        schema_version: i64::try_from(VALUE_VERSION).expect("version"),
    }
}

fn store_change(change: &MessageChange) -> StoreChange {
    match change {
        MessageChange::Put {
            kind,
            key,
            record_text,
            thread_id,
            place,
        } => StoreChange::Put {
            kind: kind.clone(),
            key: key.clone(),
            record_text: record_text.clone(),
            thread_id: thread_id.clone(),
            place: place.map(|value| i64::try_from(value).expect("place")),
        },
        MessageChange::Delete { kind, key } => StoreChange::Delete {
            kind: kind.clone(),
            key: key.clone(),
        },
    }
}

#[allow(clippy::too_many_arguments)]
fn commit_seed(
    store: &mut Store,
    command_id: &str,
    command_name: &str,
    target_kind: TargetKind,
    target: &str,
    target_stream: &str,
    events: &[Event],
    changes: Vec<StoreChange>,
) {
    let request = CommitRequest {
        command_id: command_id.to_string(),
        target_kind,
        target: target.to_string(),
        target_stream: target_stream.to_string(),
        command_name: command_name.to_string(),
        accepted_at: 1,
        status: CommandStatus::Accepted,
        error: None,
        reply_text: None,
        events: events.iter().map(new_event).collect(),
        read_model_changes: changes,
        queued_actions: Vec::new(),
    };
    store.commit(request).expect("commit seed");
}

fn apply_all(state: DecisionState, events: &[Event]) -> DecisionState {
    let mut next = state;
    for event in events {
        next = apply(next, event).expect("apply seed event");
    }
    next
}

fn seed_project(store: &mut Store, state: DecisionState) -> DecisionState {
    let project = decide(
        &state,
        &Command::CreateProject(CreateProject {
            command_id: "cmd-project".to_string(),
            event_id: "evt-project".to_string(),
            stream: format!("project:{PROJECT_ID}"),
            occurred_at: FIXED_TIME.to_string(),
            project_id: PROJECT_ID.to_string(),
            title: "Project".to_string(),
            workspace_root: "/work/project".to_string(),
        }),
    )
    .expect("create project");
    let ch = project
        .read_model_changes
        .iter()
        .map(store_change)
        .collect();
    let stream = format!("project:{PROJECT_ID}");
    commit_seed(
        store,
        "cmd-project",
        "project-create",
        TargetKind::Project,
        PROJECT_ID,
        &stream,
        &project.events,
        ch,
    );
    apply_all(state, &project.events)
}

fn seed_provider(store: &mut Store, state: DecisionState, identity: &str) -> DecisionState {
    let provider = record_provider_check(
        &state,
        &RecordProviderCheck {
            command_id: "cmd-provider".to_string(),
            event_id: "evt-provider".to_string(),
            stream: format!("environment:{identity}"),
            occurred_at: FIXED_TIME.to_string(),
            provider_id: LOCAL_PROVIDER_ID.to_string(),
            checked_at: FIXED_TIME.to_string(),
            result: ProviderCheckResult::CheckSuccess {
                agent_version: None,
                models: None,
            },
        },
    )
    .expect("record provider");
    commit_seed(
        store,
        "cmd-provider",
        "provider-record-check",
        TargetKind::Project,
        identity,
        &format!("environment:{identity}"),
        std::slice::from_ref(&provider.event),
        vec![store_change(&provider.read_model_change)],
    );
    apply_all(state, std::slice::from_ref(&provider.event))
}

fn commit_thread(
    store: &mut Store,
    state: DecisionState,
    command_id: &str,
    command_name: &str,
    events: &[Event],
    changes: &[MessageChange],
) -> DecisionState {
    let store_changes = changes.iter().map(store_change).collect();
    commit_seed(
        store,
        command_id,
        command_name,
        TargetKind::Thread,
        THREAD_ID,
        &thread_stream(THREAD_ID),
        events,
        store_changes,
    );
    apply_all(state, events)
}

fn seed_thread(store: &mut Store, state: DecisionState) -> DecisionState {
    let thread = decide(
        &state,
        &Command::CreateThread(CreateThread {
            command_id: "cmd-thread".to_string(),
            event_id: "evt-thread".to_string(),
            occurred_at: FIXED_TIME.to_string(),
            thread_id: THREAD_ID.to_string(),
            project_id: PROJECT_ID.to_string(),
            title: "Old row thread".to_string(),
            provider: LOCAL_PROVIDER_ID.to_string(),
            model: "default".to_string(),
            permission_mode: PERMISSION_MODE_UNRESTRICTED.to_string(),
            work_style: WORK_STYLE_NORMAL.to_string(),
        }),
    )
    .expect("create thread");
    let (ev, ch) = (&thread.events, &thread.read_model_changes);
    commit_thread(store, state, "cmd-thread", "create-thread", ev, ch)
}

fn seed_message(store: &mut Store, state: DecisionState) -> DecisionState {
    let sent = decide_send_message(
        &state,
        &SendMessage {
            command_id: "cmd-send".to_string(),
            event_id: "evt-send".to_string(),
            occurred_at: FIXED_TIME.to_string(),
            thread_id: THREAD_ID.to_string(),
            message_id: MESSAGE_ID.to_string(),
            text: "Run".to_string(),
            delivery: DeliveryChoice::Automatic,
            run_id: RUN_ID.to_string(),
            attempt_id: ATTEMPT_ID.to_string(),
            message_id_exists: false,
            open_items: Vec::new(),
        },
    )
    .expect("send message");
    let (ev, ch) = (&sent.events, &sent.read_model_changes);
    commit_thread(store, state, "cmd-send", "send-message", ev, ch)
}

fn seed_turn_started(store: &mut Store, state: DecisionState) -> (DecisionState, u64) {
    let started = decide_turn_started(
        &state,
        &TurnStarted {
            command_id: "cmd-start".to_string(),
            event_id: "evt-start".to_string(),
            occurred_at: FIXED_TIME.to_string(),
            run_id: RUN_ID.to_string(),
            attempt_id: ATTEMPT_ID.to_string(),
            provider_conversation_id: Some("conversation-1".to_string()),
            steer_attempt_id: None,
            open_items: Vec::new(),
        },
    )
    .expect("turn started");
    let next_pos = started
        .events
        .iter()
        .map(|event| event.stream_position)
        .max()
        .expect("start position")
        .checked_add(1)
        .expect("next position");
    let (ev, ch) = (&started.events, &started.read_model_changes);
    let next = commit_thread(store, state, "cmd-start", "turn.started", ev, ch);
    (next, next_pos)
}

fn seed_turn_ended(store: &mut Store, state: DecisionState) {
    let ended = decide_turn_ended(
        &state,
        &TurnEnded {
            command_id: "cmd-end".to_string(),
            event_id: "evt-end".to_string(),
            occurred_at: FIXED_TIME.to_string(),
            run_id: RUN_ID.to_string(),
            attempt_id: ATTEMPT_ID.to_string(),
            state: TurnEndState::Completed,
        },
    )
    .expect("turn ended");
    let (ev, ch) = (&ended.events, &ended.read_model_changes);
    let _ = commit_thread(store, state, "cmd-end", "turn.ended", ev, ch);
}

fn seed_completed_thread(store: &mut Store, identity: &str) {
    let state = seed_project(store, DecisionState::default());
    let state = seed_provider(store, state, identity);
    let state = seed_thread(store, state);
    let state = seed_message(store, state);
    let (state, next_pos) = seed_turn_started(store, state);
    let state = seed_old_request_row(store, state, next_pos);
    seed_turn_ended(store, state);
}

fn old_request_record(state: &str, resolved: bool) -> ApprovalRequestRecord {
    ApprovalRequestRecord {
        request_id: OLD_REQUEST_ID.to_string(),
        kind: ITEM_TYPE_COMMAND.to_string(),
        state: state.to_string(),
        approval_decision: resolved.then(|| APPROVAL_DECISION_DECLINE.to_string()),
        answer_state: APPROVAL_ANSWER_STATE_LIVE.to_string(),
        reason: None,
        created_at: FIXED_TIME.to_string(),
        resolved_at: resolved.then(|| FIXED_TIME.to_string()),
    }
}

fn seed_old_row_changes(ordinal: u64) -> Vec<StoreChange> {
    let record = old_request_record(APPROVAL_REQUEST_STATE_RESOLVED, true);
    let row = old_request_activity_item(ordinal, true);
    vec![
        StoreChange::Put {
            kind: APPROVAL_REQUEST_RECORD_KIND.to_string(),
            key: OLD_REQUEST_ID.to_string(),
            record_text: to_text(&record).expect("encode record"),
            thread_id: Some(THREAD_ID.to_string()),
            place: None,
        },
        StoreChange::Put {
            kind: ACTIVITY_ITEM_RECORD_KIND.to_string(),
            key: row.item_id.clone(),
            record_text: to_text(&row).expect("encode row"),
            thread_id: Some(THREAD_ID.to_string()),
            place: Some(i64::try_from(ordinal).expect("place")),
        },
    ]
}

fn text_field(key: &str, value: &str) -> (String, MessageValue) {
    (key.to_string(), MessageValue::Text(value.to_string()))
}

fn old_request_activity_item(ordinal: u64, ended: bool) -> ActivityItemRecord {
    let mut fields = vec![
        text_field("request_id", OLD_REQUEST_ID),
        text_field("kind", ITEM_TYPE_COMMAND),
        text_field("detail", OLD_DETAIL),
        text_field("started_at", FIXED_TIME),
    ];
    if ended {
        fields.push(text_field("completed_at", FIXED_TIME));
    }
    let status = if ended {
        ACTIVITY_ITEM_STATUS_CANCELLED
    } else {
        ACTIVITY_ITEM_STATUS_WAITING
    };
    ActivityItemRecord {
        item_id: approval_request_row_id(OLD_REQUEST_ID),
        thread_id: THREAD_ID.to_string(),
        run_id: Some(RUN_ID.to_string()),
        attempt_id: Some(ATTEMPT_ID.to_string()),
        ordinal,
        item_type: ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST.to_string(),
        status: status.to_string(),
        body: MessageValue::Record(fields),
        updated_at: FIXED_TIME.to_string(),
    }
}

fn old_thread_event(
    event_id: &str,
    event_type: &str,
    stream_position: u64,
    payload: MessageValue,
) -> Event {
    Event {
        event_sequence: 0,
        event_id: event_id.to_string(),
        command_id: Some(OLD_ROW_COMMAND_ID.to_string()),
        stream: thread_stream(THREAD_ID),
        stream_position,
        event_type: event_type.to_string(),
        occurred_at: FIXED_TIME.to_string(),
        run_id: Some(RUN_ID.to_string()),
        turn_step_id: None,
        payload,
    }
}

fn row_changed_payload(ordinal: u64, ended: bool) -> MessageValue {
    ActivityItemChanged {
        item: old_request_activity_item(ordinal, ended),
        continues_from: None,
    }
    .to_value()
}

fn old_row_events(next_pos: u64, ordinal: u64) -> Vec<Event> {
    let pending_req = old_request_record(APPROVAL_REQUEST_STATE_PENDING, false).to_value();
    let ended_req = ApprovalRequestEnd {
        request_id: OLD_REQUEST_ID.to_string(),
        outcome: ApprovalRequestOutcome::Resolved,
        approval_decision: Some(APPROVAL_DECISION_DECLINE.to_string()),
    }
    .to_value();
    let (p_ev, e_ev, row_ev) = (
        APPROVAL_REQUEST_PENDING_EVENT,
        APPROVAL_REQUEST_ENDED_EVENT,
        ACTIVITY_ITEM_CHANGED_EVENT,
    );
    let (r0, r1) = (
        row_changed_payload(ordinal, false),
        row_changed_payload(ordinal, true),
    );
    [
        (OLD_REQ_PENDING_EVENT_ID, p_ev, pending_req),
        (OLD_ROW_PENDING_EVENT_ID, row_ev, r0),
        (OLD_REQ_ENDED_EVENT_ID, e_ev, ended_req),
        (OLD_ROW_ENDED_EVENT_ID, row_ev, r1),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, (id, kind, p))| {
        let pos = next_pos
            .checked_add(u64::try_from(i).expect("idx"))
            .expect("pos");
        old_thread_event(id, kind, pos, p)
    })
    .collect()
}

fn seed_old_request_row(store: &mut Store, state: DecisionState, next_pos: u64) -> DecisionState {
    let ordinal = state.next_item_ordinal(RUN_ID).expect("ordinal");
    let events = old_row_events(next_pos, ordinal);
    commit_seed(
        store,
        OLD_ROW_COMMAND_ID,
        "seed-old-row",
        TargetKind::Thread,
        THREAD_ID,
        &thread_stream(THREAD_ID),
        &events,
        seed_old_row_changes(ordinal),
    );
    apply_all(state, &events)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn old_request_row_without_new_fields_loads_after_restart() {
    let home = TempHome::new("declined-call-row-old");
    let identity = load_or_create_environment_identity(&home.path).expect("identity");
    let path = state_home::database_path(&home.path);
    {
        let mut store = Store::open(&path).expect("open seed store");
        seed_completed_thread(&mut store, &identity);
    }
    let store = Store::open(&path).expect("reopen store");
    let mut system = CommandSystem::start(store, identity).expect("start system");
    let projection = thread_projection(&system.store_handle(), THREAD_ID)
        .await
        .expect("projection")
        .expect("thread");
    let json = serde_json::to_value(&projection).expect("projection json");
    let row = find_request_row(&json);
    assert_eq!(row["status"], ACTIVITY_ITEM_STATUS_CANCELLED);
    assert_eq!(row["body"]["request_id"], OLD_REQUEST_ID);
    assert!(row["body"].get("tool_item_id").is_none());
    assert!(row["body"].get("approval_decision").is_none());
    system.shutdown().await;
}
