mod common;
mod engine_support;

use std::time::{Duration, Instant};

use common::{ServerProcess, TempHome, WAIT_TIMEOUT};
use engine_support::{
    ENVIRONMENT_STREAM, HTTP_OK, THREAD_STREAM, assert_no_internal_errors, command_payload,
    command_response, fake_agent_path, open_socket, process_session, project_payload, send_payload,
    subscribe, wait_snapshot, workspace_folder,
};
use raktar_core::{
    ACTIVITY_ITEM_STATUS_CANCELLED, ACTIVITY_ITEM_STATUS_COMPLETED, ACTIVITY_ITEM_STATUS_FAILED,
    ACTIVITY_ITEM_STATUS_PENDING, ACTIVITY_ITEM_STATUS_RUNNING,
    ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST, ACTIVITY_ITEM_TYPE_ERROR, ACTIVITY_ITEM_TYPE_MESSAGE,
    ACTIVITY_ITEM_TYPE_REASONING, APPROVAL_REQUEST_ENDED_EVENT, APPROVAL_REQUEST_PENDING_EVENT,
    LOCAL_PROVIDER_ID, MESSAGE_MAKER_AGENT, PERMISSION_MODE_ASK_FIRST, RUN_UPDATED_EVENT,
    THREAD_RECORD_KIND, THREAD_STATUS_COMPLETED, read_thread_record,
};
use raktar_server::state_home;
use raktar_wire::{
    ANSWER_APPROVAL_REQUEST, CREATE_THREAD, Envelope, EnvelopeKind, LOCAL_AGENT_SETTINGS_UPDATE,
    PROJECT_CREATE, SEND_MESSAGE,
};
use rusqlite::{Connection, params};
use serde_json::{Value, json};

const AGENT_SCRIPT_FLAG: &str = "--turn-script";
const AGENT_SCRIPT_NAME: &str = "real-shape";
const ENV_SUB_ID: &str = "env-sub";
const THREAD_SUB_ID: &str = "thread-sub";
const SNAPSHOT_SUB_ID: &str = "snapshot-sub";
const PROJECT_ID: &str = "project-real-shape";
const PROJECT_TITLE: &str = "Real Shape Project";
const THREAD_ID: &str = "thread-real-shape";
const ORIGINAL_TITLE: &str = "Real Shape Original Title";
const MESSAGE_ID: &str = "message-real-shape";
const PROMPT_TEXT: &str = "Run real shape turn";
const MODEL_A: &str = "model-a";
const EXPECTED_MODELS: [&str; 4] = ["model-a", "model-b", "model-c", "model-d"];
const WORK_STYLE_NORMAL: &str = "normal_work";
const DELIVERY_AUTOMATIC: &str = "automatic";
const DECISION_APPROVE: &str = "approve";
const DECISION_DECLINE: &str = "decline";
const OUTCOME_RESOLVED: &str = "resolved";
const STATUS_CHECKING: &str = "checking";
const STATUS_READY: &str = "ready";
const SIGN_IN_UNKNOWN: &str = "unknown";
const ITEM_TYPE_COMMAND: &str = "command";
const ACTIVITY_CHANGED_EVENT: &str = "activity_item.changed";
const EXPECTED_REASONING: &str =
    "Checking the command first.\n\nPreparing the tool call.\n\nWaiting for approval.";
const EXPECTED_FIRST_ANSWER: &str = "Real shape answer.";
const EXPECTED_SECOND_ANSWER: &str = "Second step.";
const EXPECTED_APPROVED_OUTPUT: &str = "REAL_SHAPE_OK";
const EXPECTED_DENIED_OUTPUT: &str = "Permission denied by user for command: echo real-shape";
const APPROVED_COMMAND_STATUSES: [&str; 4] = ["running", "pending", "running", "completed"];
const DECLINED_COMMAND_STATUSES: [&str; 4] = ["running", "pending", "running", "failed"];
const MIN_READY_ELAPSED: Duration = Duration::from_millis(20);
const MIN_TURN_ELAPSED: Duration = Duration::from_millis(45);
const SECOND_INDEX: usize = 1;
const SINGLE_ITEM: usize = 1;
const TWO_ITEMS: usize = 2;
const SELECT_THREAD_RECORD: &str =
    "SELECT record_text FROM read_models WHERE kind = ?1 AND \"key\" = ?2";
const SELECT_EVENT_PAYLOADS: &str = "SELECT payload FROM events";
const SELECT_READ_MODEL_TEXTS: &str = "SELECT record_text FROM read_models";
const FORBIDDEN_MARKERS: [&str; 11] = [
    "real-shape-command-catalog-marker",
    "available_commands_update",
    "usage_update",
    "Real Shape Session Title",
    "turnUsage",
    "cachedReadTokens",
    "cachedWriteTokens",
    "inputTokens",
    "outputTokens",
    "thoughtTokens",
    "totalTokens",
];

struct RealShapeServer {
    home: TempHome,
    process: ServerProcess,
    port: u16,
    session: String,
    provider_record: Value,
    ready_elapsed: Duration,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum TimelineMark {
    CommandStatus(String),
    ApprovalPending,
}

struct TurnObservation {
    frames: Vec<Value>,
    timeline: Vec<TimelineMark>,
    ended_approval: Option<Value>,
    run_status: String,
    elapsed: Duration,
}

fn start_real_shape_server(name: &str) -> RealShapeServer {
    let home = TempHome::new(name);
    let workspace = workspace_folder(&home);
    let (process, port, startup_token) = engine_support::spawn_process(&home);
    let session = process_session(port, &startup_token);
    let (provider_record, ready_elapsed) = configure_and_wait_ready(port, &session);
    let project = command_payload(
        port,
        &session,
        "cmd-project-create",
        PROJECT_CREATE,
        project_payload(PROJECT_ID, PROJECT_TITLE, &workspace),
    );
    assert_eq!(project["project"]["project_id"], PROJECT_ID);
    create_ask_first_thread(port, &session);
    RealShapeServer {
        home,
        process,
        port,
        session,
        provider_record,
        ready_elapsed,
    }
}

fn configure_and_wait_ready(port: u16, session: &str) -> (Value, Duration) {
    let mut env_ws = open_socket(port, session);
    subscribe(&mut env_ws, ENV_SUB_ID, ENVIRONMENT_STREAM, json!({}));
    wait_snapshot(&mut env_ws, ENV_SUB_ID);
    let binary = fake_agent_path().to_string_lossy().into_owned();
    let started = Instant::now();
    let response = command_response(
        port,
        session,
        "cmd-agent-settings",
        LOCAL_AGENT_SETTINGS_UPDATE,
        json!({
            "enabled": true,
            "executable": binary,
            "arguments": [AGENT_SCRIPT_FLAG, AGENT_SCRIPT_NAME],
            "environment_variables": [],
        }),
    );
    assert_eq!(response.status, HTTP_OK);
    let record = wait_settled_provider_record(&mut env_ws);
    (record, started.elapsed())
}

fn wait_settled_provider_record(client: &mut common::ws::WebSocketClient) -> Value {
    let frame = engine_support::wait_for_frame(client, "settled provider record", |frame| {
        if frame.kind != EnvelopeKind::Update
            || frame.name != ENVIRONMENT_STREAM
            || frame.payload["part"] != "provider_records"
        {
            return false;
        }
        let status = frame.payload["value"][0]["status"].as_str().unwrap_or("");
        !status.is_empty() && status != STATUS_CHECKING
    });
    frame.payload["value"][0].clone()
}

fn create_ask_first_thread(port: u16, session: &str) {
    let payload = json!({
        "thread_id": THREAD_ID,
        "project_id": PROJECT_ID,
        "title": ORIGINAL_TITLE,
        "provider_id": LOCAL_PROVIDER_ID,
        "model": MODEL_A,
        "permission_mode": PERMISSION_MODE_ASK_FIRST,
        "work_style": WORK_STYLE_NORMAL,
    });
    let reply = command_payload(port, session, "cmd-thread-create", CREATE_THREAD, payload);
    assert_eq!(reply["thread_id"], THREAD_ID);
}

fn run_turn_and_answer(server: &RealShapeServer, decision: &str) -> TurnObservation {
    let mut thread_ws = open_socket(server.port, &server.session);
    subscribe(
        &mut thread_ws,
        THREAD_SUB_ID,
        THREAD_STREAM,
        json!({ "thread_id": THREAD_ID, "stream_text": false }),
    );
    wait_snapshot(&mut thread_ws, THREAD_SUB_ID);
    let started = Instant::now();
    let sent = command_payload(
        server.port,
        &server.session,
        "cmd-send-message",
        SEND_MESSAGE,
        send_payload(THREAD_ID, MESSAGE_ID, PROMPT_TEXT, DELIVERY_AUTOMATIC),
    );
    assert!(sent["cursor"].as_i64().is_some());
    observe_until_completed(server, &mut thread_ws, decision, started)
}

fn observe_until_completed(
    server: &RealShapeServer,
    client: &mut common::ws::WebSocketClient,
    decision: &str,
    started: Instant,
) -> TurnObservation {
    let deadline = Instant::now() + WAIT_TIMEOUT;
    let mut obs = TurnObservation {
        frames: Vec::new(),
        timeline: Vec::new(),
        ended_approval: None,
        run_status: String::new(),
        elapsed: Duration::ZERO,
    };
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(!remaining.is_zero(), "timed out waiting for turn end");
        let frame = recv_required_frame(client, remaining);
        if frame.kind != EnvelopeKind::Update || frame.name != THREAD_STREAM {
            continue;
        }
        obs.frames.push(frame.payload.clone());
        let event = &frame.payload["event"];
        handle_thread_event(server, event, decision, &mut obs);
        if obs.run_status == THREAD_STATUS_COMPLETED {
            obs.elapsed = started.elapsed();
            return obs;
        }
    }
}

fn recv_required_frame(client: &mut common::ws::WebSocketClient, timeout: Duration) -> Envelope {
    match client.recv(timeout) {
        common::ws::WsRead::Frame(frame) => frame,
        common::ws::WsRead::Closed => panic!("thread socket closed during turn"),
        common::ws::WsRead::Timeout => panic!("timed out waiting for thread frame"),
    }
}

fn handle_thread_event(
    server: &RealShapeServer,
    event: &Value,
    decision: &str,
    obs: &mut TurnObservation,
) {
    match event["type"].as_str() {
        Some(ACTIVITY_CHANGED_EVENT) => {
            let item = &event["payload"]["item"];
            if item["type"] == ITEM_TYPE_COMMAND
                && let Some(status) = item["status"].as_str()
            {
                obs.timeline
                    .push(TimelineMark::CommandStatus(status.to_string()));
            }
        }
        Some(APPROVAL_REQUEST_PENDING_EVENT) => {
            obs.timeline.push(TimelineMark::ApprovalPending);
            let request_id = event["payload"]["request_id"]
                .as_str()
                .expect("approval request id");
            answer_approval(server, request_id, decision);
        }
        Some(APPROVAL_REQUEST_ENDED_EVENT) => {
            obs.ended_approval = Some(event["payload"].clone());
        }
        Some(RUN_UPDATED_EVENT) => {
            if let Some(status) = event["payload"]["status"].as_str() {
                obs.run_status = status.to_string();
            }
        }
        _ => {}
    }
}

fn answer_approval(server: &RealShapeServer, request_id: &str, decision: &str) {
    let response = command_response(
        server.port,
        &server.session,
        "cmd-answer-approval",
        ANSWER_APPROVAL_REQUEST,
        json!({
            "thread_id": THREAD_ID,
            "request_id": request_id,
            "approval_decision": decision,
        }),
    );
    assert_eq!(response.status, HTTP_OK);
}

fn fetch_projection(server: &RealShapeServer) -> Value {
    let mut client = open_socket(server.port, &server.session);
    subscribe(
        &mut client,
        SNAPSHOT_SUB_ID,
        THREAD_STREAM,
        json!({ "thread_id": THREAD_ID, "stream_text": false }),
    );
    let frame = wait_snapshot(&mut client, SNAPSHOT_SUB_ID);
    frame.payload["projection"].clone()
}

fn stop_server_cleanly(server: RealShapeServer) -> TempHome {
    let output = server.process.stop_in_order_expect_zero(WAIT_TIMEOUT);
    assert_no_internal_errors(&output);
    server.home
}

fn assert_provider_record(record: &Value) {
    assert_eq!(record["status"], STATUS_READY);
    assert_eq!(record["found"], true);
    assert_eq!(record["sign_in_status"], SIGN_IN_UNKNOWN);
    assert_eq!(record["version"], env!("CARGO_PKG_VERSION"));
    assert!(record.get("message").is_none_or(Value::is_null));
    let models = record["models"].as_array().expect("provider models");
    let model_ids: Vec<&str> = models
        .iter()
        .map(|entry| entry["id"].as_str().expect("model id"))
        .collect();
    assert_eq!(model_ids, EXPECTED_MODELS);
    for (index, entry) in models.iter().enumerate() {
        let is_default = index == 0;
        assert_eq!(entry["default_flag"], is_default);
    }
}

fn assert_command_timeline(timeline: &[TimelineMark], expected_statuses: &[&str]) {
    let statuses: Vec<&str> = timeline
        .iter()
        .filter_map(|mark| match mark {
            TimelineMark::CommandStatus(status) => Some(status.as_str()),
            TimelineMark::ApprovalPending => None,
        })
        .collect();
    assert_eq!(statuses, expected_statuses);
    let approval_index = timeline
        .iter()
        .position(|mark| *mark == TimelineMark::ApprovalPending)
        .expect("approval pending mark");
    let first_pending = timeline
        .iter()
        .position(|mark| {
            matches!(
                mark,
                TimelineMark::CommandStatus(status) if status == ACTIVITY_ITEM_STATUS_PENDING
            )
        })
        .expect("command pending mark");
    let second_running = timeline
        .iter()
        .enumerate()
        .filter(|(_, mark)| {
            matches!(
                mark,
                TimelineMark::CommandStatus(status) if status == ACTIVITY_ITEM_STATUS_RUNNING
            )
        })
        .nth(SECOND_INDEX)
        .map(|(index, _)| index)
        .expect("second running mark");
    assert!(approval_index > first_pending);
    assert!(approval_index < second_running);
}

fn items_of_type<'a>(projection: &'a Value, item_type: &str) -> Vec<&'a Value> {
    projection["items"]
        .as_array()
        .expect("projection items")
        .iter()
        .filter(|item| item["type"] == item_type)
        .collect()
}

fn assert_reasoning_item(projection: &Value) -> u64 {
    let reasoning = items_of_type(projection, ACTIVITY_ITEM_TYPE_REASONING);
    assert_eq!(reasoning.len(), SINGLE_ITEM);
    let item = reasoning[0];
    assert_eq!(item["status"], ACTIVITY_ITEM_STATUS_COMPLETED);
    assert_eq!(item["body"]["text"], EXPECTED_REASONING);
    item["ordinal"].as_u64().expect("reasoning ordinal")
}

fn assert_command_item(projection: &Value, expected_status: &str, expected_output: &str) {
    let commands = items_of_type(projection, ITEM_TYPE_COMMAND);
    assert_eq!(commands.len(), SINGLE_ITEM);
    let item = commands[0];
    assert_eq!(item["status"], expected_status);
    let output = item["body"]["output"].as_str().expect("command output");
    assert!(
        output.contains(expected_output),
        "unexpected command output: {output}"
    );
}

fn assert_approval_item_status(projection: &Value, expected_status: &str) {
    let approvals = items_of_type(projection, ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST);
    assert_eq!(approvals.len(), SINGLE_ITEM);
    assert_eq!(approvals[0]["status"], expected_status);
}

fn assert_no_forbidden_markers(source: &str, text: &str) {
    for marker in FORBIDDEN_MARKERS {
        assert!(
            !text.contains(marker),
            "found forbidden marker {marker} in {source}"
        );
    }
}

fn assert_clean_storage_and_events(home: &TempHome, frames: &[Value], projection: &Value) {
    let frames_text = serde_json::to_string(frames).expect("serialize frames");
    let projection_text = serde_json::to_string(projection).expect("serialize projection");
    assert_no_forbidden_markers("websocket frames", &frames_text);
    assert_no_forbidden_markers("thread projection", &projection_text);
    let db_path = state_home::database_path(&home.path);
    let connection = Connection::open(db_path).expect("open sqlite database");
    let thread_text: String = connection
        .query_row(
            SELECT_THREAD_RECORD,
            params![THREAD_RECORD_KIND, THREAD_ID],
            |row| row.get(0),
        )
        .expect("query thread read model");
    let thread = read_thread_record(&thread_text).expect("decode thread record");
    assert_eq!(thread.title, ORIGINAL_TITLE);
    assert_texts_without_markers(&connection, SELECT_EVENT_PAYLOADS, "events.payload");
    assert_texts_without_markers(&connection, SELECT_READ_MODEL_TEXTS, "read_models.text");
}

fn assert_texts_without_markers(connection: &Connection, sql: &str, source: &str) {
    let mut statement = connection.prepare(sql).expect("prepare query");
    let rows = statement
        .query_map([], |row| row.get::<_, String>(0))
        .expect("query rows");
    for row in rows {
        let text = row.expect("read text column");
        assert_no_forbidden_markers(source, &text);
    }
}

fn assistant_messages(projection: &Value) -> Vec<&Value> {
    let mut messages: Vec<&Value> = items_of_type(projection, ACTIVITY_ITEM_TYPE_MESSAGE)
        .into_iter()
        .filter(|item| item["body"]["maker"] == MESSAGE_MAKER_AGENT)
        .collect();
    messages.sort_by_key(|item| item["ordinal"].as_u64().expect("message ordinal"));
    messages
}

#[test]
fn real_shape_approved_turn_checks_all_eight_points() {
    let server = start_real_shape_server("real-shape-approved");
    assert_provider_record(&server.provider_record);
    assert!(server.ready_elapsed >= MIN_READY_ELAPSED);
    let obs = run_turn_and_answer(&server, DECISION_APPROVE);
    assert!(obs.elapsed >= MIN_TURN_ELAPSED);
    assert_eq!(obs.run_status, THREAD_STATUS_COMPLETED);
    let projection = fetch_projection(&server);
    let home = stop_server_cleanly(server);
    assert_eq!(projection["thread"]["title"], ORIGINAL_TITLE);
    assert!(items_of_type(&projection, ACTIVITY_ITEM_TYPE_ERROR).is_empty());
    let reasoning_ordinal = assert_reasoning_item(&projection);
    let answers = assistant_messages(&projection);
    assert_eq!(answers.len(), TWO_ITEMS);
    assert_eq!(answers[0]["status"], ACTIVITY_ITEM_STATUS_COMPLETED);
    assert_eq!(answers[0]["body"]["text"], EXPECTED_FIRST_ANSWER);
    assert_eq!(answers[1]["status"], ACTIVITY_ITEM_STATUS_COMPLETED);
    assert_eq!(answers[1]["body"]["text"], EXPECTED_SECOND_ANSWER);
    for answer in answers {
        let ordinal = answer["ordinal"].as_u64().expect("answer ordinal");
        assert!(ordinal > reasoning_ordinal);
    }
    assert_command_timeline(&obs.timeline, &APPROVED_COMMAND_STATUSES);
    assert_command_item(
        &projection,
        ACTIVITY_ITEM_STATUS_COMPLETED,
        EXPECTED_APPROVED_OUTPUT,
    );
    assert_approval_item_status(&projection, ACTIVITY_ITEM_STATUS_COMPLETED);
    assert_clean_storage_and_events(&home, &obs.frames, &projection);
}

#[test]
fn real_shape_declined_turn_fails_command_cancels_approval_and_completes_without_answer() {
    let server = start_real_shape_server("real-shape-declined");
    assert_provider_record(&server.provider_record);
    let obs = run_turn_and_answer(&server, DECISION_DECLINE);
    assert_eq!(obs.run_status, THREAD_STATUS_COMPLETED);
    let ended = obs.ended_approval.expect("approval ended event");
    assert_eq!(ended["outcome"], OUTCOME_RESOLVED);
    assert_eq!(ended["approval_decision"], DECISION_DECLINE);
    let projection = fetch_projection(&server);
    let home = stop_server_cleanly(server);
    assert_eq!(projection["thread"]["title"], ORIGINAL_TITLE);
    assert!(items_of_type(&projection, ACTIVITY_ITEM_TYPE_ERROR).is_empty());
    let _ = assert_reasoning_item(&projection);
    assert!(assistant_messages(&projection).is_empty());
    assert_command_timeline(&obs.timeline, &DECLINED_COMMAND_STATUSES);
    assert_command_item(
        &projection,
        ACTIVITY_ITEM_STATUS_FAILED,
        EXPECTED_DENIED_OUTPUT,
    );
    assert_approval_item_status(&projection, ACTIVITY_ITEM_STATUS_CANCELLED);
    assert_clean_storage_and_events(&home, &obs.frames, &projection);
}
