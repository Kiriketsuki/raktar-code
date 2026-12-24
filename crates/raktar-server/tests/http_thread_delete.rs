mod common;
mod engine_support;

use std::path::Path;

use common::process::wait_process_gone;
use common::ws::WebSocketClient;
use common::{TempHome, WAIT_TIMEOUT};
use engine_support::{
    CATALOG_STREAM, NOT_FOUND_TAG, THREAD_STREAM, UNKNOWN_THREAD_REASON, assert_cursor_only,
    assert_no_internal_errors, assert_unknown_thread, command_payload, configure_local_agent,
    count_log_lines, history_response, open_socket, process_session, project_payload, send_payload,
    spawn_process, subscribe, thread_payload, wait_catalog_update, wait_for_frame, wait_pid_file,
    wait_snapshot, wait_thread_event, wait_until_ready, workspace_folder,
};
use raktar_core::{
    ACTIVITY_ITEM_RECORD_KIND, ACTIVITY_ITEM_STATUS_CANCELLED, ACTIVITY_ITEM_STATUS_PENDING,
    ACTIVITY_ITEM_STATUS_RUNNING, ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST,
    APPROVAL_REQUEST_RECORD_KIND, LOCAL_PROVIDER_ID, RELEASE_WORKER_ACTION_KIND, RUN_RECORD_KIND,
    START_TURN_ACTION_KIND, THREAD_STATUS_CANCELLED, is_open_item_status,
    read_activity_item_record, read_approval_request_record, read_run_record,
};
use raktar_messages::{ActivityItemRecord, Value as CoreValue, record_field};
use raktar_server::state_home;
use raktar_store::{ActionStatus, Store};
use raktar_wire::{
    CATALOG_CHANGE_THREAD_REMOVED, CREATE_THREAD, DELETE_THREAD, EnvelopeKind, PROJECT_CREATE,
    SEND_MESSAGE,
};
use serde_json::{Value, json};

const ACTIVITY_READ_LIMIT: u32 = 100;
const EXIT_CODE_OK: i32 = 0;
const EXPECTED_CANCELLED_RUNS: usize = 2;
const EXPECTED_APPROVAL_ROWS: usize = 1;
const EXPECTED_PROMPT_COUNT: usize = 1;
const EXPECTED_ACTION_COUNT: usize = 1;
const EXPECTED_START_ATTEMPTS: i64 = 1;
const MIN_OPEN_PLAN_COUNT: usize = 2;
const OPEN_ITEM_COUNT: usize = 5;
const APPROVAL_STATE_CANCELLED: &str = "cancelled";
const SESSION_PROMPT: &str = "session/prompt";
const TURN_START_INVALID_TAG: &str = "turn-start-inputs-invalid";
const TEXT_MARKER: &str = "Growing text.";
const TOOL_MARKER: &str = "partial output";
const PENDING_TOOL_MARKER: &str = "Pending tool call";
const PENDING_PLAN_MARKER: &str = "Pending plan step";

fn wait_catalog_removed(client: &mut WebSocketClient, thread_id: &str) {
    wait_catalog_update(client, |payload| {
        payload["change"]["type"] == CATALOG_CHANGE_THREAD_REMOVED
            && payload["change"]["id"] == thread_id
    });
}

fn wait_process_ended(pid: u32) {
    assert!(
        wait_process_gone(pid, WAIT_TIMEOUT),
        "agent process stayed alive after delete"
    );
}

fn stop_and_assert_clean(mut process: common::ServerProcess) {
    process.stop_in_order();
    let status = process.wait_exit(WAIT_TIMEOUT).expect("server stops");
    assert_eq!(status.code(), Some(EXIT_CODE_OK));
    let output = process.finish();
    assert_no_internal_errors(&output);
    for line in output.stderr.iter().chain(output.stdout.iter()) {
        assert!(
            !line.contains(TURN_START_INVALID_TAG),
            "unexpected turn start retry: {line}"
        );
    }
}

fn assert_thread_absent_after_restart(home: &TempHome, thread_id: &str) {
    let (process, port, startup_token) = spawn_process(home);
    let session = process_session(port, &startup_token);
    let mut catalog = open_socket(port, &session);
    subscribe(&mut catalog, "cat-restart", CATALOG_STREAM, json!({}));
    let snapshot = wait_snapshot(&mut catalog, "cat-restart");
    let active = snapshot.payload["threads"].as_array().expect("threads");
    assert!(active.iter().all(|row| row["id"] != thread_id));
    let retired = snapshot.payload["retired_threads"]
        .as_array()
        .expect("retired_threads");
    assert!(retired.iter().all(|row| row["id"] != thread_id));

    let history = history_response(port, &session, thread_id);
    assert_unknown_thread(&history);
    stop_and_assert_clean(process);
}

fn assert_deleted_hidden_and_repeat_safe(
    port: u16,
    session: &str,
    thread_id: &str,
    first_reply: &Value,
) {
    let repeated = command_payload(
        port,
        session,
        "cmd-delete-live",
        DELETE_THREAD,
        json!({"thread_id": thread_id}),
    );
    assert_eq!(&repeated, first_reply);
    let second = command_payload(
        port,
        session,
        "cmd-delete-live-2",
        DELETE_THREAD,
        json!({"thread_id": thread_id}),
    );
    assert!(assert_cursor_only(&second) > assert_cursor_only(first_reply));

    let history = history_response(port, session, thread_id);
    assert_unknown_thread(&history);
    let mut sub_ws = open_socket(port, session);
    subscribe(
        &mut sub_ws,
        "sub-deleted",
        THREAD_STREAM,
        json!({"thread_id": thread_id, "stream_text": false}),
    );
    let err = wait_for_frame(&mut sub_ws, NOT_FOUND_TAG, |_| true);
    assert_eq!(err.kind, EnvelopeKind::Error);
    assert_eq!(err.payload["tag"], NOT_FOUND_TAG);
    assert_eq!(err.payload["details"]["reason"], UNKNOWN_THREAD_REASON);
}

fn read_thread_items(home: &TempHome, thread_id: &str) -> Vec<ActivityItemRecord> {
    let store = Store::open(state_home::database_path(&home.path)).expect("open store");
    store
        .read_model_thread_rows_snapshot(
            ACTIVITY_ITEM_RECORD_KIND,
            thread_id,
            None,
            ACTIVITY_READ_LIMIT,
        )
        .expect("activity rows")
        .rows
        .into_iter()
        .map(|row| read_activity_item_record(&row.record_text).expect("decode item"))
        .collect()
}

fn assert_stored_runs_and_approval_cancelled(home: &TempHome, thread_id: &str) {
    let store = Store::open(state_home::database_path(&home.path)).expect("open store");
    let runs: Vec<_> = store
        .read_model_rows(RUN_RECORD_KIND)
        .expect("run rows")
        .into_iter()
        .map(|row| read_run_record(&row.record_text).expect("decode run"))
        .filter(|run| run.thread_id == thread_id)
        .collect();
    assert_eq!(runs.len(), EXPECTED_CANCELLED_RUNS);
    assert!(runs.iter().all(|run| run.status == THREAD_STATUS_CANCELLED));

    let requests: Vec<_> = store
        .read_model_rows(APPROVAL_REQUEST_RECORD_KIND)
        .expect("approval rows")
        .into_iter()
        .map(|row| read_approval_request_record(&row.record_text).expect("decode approval"))
        .collect();
    assert_eq!(requests.len(), EXPECTED_APPROVAL_ROWS);
    assert_eq!(requests[0].state, APPROVAL_STATE_CANCELLED);

    let approval_items: Vec<_> = read_thread_items(home, thread_id)
        .into_iter()
        .filter(|item| item.item_type == ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST)
        .collect();
    assert_eq!(approval_items.len(), EXPECTED_APPROVAL_ROWS);
    assert_eq!(approval_items[0].status, ACTIVITY_ITEM_STATUS_CANCELLED);
}

fn ask_first_thread_payload(thread_id: &str) -> Value {
    json!({
        "thread_id": thread_id,
        "project_id": "project-1",
        "title": "Approval and queue thread",
        "provider_id": LOCAL_PROVIDER_ID,
        "model": "default",
        "permission_mode": "ask_first",
        "work_style": "normal_work",
    })
}

fn subscribe_catalog_and_thread(
    port: u16,
    session: &str,
    thread_id: &str,
) -> (WebSocketClient, WebSocketClient) {
    let mut catalog = open_socket(port, session);
    subscribe(&mut catalog, "cat-sub", CATALOG_STREAM, json!({}));
    wait_snapshot(&mut catalog, "cat-sub");
    let mut thread_ws = open_socket(port, session);
    subscribe(
        &mut thread_ws,
        "thr-sub",
        THREAD_STREAM,
        json!({"thread_id": thread_id, "stream_text": false}),
    );
    wait_snapshot(&mut thread_ws, "thr-sub");
    (catalog, thread_ws)
}

fn start_approval_and_queued_run(
    port: u16,
    session: &str,
    workspace: &str,
    pid_file: &Path,
) -> (WebSocketClient, u32) {
    command_payload(
        port,
        session,
        "cmd-project",
        PROJECT_CREATE,
        project_payload("project-1", "A19", workspace),
    );
    command_payload(
        port,
        session,
        "cmd-thread",
        CREATE_THREAD,
        ask_first_thread_payload("thread-live"),
    );
    let (catalog, mut thread_ws) = subscribe_catalog_and_thread(port, session, "thread-live");
    command_payload(
        port,
        session,
        "cmd-send-1",
        SEND_MESSAGE,
        send_payload("thread-live", "msg-1", "Run turn", "automatic"),
    );
    wait_thread_event(&mut thread_ws, "pending approval", |event| {
        event["type"] == "approval_request.pending"
    });
    let agent_pid = wait_pid_file(pid_file);
    command_payload(
        port,
        session,
        "cmd-send-2",
        SEND_MESSAGE,
        send_payload("thread-live", "msg-2", "Queued", "queue"),
    );
    wait_thread_event(&mut thread_ws, "queued run", |event| {
        event["type"] == "run.created" && event["payload"]["status"] == "queued"
    });
    (catalog, agent_pid)
}

fn assert_single_prompt_and_cancelled_state(
    home: &TempHome,
    thread_id: &str,
    request_log_text: &str,
) {
    assert_eq!(
        count_log_lines(request_log_text, SESSION_PROMPT),
        EXPECTED_PROMPT_COUNT
    );
    assert_stored_runs_and_approval_cancelled(home, thread_id);
}

#[test]
fn a19_a38_b26_b123_delete_running_approval_and_queue_ends_agent_and_survives_restart() {
    let home = TempHome::new("engine-delete-a19");
    let workspace = workspace_folder(&home);
    let pid_file = home.path.join("a19.pid");
    let pid_text = pid_file.to_string_lossy().into_owned();
    let request_log_text = home
        .path
        .join("a19-requests.txt")
        .to_string_lossy()
        .into_owned();
    let (process, port, startup_token) = spawn_process(&home);
    let session = process_session(port, &startup_token);

    let args = [
        "--turn-script",
        "full",
        "--models",
        "default=Default",
        "--pid-file",
        &pid_text,
        "--request-log",
        &request_log_text,
    ];
    configure_local_agent(port, &session, "cmd-agent", &args);
    // Clear the ready-check pid file before the turn process writes its pid.
    let _ = std::fs::remove_file(&pid_file);
    let (mut catalog, agent_pid) =
        start_approval_and_queued_run(port, &session, &workspace, &pid_file);

    let deleted = command_payload(
        port,
        &session,
        "cmd-delete-live",
        DELETE_THREAD,
        json!({"thread_id": "thread-live"}),
    );
    assert!(assert_cursor_only(&deleted) > 0);
    wait_catalog_removed(&mut catalog, "thread-live");
    wait_process_ended(agent_pid);
    assert_deleted_hidden_and_repeat_safe(port, &session, "thread-live", &deleted);
    stop_and_assert_clean(process);

    assert_single_prompt_and_cancelled_state(&home, "thread-live", &request_log_text);
    assert_thread_absent_after_restart(&home, "thread-live");
    assert_single_prompt_and_cancelled_state(&home, "thread-live", &request_log_text);
}

fn body_contains(item: &ActivityItemRecord, field: &str, needle: &str) -> bool {
    matches!(record_field(&item.body, field), Ok(CoreValue::Text(text)) if text.contains(needle))
}

fn is_open_items_set(items: &[ActivityItemRecord]) -> bool {
    let has_text = items.iter().any(|item| {
        item.item_type == "message"
            && item.status == ACTIVITY_ITEM_STATUS_RUNNING
            && body_contains(item, "text", TEXT_MARKER)
    });
    let has_tool = items.iter().any(|item| {
        item.item_type == "command"
            && item.status == ACTIVITY_ITEM_STATUS_RUNNING
            && body_contains(item, "output", TOOL_MARKER)
    });
    let has_pending_tool = items.iter().any(|item| {
        item.item_type == "file_read"
            && item.status == ACTIVITY_ITEM_STATUS_PENDING
            && body_contains(item, "title", PENDING_TOOL_MARKER)
    });
    let open_plans = items
        .iter()
        .filter(|item| item.item_type == "plan" && item.status == ACTIVITY_ITEM_STATUS_RUNNING)
        .count();
    has_text && has_tool && has_pending_tool && open_plans >= MIN_OPEN_PLAN_COUNT
}

fn wait_open_items_stored(home: &TempHome, thread_id: &str) -> Vec<ActivityItemRecord> {
    let mut found = Vec::new();
    wait_until_ready(
        || {
            let open: Vec<ActivityItemRecord> = read_thread_items(home, thread_id)
                .into_iter()
                .filter(|item| is_open_item_status(&item.status))
                .collect();
            if open.len() >= OPEN_ITEM_COUNT && is_open_items_set(&open) {
                found = open;
                true
            } else {
                false
            }
        },
        "timed out waiting for open items",
    );
    found
}

fn assert_items_cancelled(home: &TempHome, thread_id: &str, expected: &[ActivityItemRecord]) {
    let items = read_thread_items(home, thread_id);
    assert!(
        items.iter().all(|item| !is_open_item_status(&item.status)),
        "open item remained after delete"
    );
    for before in expected {
        let after = items
            .iter()
            .find(|item| item.item_id == before.item_id)
            .expect("cancelled item preserved");
        assert_eq!(after.status, ACTIVITY_ITEM_STATUS_CANCELLED);
        assert_eq!(after.ordinal, before.ordinal);
        assert_eq!(after.body, before.body);
    }
    let has_pending_plan = items.iter().any(|item| {
        item.item_type == "plan"
            && format!("{:?}", item.body).contains(PENDING_PLAN_MARKER)
            && item.status == ACTIVITY_ITEM_STATUS_CANCELLED
    });
    assert!(has_pending_plan, "pending plan must end cancelled");
}

fn create_and_send(
    port: u16,
    session: &str,
    workspace: &str,
    thread_id: &str,
    message_id: &str,
    text: &str,
) {
    command_payload(
        port,
        session,
        "cmd-project",
        PROJECT_CREATE,
        project_payload("project-1", "DeleteCase", workspace),
    );
    command_payload(
        port,
        session,
        "cmd-thread",
        CREATE_THREAD,
        thread_payload("project-1", thread_id, "Delete thread"),
    );
    command_payload(
        port,
        session,
        "cmd-send",
        SEND_MESSAGE,
        send_payload(thread_id, message_id, text, "automatic"),
    );
}

#[test]
fn b26_b127_b29_delete_during_open_items_cancels_tool_text_and_plan_and_survives_restart() {
    let home = TempHome::new("engine-delete-open-items");
    let workspace = workspace_folder(&home);
    let pid_file = home.path.join("open-items.pid");
    let pid_text = pid_file.to_string_lossy().into_owned();
    let (process, port, startup_token) = spawn_process(&home);
    let session = process_session(port, &startup_token);

    configure_local_agent(
        port,
        &session,
        "cmd-agent",
        &[
            "--turn-script",
            "open-items",
            "--models",
            "default=Default",
            "--pid-file",
            &pid_text,
        ],
    );
    // Clear the ready-check pid file before the turn process writes its pid.
    let _ = std::fs::remove_file(&pid_file);
    create_and_send(
        port,
        &session,
        &workspace,
        "thread-open",
        "msg-open",
        "Open",
    );

    let open_before = wait_open_items_stored(&home, "thread-open");
    let agent_pid = wait_pid_file(&pid_file);
    let deleted = command_payload(
        port,
        &session,
        "cmd-delete-open",
        DELETE_THREAD,
        json!({"thread_id": "thread-open"}),
    );
    assert!(assert_cursor_only(&deleted) > 0);
    wait_process_ended(agent_pid);
    stop_and_assert_clean(process);

    assert_items_cancelled(&home, "thread-open", &open_before);
    assert_thread_absent_after_restart(&home, "thread-open");
    assert_items_cancelled(&home, "thread-open", &open_before);
}

fn assert_turn_start_cancelled_and_release_done(home: &TempHome, thread_id: &str) {
    let store = Store::open(state_home::database_path(&home.path)).expect("open store");
    let actions = store.actions_for_thread(thread_id).expect("thread actions");
    let start_actions: Vec<_> = actions
        .iter()
        .filter(|action| action.kind == START_TURN_ACTION_KIND)
        .collect();
    assert_eq!(start_actions.len(), EXPECTED_ACTION_COUNT);
    assert_eq!(start_actions[0].status, ActionStatus::Cancelled);
    assert_eq!(start_actions[0].attempt_count, EXPECTED_START_ATTEMPTS);

    let release_actions: Vec<_> = actions
        .iter()
        .filter(|action| action.kind == RELEASE_WORKER_ACTION_KIND)
        .collect();
    assert_eq!(release_actions.len(), EXPECTED_ACTION_COUNT);
    assert_eq!(release_actions[0].status, ActionStatus::Succeeded);
}

fn configure_gated_agent(port: u16, session: &str, gate_file: &Path, pid_file: &Path) {
    let gate_text = gate_file.to_string_lossy().into_owned();
    let pid_text = pid_file.to_string_lossy().into_owned();
    std::fs::write(gate_file, "ready").expect("write initial gate");
    configure_local_agent(
        port,
        session,
        "cmd-agent",
        &[
            "--turn-script",
            "full",
            "--models",
            "default=Default",
            "--handshake-wait-for",
            &gate_text,
            "--pid-file",
            &pid_text,
        ],
    );
    std::fs::remove_file(gate_file).expect("remove gate before turn");
    // Clear the ready-check pid file before the turn process writes its pid.
    let _ = std::fs::remove_file(pid_file);
}

#[test]
fn b26_b28_delete_during_turn_start_cancels_action_ends_agent_and_survives_restart() {
    let home = TempHome::new("engine-delete-turn-start");
    let workspace = workspace_folder(&home);
    let gate_file = home.path.join("handshake.gate");
    let pid_file = home.path.join("turn-start.pid");
    let (process, port, startup_token) = spawn_process(&home);
    let session = process_session(port, &startup_token);

    configure_gated_agent(port, &session, &gate_file, &pid_file);
    create_and_send(
        port,
        &session,
        &workspace,
        "thread-start",
        "msg-start",
        "Go",
    );

    let agent_pid = wait_pid_file(&pid_file);
    let deleted = command_payload(
        port,
        &session,
        "cmd-delete-start",
        DELETE_THREAD,
        json!({"thread_id": "thread-start"}),
    );
    assert!(assert_cursor_only(&deleted) > 0);
    wait_process_ended(agent_pid);
    stop_and_assert_clean(process);

    assert_turn_start_cancelled_and_release_done(&home, "thread-start");
    std::fs::write(&gate_file, "open").expect("recreate gate for restart");
    assert_thread_absent_after_restart(&home, "thread-start");
    assert_turn_start_cancelled_and_release_done(&home, "thread-start");
}
