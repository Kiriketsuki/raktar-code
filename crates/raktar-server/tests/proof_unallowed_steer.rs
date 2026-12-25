mod common;
mod provider_worker_support;
mod turn_support;

use std::fs;
use std::path::Path;
use std::time::Duration;

use provider_worker_support::{
    WorkerRig, agent_settings, args, fake_agent_path, fast_config, log_lines, save_agent,
    start_rig, stop_rig,
};
use raktar_core::{
    ACTIVITY_ITEM_RECORD_KIND, ACTIVITY_ITEM_STATUS_CANCELLED, ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST,
    ACTIVITY_ITEM_TYPE_MESSAGE, APPROVAL_REQUEST_RECORD_KIND, ATTEMPT_REASON_INITIAL,
    ATTEMPT_REASON_STEER_RESTART, ATTEMPT_STATUS_COMPLETED, ATTEMPT_STATUS_SUPERSEDED,
    DeliveryChoice, FIRST_ATTEMPT_ORDINAL, PERMISSION_MODE_ASK_FIRST, THREAD_STATUS_COMPLETED,
    THREAD_STATUS_RUNNING, approval_request_row_id, is_open_item_status, read_activity_item_record,
    read_approval_request_record,
};
use raktar_messages::{
    APPROVAL_REQUEST_STATE_CANCELLED, ActivityItemRecord, ApprovalDecision, AttemptRecord, Value,
    record_field,
};
use raktar_server::command_task::{CommandHandle, RunCommandOutcome};
use raktar_server::state_home;
use raktar_server::thread_parts::ThreadProjection;
use raktar_store::Store;

const PROJECT_ID: &str = "project-proof-a14";
const THREAD_ID: &str = "thread-proof-a14";
const CMD_AGENT_ID: &str = "cmd-agent";
const CMD_SEND_1_ID: &str = "cmd-send-1";
const CMD_STEER_1_ID: &str = "cmd-steer-1";
const CMD_DECLINE_2_ID: &str = "cmd-decline-2";
const MESSAGE_1_ID: &str = "message-1";
const MESSAGE_STEER_ID: &str = "message-steer-1";
const FIRST_MESSAGE_TEXT: &str = "Start work";
const STEER_MESSAGE_TEXT: &str = "Change direction";
const COMMAND_ITEM_TYPE: &str = "command";
const SECOND_ATTEMPT_ORDINAL: u64 = 2;
const EXPECTED_OUTCOME_CANCELLED: &str = "cancelled";
const ALLOWED_MARKER: &str = "Permission choice: allow-once";
const SESSION_PROMPT_LINE: &str = "session/prompt";
const SESSION_CANCEL_LINE: &str = "session/cancel";
const OUTCOME_FILE_NAME: &str = "permission-outcome.txt";
const REQUEST_LOG_FILE_NAME: &str = "requests-a14-02.txt";
const POLL_STEP: Duration = Duration::from_millis(10);

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn spec12_a14_02_steer_cancels_unseen_pending_request_without_running_command() {
    let rig = start_rig("proof-12-a14-02", fast_config()).await;
    let outcome_file = rig.home.path.join(OUTCOME_FILE_NAME);
    let outcome_path = outcome_file.to_string_lossy().into_owned();
    let request_log = turn_support::request_log(&rig, REQUEST_LOG_FILE_NAME);
    save_fake_agent(&rig, &outcome_path, &request_log).await;
    turn_support::seed_ready_with_mode(&rig, PROJECT_ID, THREAD_ID, PERMISSION_MODE_ASK_FIRST)
        .await;
    let handle = rig.system.handle();
    let run_1 = turn_support::send_run_id(
        &handle,
        CMD_SEND_1_ID,
        THREAD_ID,
        MESSAGE_1_ID,
        FIRST_MESSAGE_TEXT,
        DeliveryChoice::Automatic,
    )
    .await;
    let (running, first_request_id) = wait_running_with_one_pending(&rig, &run_1).await;
    let attempt_1_id = running_attempt_id(&running, &run_1);
    let steer_run = turn_support::send_run_id(
        &handle,
        CMD_STEER_1_ID,
        THREAD_ID,
        MESSAGE_STEER_ID,
        STEER_MESSAGE_TEXT,
        DeliveryChoice::Steer,
    )
    .await;
    assert_eq!(steer_run, run_1);
    let (after_steer, second_request_id) =
        wait_attempt_two_pending(&rig, &run_1, &first_request_id).await;
    let outcome = wait_outcome_file(&outcome_file).await;
    assert_eq!(outcome, EXPECTED_OUTCOME_CANCELLED);
    assert_cancelled_request_record(&rig.home, &first_request_id);
    assert_attempt_one_never_allowed(&after_steer, &run_1, &attempt_1_id, &first_request_id);
    assert_request_log_order(Path::new(&request_log));
    decline_request(&handle, CMD_DECLINE_2_ID, &second_request_id).await;
    let completed =
        turn_support::wait_run_status(&rig, THREAD_ID, &run_1, THREAD_STATUS_COMPLETED).await;
    assert_completed_attempts(&completed, &run_1, &attempt_1_id);
    drop(handle);
    stop_rig(rig).await;
}

async fn save_fake_agent(rig: &WorkerRig, outcome_path: &str, log_path: &str) {
    let binary = fake_agent_path();
    let flags = [
        "--turn-script",
        "full",
        "--permission-outcome-file",
        outcome_path,
        "--request-log",
        log_path,
    ];
    save_agent(rig, CMD_AGENT_ID, agent_settings(&binary, &args(&flags))).await;
}

async fn wait_running_with_one_pending(
    rig: &WorkerRig,
    run_id: &str,
) -> (ThreadProjection, String) {
    let projection = turn_support::wait_projection(rig, THREAD_ID, |projection| {
        let is_running = projection
            .runs
            .iter()
            .any(|run| run.run_id == run_id && run.status == THREAD_STATUS_RUNNING);
        is_running && projection.pending_requests.len() == 1
    })
    .await;
    let request_id = projection.pending_requests[0].request_id.clone();
    (projection, request_id)
}

async fn wait_attempt_two_pending(
    rig: &WorkerRig,
    run_id: &str,
    first_request_id: &str,
) -> (ThreadProjection, String) {
    let projection = turn_support::wait_projection(rig, THREAD_ID, |projection| {
        let has_first = projection
            .pending_requests
            .iter()
            .any(|request| request.request_id == first_request_id);
        let has_second = projection
            .pending_requests
            .iter()
            .any(|request| request.request_id != first_request_id);
        let is_running = projection
            .runs
            .iter()
            .any(|run| run.run_id == run_id && run.status == THREAD_STATUS_RUNNING);
        !has_first && has_second && is_running
    })
    .await;
    let second_request_id = projection
        .pending_requests
        .iter()
        .find(|request| request.request_id != first_request_id)
        .expect("attempt two pending request")
        .request_id
        .clone();
    (projection, second_request_id)
}

async fn wait_outcome_file(path: &Path) -> String {
    let deadline = tokio::time::Instant::now() + common::WAIT_TIMEOUT;
    loop {
        if let Ok(text) = fs::read_to_string(path) {
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for permission outcome file"
        );
        tokio::time::sleep(POLL_STEP).await;
    }
}

async fn decline_request(handle: &CommandHandle, command_id: &str, request_id: &str) {
    let reply = tokio::time::timeout(
        common::WAIT_TIMEOUT,
        handle.answer_approval_request(
            command_id,
            THREAD_ID,
            request_id,
            ApprovalDecision::Decline,
        ),
    )
    .await
    .expect("decline timeout")
    .expect("decline result");
    assert!(
        matches!(reply.outcome, RunCommandOutcome::Accepted { .. }),
        "decline must be accepted: {reply:?}"
    );
}

fn running_attempt_id(projection: &ThreadProjection, run_id: &str) -> String {
    let run = projection
        .runs
        .iter()
        .find(|row| row.run_id == run_id)
        .expect("running run");
    let attempt_id = run.current_attempt.clone().expect("attempt one id");
    let attempt = projection
        .attempts
        .iter()
        .find(|row| row.attempt_id == attempt_id)
        .expect("attempt one row");
    assert_eq!(attempt.ordinal, FIRST_ATTEMPT_ORDINAL);
    attempt_id
}

fn assert_cancelled_request_record(home: &common::TempHome, request_id: &str) {
    let store = Store::open(state_home::database_path(&home.path)).expect("open store");
    let record_text = store
        .read_model_row(APPROVAL_REQUEST_RECORD_KIND, request_id)
        .expect("read approval request row")
        .expect("approval request row");
    let record = read_approval_request_record(&record_text).expect("decode approval request");
    assert_eq!(record.state, APPROVAL_REQUEST_STATE_CANCELLED);
    assert!(record.approval_decision.is_none());
    assert!(record.resolved_at.is_some());
    let row_id = approval_request_row_id(request_id);
    let item_text = store
        .read_model_row(ACTIVITY_ITEM_RECORD_KIND, &row_id)
        .expect("read request activity item")
        .expect("request activity item");
    let item = read_activity_item_record(&item_text).expect("decode request activity item");
    assert_eq!(item.status, ACTIVITY_ITEM_STATUS_CANCELLED);
}

fn assert_attempt_one_never_allowed(
    projection: &ThreadProjection,
    run_id: &str,
    attempt_1_id: &str,
    first_request_id: &str,
) {
    let attempt_1_items: Vec<&ActivityItemRecord> = projection
        .items
        .iter()
        .filter(|item| {
            item.run_id.as_deref() == Some(run_id)
                && item.attempt_id.as_deref() == Some(attempt_1_id)
        })
        .collect();
    assert!(!attempt_1_items.is_empty());
    let first_row_id = approval_request_row_id(first_request_id);
    let mut saw_cancelled_command = false;
    let mut saw_cancelled_request = false;
    for item in attempt_1_items {
        assert!(!is_open_item_status(&item.status));
        if item.item_type == COMMAND_ITEM_TYPE {
            assert_eq!(item.status, ACTIVITY_ITEM_STATUS_CANCELLED);
            saw_cancelled_command = true;
        } else if item.item_type == ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST
            && item.item_id == first_row_id
        {
            assert_eq!(item.status, ACTIVITY_ITEM_STATUS_CANCELLED);
            saw_cancelled_request = true;
        } else if item.item_type == ACTIVITY_ITEM_TYPE_MESSAGE {
            let text = message_text(item);
            assert!(
                !text.contains(ALLOWED_MARKER),
                "attempt one must not allow the command: {text}"
            );
        }
    }
    assert!(
        saw_cancelled_command,
        "missing cancelled attempt one command"
    );
    assert!(
        saw_cancelled_request,
        "missing cancelled attempt one request"
    );
}

fn message_text(item: &ActivityItemRecord) -> &str {
    match record_field(&item.body, "text") {
        Ok(Value::Text(text)) => text.as_str(),
        _ => "",
    }
}

fn assert_request_log_order(path: &Path) {
    let lines = log_lines(path);
    let prompt_positions: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter_map(|(index, line)| (line == SESSION_PROMPT_LINE).then_some(index))
        .collect();
    assert_eq!(
        prompt_positions.len(),
        2,
        "expected two prompts in {lines:?}"
    );
    let cancel_index = lines
        .iter()
        .position(|line| line == SESSION_CANCEL_LINE)
        .unwrap_or_else(|| panic!("missing {SESSION_CANCEL_LINE} in {lines:?}"));
    assert!(prompt_positions[0] < cancel_index);
    assert!(cancel_index < prompt_positions[1]);
}

fn assert_completed_attempts(projection: &ThreadProjection, run_id: &str, attempt_1_id: &str) {
    assert!(projection.pending_requests.is_empty());
    let mut attempts: Vec<&AttemptRecord> = projection
        .attempts
        .iter()
        .filter(|attempt| attempt.run_id == run_id)
        .collect();
    attempts.sort_by_key(|attempt| attempt.ordinal);
    assert_eq!(attempts.len(), 2);
    assert_eq!(attempts[0].attempt_id, attempt_1_id);
    assert_eq!(attempts[0].ordinal, FIRST_ATTEMPT_ORDINAL);
    assert_eq!(attempts[0].status, ATTEMPT_STATUS_SUPERSEDED);
    assert_eq!(attempts[0].reason, ATTEMPT_REASON_INITIAL);
    assert_eq!(attempts[1].ordinal, SECOND_ATTEMPT_ORDINAL);
    assert_eq!(attempts[1].status, ATTEMPT_STATUS_COMPLETED);
    assert_eq!(attempts[1].reason, ATTEMPT_REASON_STEER_RESTART);
    assert_ne!(attempts[1].attempt_id, attempt_1_id);
}
