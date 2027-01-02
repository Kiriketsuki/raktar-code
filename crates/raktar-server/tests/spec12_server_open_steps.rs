mod common;
mod provider_worker_support;
mod turn_support;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::process::{kill_matching_process, wait_process_gone};
use provider_worker_support::{
    WorkerRig, agent_settings, args, fake_agent_path, fast_config, save_agent, start_rig, stop_rig,
};
use raktar_core::{
    ACTIVITY_ITEM_RECORD_KIND, APPROVAL_REQUEST_RECORD_KIND, DeliveryChoice,
    PERMISSION_MODE_ASK_FIRST, THREAD_STATUS_COMPLETED, THREAD_STATUS_FAILED,
    THREAD_STATUS_INTERRUPTED, THREAD_STATUS_RUNNING, approval_request_row_id,
    read_activity_item_record, read_approval_request_record,
};
use raktar_messages::{
    APPROVAL_REQUEST_STATE_CANCELLED, APPROVAL_REQUEST_STATE_PENDING,
    APPROVAL_REQUEST_STATE_RESOLVED, ActivityItemRecord, ApprovalDecision, ApprovalRequestRecord,
    Value as CoreValue, record_field,
};
use raktar_provider_acp::MAX_AGENT_LINE_BYTES;
use raktar_server::command_task::RunCommandOutcome;
use raktar_server::provider_worker::{ApprovalStatus, ProviderWorkerConfig};
use raktar_server::state_home;
use raktar_store::Store;
use serde_json::{Value, json};
use turn_support::{
    seed_ready_with_mode, send_run_id, stop_thread, wait_projection, wait_run_status,
};

const LINE_WRAPPER_HEADROOM_BYTES: usize = 1024;
const SAFE_STARTUP_TIMEOUT: Duration = Duration::from_millis(2_000);
const SHORT_LIMIT: Duration = Duration::from_millis(250);
const HOLD_PAST_LIMIT: Duration = Duration::from_millis(2_300);
const STOP_CONFIRM_TIMEOUT: Duration = Duration::from_secs(5);
const FILE_POLL_INTERVAL: Duration = Duration::from_millis(10);
const FILE_WAIT_TIMEOUT: Duration = Duration::from_secs(15);
const PROCESS_EXIT_TIMEOUT: Duration = Duration::from_secs(15);
const PROJECT_ID: &str = "project-1";
const THREAD_COMMAND: &str = "thread-command-bound";
const THREAD_REASON: &str = "thread-reason-bound";
const THREAD_WAIT: &str = "thread-approval-wait";
const THREAD_STOP: &str = "thread-approval-stop";
const THREAD_EXIT: &str = "thread-approval-exit";
const SAVE_CMD_ID: &str = "cmd-save-agent";
const SEND_CMD_ID: &str = "cmd-send";
const MESSAGE_ID: &str = "message-1";
const MESSAGE_TEXT: &str = "Run one turn";
const ANSWER_CMD_ID: &str = "cmd-answer";
const STOP_CMD_ID: &str = "cmd-stop";
const TOOL_CALL_FILE: &str = "tool-call.json";
const PID_FILE: &str = "agent.pid";
const SCRIPTED_TOOL: &str = "scripted-tool";
const TOOL_TITLE: &str = "Run scripted command";
const SHORT_COMMAND: &str = "echo ok";
const DETAIL_FIELD: &str = "detail";
const REASON_FIELD: &str = "reason";

struct FakeAgentCleanupGuard {
    program_name: String,
    home_marker: String,
    pid_file: PathBuf,
}

impl FakeAgentCleanupGuard {
    fn new(home_path: &Path, pid_file: PathBuf) -> Self {
        let program_name = fake_agent_path()
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
            .to_string();
        Self {
            program_name,
            home_marker: home_path.to_string_lossy().into_owned(),
            pid_file,
        }
    }
}

impl Drop for FakeAgentCleanupGuard {
    fn drop(&mut self) {
        if let Some(pid) = read_pid(&self.pid_file) {
            kill_matching_process(pid, &self.program_name, &self.home_marker);
        }
    }
}

fn short_wait_config() -> ProviderWorkerConfig {
    let mut config = fast_config();
    config.startup_timeout = SAFE_STARTUP_TIMEOUT;
    config.stop_confirmation_timeout = SHORT_LIMIT;
    config.close_session_timeout = SHORT_LIMIT;
    config
}

fn short_stop_wait_config() -> ProviderWorkerConfig {
    let mut config = short_wait_config();
    // Avoid a scheduling race while the agent confirms stop.
    config.stop_confirmation_timeout = STOP_CONFIRM_TIMEOUT;
    config
}

fn read_pid(path: &Path) -> Option<u32> {
    fs::read_to_string(path)
        .ok()
        .and_then(|text| text.trim().parse::<u32>().ok())
}

async fn wait_pid_file(path: &Path, limit: Duration) -> u32 {
    let deadline = Instant::now() + limit;
    loop {
        if let Some(pid) = read_pid(path) {
            return pid;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for pid file {}",
            path.display()
        );
        tokio::time::sleep(FILE_POLL_INTERVAL).await;
    }
}

fn write_tool_call_file(home: &Path, tool_call: &Value) -> String {
    let path = home.join(TOOL_CALL_FILE);
    fs::write(&path, tool_call.to_string()).expect("write tool call file");
    path.to_string_lossy().into_owned()
}

fn open_store(rig: &WorkerRig) -> Store {
    Store::open(state_home::database_path(&rig.home.path)).expect("open store")
}

fn read_approval_record(rig: &WorkerRig, request_id: &str) -> ApprovalRequestRecord {
    let store = open_store(rig);
    let text = store
        .read_model_row(APPROVAL_REQUEST_RECORD_KIND, request_id)
        .expect("read approval record")
        .expect("approval record exists");
    read_approval_request_record(&text).expect("decode approval record")
}

fn read_approval_row(rig: &WorkerRig, request_id: &str) -> ActivityItemRecord {
    let store = open_store(rig);
    let row_id = approval_request_row_id(request_id);
    let text = store
        .read_model_row(ACTIVITY_ITEM_RECORD_KIND, &row_id)
        .expect("read approval row")
        .expect("approval row exists");
    read_activity_item_record(&text).expect("decode approval row")
}

fn assert_row_field_exact(row: &ActivityItemRecord, field: &str, expected: &str) {
    let actual = match record_field(&row.body, field).expect("stored field") {
        CoreValue::Text(text) => text,
        other => panic!("expected text field {field}, got {other:?}"),
    };
    assert_eq!(actual.len(), expected.len(), "{field} length mismatch");
    assert!(actual == expected, "{field} did not match full payload");
}

async fn start_ask_first_turn(rig: &WorkerRig, thread_id: &str) -> String {
    seed_ready_with_mode(rig, PROJECT_ID, thread_id, PERMISSION_MODE_ASK_FIRST).await;
    send_run_id(
        &rig.system.handle(),
        SEND_CMD_ID,
        thread_id,
        MESSAGE_ID,
        MESSAGE_TEXT,
        DeliveryChoice::Automatic,
    )
    .await
}

fn worker_has_pending(rig: &WorkerRig, request_id: &str) -> bool {
    rig.workers.snapshot().approvals.iter().any(|approval| {
        approval.request_id == request_id && approval.status == ApprovalStatus::Pending
    })
}

async fn wait_pending_request_id(rig: &WorkerRig, thread_id: &str) -> String {
    let projection = wait_projection(rig, thread_id, |proj| {
        proj.pending_requests
            .iter()
            .any(|req| req.state == APPROVAL_REQUEST_STATE_PENDING)
    })
    .await;
    let request_id = projection
        .pending_requests
        .iter()
        .find(|req| req.state == APPROVAL_REQUEST_STATE_PENDING)
        .expect("pending request")
        .request_id
        .clone();
    assert!(
        worker_has_pending(rig, &request_id),
        "worker snapshot missing pending approval {request_id}"
    );
    request_id
}

async fn assert_still_pending_after_hold(
    rig: &WorkerRig,
    thread_id: &str,
    run_id: &str,
    request_id: &str,
) {
    tokio::time::sleep(HOLD_PAST_LIMIT).await;
    assert!(
        worker_has_pending(rig, request_id),
        "worker dropped pending approval before action"
    );
    let projection = wait_projection(rig, thread_id, |_| true).await;
    let pending = projection
        .pending_requests
        .iter()
        .any(|req| req.request_id == request_id && req.state == APPROVAL_REQUEST_STATE_PENDING);
    assert!(pending, "projection dropped pending approval before action");
    let running = projection
        .runs
        .iter()
        .any(|run| run.run_id == run_id && run.status == THREAD_STATUS_RUNNING);
    assert!(running, "run stopped before approval action");
}

async fn approve_and_complete(rig: &WorkerRig, thread_id: &str, run_id: &str, request_id: &str) {
    let reply = rig
        .system
        .handle()
        .answer_approval_request(
            ANSWER_CMD_ID,
            thread_id,
            request_id,
            ApprovalDecision::Approve,
        )
        .await
        .expect("answer approval request");
    assert!(
        matches!(reply.outcome, RunCommandOutcome::Accepted { .. }),
        "approval answer must be accepted"
    );
    let _ = wait_run_status(rig, thread_id, run_id, THREAD_STATUS_COMPLETED).await;
}

async fn run_line_bound_rig(name: &str, tool_call: &Value) -> WorkerRig {
    let rig = start_rig(name, fast_config()).await;
    let tool_call_path = write_tool_call_file(&rig.home.path, tool_call);
    let settings = agent_settings(
        &fake_agent_path(),
        &args(&[
            "--turn-script",
            "full",
            "--raw-permission-tool-call-file",
            &tool_call_path,
        ]),
    );
    save_agent(&rig, SAVE_CMD_ID, settings).await;
    rig
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 12 A10, B19, B21: command detail near the 16 MiB line bound stays whole.
async fn spec12_a10_b19_b21_server_stores_command_at_line_bound() {
    let payload_len = MAX_AGENT_LINE_BYTES - LINE_WRAPPER_HEADROOM_BYTES;
    let command = "c".repeat(payload_len);
    let tool_call = json!({
        "toolCallId": SCRIPTED_TOOL,
        "title": TOOL_TITLE,
        "kind": "execute",
        "rawInput": {"command": command},
    });
    let rig = run_line_bound_rig("spec12-command-bound", &tool_call).await;
    let run_id = start_ask_first_turn(&rig, THREAD_COMMAND).await;
    let request_id = wait_pending_request_id(&rig, THREAD_COMMAND).await;
    let record = read_approval_record(&rig, &request_id);
    assert_eq!(record.state, APPROVAL_REQUEST_STATE_PENDING);
    let row = read_approval_row(&rig, &request_id);
    assert_row_field_exact(&row, DETAIL_FIELD, &command);
    approve_and_complete(&rig, THREAD_COMMAND, &run_id, &request_id).await;
    let after = read_approval_row(&rig, &request_id);
    assert_row_field_exact(&after, DETAIL_FIELD, &command);
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 12 A10, B19, B21: reason text near the 16 MiB line bound stays whole.
async fn spec12_a10_b19_b21_server_stores_reason_at_line_bound() {
    let payload_len = MAX_AGENT_LINE_BYTES - LINE_WRAPPER_HEADROOM_BYTES;
    let reason = "r".repeat(payload_len);
    let tool_call = json!({
        "toolCallId": SCRIPTED_TOOL,
        "title": TOOL_TITLE,
        "kind": "execute",
        "reason": reason,
        "rawInput": {"command": SHORT_COMMAND},
    });
    let rig = run_line_bound_rig("spec12-reason-bound", &tool_call).await;
    let run_id = start_ask_first_turn(&rig, THREAD_REASON).await;
    let request_id = wait_pending_request_id(&rig, THREAD_REASON).await;
    let record = read_approval_record(&rig, &request_id);
    assert_eq!(record.state, APPROVAL_REQUEST_STATE_PENDING);
    let stored_reason = record.reason.as_deref().expect("pending record reason");
    assert_eq!(stored_reason.len(), reason.len());
    assert!(stored_reason == reason, "pending record reason truncated");
    let row = read_approval_row(&rig, &request_id);
    assert_row_field_exact(&row, REASON_FIELD, &reason);
    approve_and_complete(&rig, THREAD_REASON, &run_id, &request_id).await;
    let after = read_approval_row(&rig, &request_id);
    assert_row_field_exact(&after, REASON_FIELD, &reason);
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 12 A11, B22: server approval wait has no limit until answered.
async fn spec12_a11_b22_server_approval_wait_has_no_limit_until_answered() {
    let rig = start_rig("spec12-approval-wait", short_wait_config()).await;
    let settings = agent_settings(&fake_agent_path(), &args(&["--turn-script", "full"]));
    save_agent(&rig, SAVE_CMD_ID, settings).await;
    let run_id = start_ask_first_turn(&rig, THREAD_WAIT).await;
    let request_id = wait_pending_request_id(&rig, THREAD_WAIT).await;
    assert_still_pending_after_hold(&rig, THREAD_WAIT, &run_id, &request_id).await;
    approve_and_complete(&rig, THREAD_WAIT, &run_id, &request_id).await;
    let record = read_approval_record(&rig, &request_id);
    assert_eq!(record.state, APPROVAL_REQUEST_STATE_RESOLVED);
    assert!(!worker_has_pending(&rig, &request_id));
    stop_rig(rig).await;
}

async fn run_stop_cancels_pending_approval() {
    let rig = start_rig("spec12-approval-stop", short_stop_wait_config()).await;
    let settings = agent_settings(&fake_agent_path(), &args(&["--turn-script", "full"]));
    save_agent(&rig, SAVE_CMD_ID, settings).await;
    let run_id = start_ask_first_turn(&rig, THREAD_STOP).await;
    let request_id = wait_pending_request_id(&rig, THREAD_STOP).await;
    assert_still_pending_after_hold(&rig, THREAD_STOP, &run_id, &request_id).await;
    let _ = stop_thread(&rig.system.handle(), STOP_CMD_ID, THREAD_STOP).await;
    let _ = wait_run_status(&rig, THREAD_STOP, &run_id, THREAD_STATUS_INTERRUPTED).await;
    let record = read_approval_record(&rig, &request_id);
    assert_eq!(record.state, APPROVAL_REQUEST_STATE_CANCELLED);
    assert!(!worker_has_pending(&rig, &request_id));
    stop_rig(rig).await;
}

async fn run_agent_exit_cancels_pending_approval() {
    let rig = start_rig("spec12-approval-exit", short_wait_config()).await;
    let pid_path = rig.home.path.join(PID_FILE);
    let pid_arg = pid_path.to_string_lossy().into_owned();
    let guard = FakeAgentCleanupGuard::new(&rig.home.path, pid_path.clone());
    let settings = agent_settings(
        &fake_agent_path(),
        &args(&["--turn-script", "full", "--pid-file", &pid_arg]),
    );
    save_agent(&rig, SAVE_CMD_ID, settings).await;
    let run_id = start_ask_first_turn(&rig, THREAD_EXIT).await;
    let request_id = wait_pending_request_id(&rig, THREAD_EXIT).await;
    let agent_pid = wait_pid_file(&pid_path, FILE_WAIT_TIMEOUT).await;
    assert_still_pending_after_hold(&rig, THREAD_EXIT, &run_id, &request_id).await;
    kill_matching_process(agent_pid, &guard.program_name, &guard.home_marker);
    assert!(wait_process_gone(agent_pid, PROCESS_EXIT_TIMEOUT));
    let _ = wait_run_status(&rig, THREAD_EXIT, &run_id, THREAD_STATUS_FAILED).await;
    let record = read_approval_record(&rig, &request_id);
    assert_eq!(record.state, APPROVAL_REQUEST_STATE_CANCELLED);
    assert!(!worker_has_pending(&rig, &request_id));
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 12 A11, B22: stop and agent exit end a waiting approval cleanly.
async fn spec12_a11_b22_server_approval_wait_ends_on_stop_and_agent_exit() {
    run_stop_cancels_pending_approval().await;
    run_agent_exit_cancels_pending_approval().await;
}
