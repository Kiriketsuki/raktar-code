//! Integration tests for spec 05 worker capabilities, approvals, reopen fallback, and version 2.
//! Covers rows P3-7, P3-9, P3-17, P3-19, and A24L-2.

mod common;
mod conversation_support;
mod engine_support;
mod provider_worker_support;
mod turn_support;

use std::collections::HashSet;
use std::path::Path;

use common::{TempHome, parse_logs};
use conversation_support::{
    PROJECT_ID, RunningServer, THREAD_ID, count_log_line, log_lines, poll_thread_projection,
    thread_projection,
};
use engine_support::{
    command_payload, fake_agent_path as server_fake_agent_path, send_payload, workspace_folder,
};
use provider_worker_support::{
    WorkerRig, agent_settings, args, fake_agent_path, fast_config, next_event, save_agent,
    start_accepted, start_rig, stop_rig, turn_request, wait_turn_end_and_approval,
};
use raktar_core::{
    ACTIVITY_ITEM_RECORD_KIND, ACTIVITY_ITEM_STATUS_CANCELLED, ACTIVITY_ITEM_STATUS_WAITING,
    ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST, ACTIVITY_ITEM_TYPE_ERROR, ACTIVITY_ITEM_TYPE_NOTICE,
    APPROVAL_REQUEST_RECORD_KIND, CONVERSATION_LOST_NOTICE_TEXT, DeliveryChoice, LOCAL_PROVIDER_ID,
    PERMISSION_MODE_UNRESTRICTED, RequestKind, THREAD_STATUS_COMPLETED, THREAD_STATUS_FAILED,
    ToolKind, WORK_STYLE_NORMAL, read_activity_item_record, read_approval_request_record,
};
use raktar_messages::{
    APPROVAL_REQUEST_STATE_CANCELLED, ApprovalDecision, PermissionMode, RequestAnswer,
    RequestAnswerReply, WorkStyle,
};
use raktar_server::command_task::{CommandSystem, CreateThreadInput, ThreadCreateOutcome};
use raktar_server::follow_up_task::FollowUpConfig;
use raktar_server::identity::load_or_create_environment_identity;
use raktar_server::provider_worker::{ProviderEvent, ProviderTurnStatus};
use raktar_server::state_home;
use raktar_store::Store;
use raktar_wire::{CREATE_THREAD, SEND_MESSAGE};
use serde_json::json;

const THREAD_A: &str = "thread-reopen-a";
const THREAD_B: &str = "thread-reopen-b";
const MODEL_ALPHA_ARG: &str = "model-a=Alpha";
const MODEL_ALPHA_ID: &str = "model-a";
const DEFAULT_MODEL: &str = "default";
const AGENT_MODELS: &str = "default=Default,other=Other";
const PERMISSION_MODE_ASK_FIRST: &str = "ask_first";
const WORK_STYLE_NORMAL_TEXT: &str = "normal_work";
const DELIVERY_AUTOMATIC: &str = "automatic";
const OUTCOME_FILE_NAME: &str = "permission-outcome.txt";
const RUN_COUNTER_FILE_NAME: &str = "run-counter.log";
const PID_LOG_FILE_NAME: &str = "new-session-pids.log";
const REQUEST_LOG_FILE_NAME: &str = "requests.log";
const FAIL_LOAD_RUN_LIMIT: &str = "3";
const SESSION_NEW_LINE: &str = "session/new";
const SESSION_LOAD_LINE: &str = "session/load";
const OUTCOME_ALLOW_ONCE: &str = "allow-once";
const OUTCOME_REJECT_ONCE: &str = "reject-once";
const OUTCOME_CANCELLED: &str = "cancelled";
const EVENT_SERVER_STOPPED: &str = "server_stopped";
const EVENT_SERVER_STOP_CUT: &str = "server_stop_cut";
const WARNING_STATUS: &str = "warning";
const PROTOCOL_VERSION_2_TAG: &str = "protocol-version-2";
const SINGLE_ROW_COUNT: usize = 1;
const ROUND_ONE_PID_COUNT: usize = 2;
const ROUND_TWO_PID_COUNT: usize = 3;
const ROUND_TWO_LOAD_COUNT: usize = 2;

fn home_file(home: &TempHome, name: &str) -> String {
    home.path.join(name).to_string_lossy().into_owned()
}

fn read_trimmed(path: &str) -> String {
    std::fs::read_to_string(path)
        .expect("read output file")
        .trim()
        .to_string()
}

fn assert_base_capabilities(report: &raktar_provider_acp::CapabilityReport) {
    assert!(report.turns.interrupt);
    assert!(report.approvals.command);
    assert!(report.policy.permission_policy_enforced_at_client_boundary);
    assert!(!report.sessions.many_conversations_per_worker);
}

async fn run_capability_case(
    name: &str,
    command_id: &str,
    thread_id: &str,
    model: &str,
    agent_args: &[&str],
    expect_agent_flags: bool,
) {
    let rig = start_rig(name, fast_config()).await;
    save_agent(
        &rig,
        command_id,
        agent_settings(&fake_agent_path(), &args(agent_args)),
    )
    .await;
    let mut request = turn_request(
        thread_id,
        &rig.workspace,
        PermissionMode::AskFirst,
        WorkStyle::Normal,
    );
    request.model = model.to_string();
    let (status, error, _) = provider_worker_support::simple_turn(&rig, request).await;
    assert_eq!(status, ProviderTurnStatus::Completed);
    assert!(error.is_none());
    let snapshot = rig.workers.snapshot();
    assert_eq!(snapshot.workers.len(), SINGLE_ROW_COUNT);
    let report = &snapshot.workers[0].capability_report;
    assert_base_capabilities(report);
    assert_eq!(report.sessions.model_switch, expect_agent_flags);
    assert_eq!(report.conversations.snapshot_read, expect_agent_flags);
    assert_eq!(report.checkpoints.agent_reads_snapshot, expect_agent_flags);
    stop_rig(rig).await;
}

// Spec 05 A2, B3, and B5 (row P3-7): worker capability report holds base and agent values.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn spec05_a2_b3_b5_worker_capability_report_holds_base_and_agent_values() {
    run_capability_case(
        "cap-with-agent-flags",
        "cmd-cap-full",
        "thread-cap-full",
        MODEL_ALPHA_ID,
        &[
            "--turn-script",
            "end-turn",
            "--models",
            MODEL_ALPHA_ARG,
            "--load-session",
        ],
        true,
    )
    .await;
    run_capability_case(
        "cap-without-agent-flags",
        "cmd-cap-bare",
        "thread-cap-bare",
        DEFAULT_MODEL,
        &["--turn-script", "end-turn"],
        false,
    )
    .await;
}

fn create_ask_first_thread(server: &RunningServer, command_id: &str) {
    let thread = command_payload(
        server.port,
        &server.session,
        command_id,
        CREATE_THREAD,
        json!({
            "thread_id": THREAD_ID,
            "project_id": PROJECT_ID,
            "title": "Ask first thread",
            "provider_id": LOCAL_PROVIDER_ID,
            "model": DEFAULT_MODEL,
            "permission_mode": PERMISSION_MODE_ASK_FIRST,
            "work_style": WORK_STYLE_NORMAL_TEXT,
        }),
    );
    assert_eq!(thread["thread_id"], THREAD_ID);
}

fn assert_waiting_approval_cancelled(home: &TempHome) {
    let store = Store::open(state_home::database_path(&home.path)).expect("open store");
    let approval_rows = store
        .read_model_rows(APPROVAL_REQUEST_RECORD_KIND)
        .expect("read approval request rows");
    assert_eq!(approval_rows.len(), SINGLE_ROW_COUNT);
    let request = read_approval_request_record(&approval_rows[0].record_text)
        .expect("decode approval request record");
    assert_eq!(request.state, APPROVAL_REQUEST_STATE_CANCELLED);

    let activity_rows = store
        .read_model_rows(ACTIVITY_ITEM_RECORD_KIND)
        .expect("read activity item rows");
    let mut found = false;
    for row in activity_rows {
        let item = read_activity_item_record(&row.record_text).expect("decode activity item");
        if item.thread_id == THREAD_ID && item.item_type == ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST {
            assert_eq!(item.status, ACTIVITY_ITEM_STATUS_CANCELLED);
            found = true;
        }
    }
    assert!(found, "expected cancelled approval activity item row");
}

// Spec 05 A10 and A73 (row P3-9): orderly stop cancels an already waiting approval request.
#[test]
fn spec05_a10_a73_orderly_stop_cancels_pending_approval_request() {
    let home = TempHome::new("spec05-stop-waiting-approval");
    let outcome_path = home_file(&home, OUTCOME_FILE_NAME);
    let workspace = workspace_folder(&home);
    let binary = server_fake_agent_path();
    let arguments = [
        "--turn-script",
        "full",
        "--permission-outcome-file",
        outcome_path.as_str(),
        "--models",
        AGENT_MODELS,
    ];
    let mut server = RunningServer::start(&home);
    server.configure_agent("cmd-agent-waiting", &binary, &arguments);
    server.create_project(&workspace);
    create_ask_first_thread(&server, "cmd-thread-waiting");
    let sent = command_payload(
        server.port,
        &server.session,
        "cmd-send-waiting",
        SEND_MESSAGE,
        send_payload(THREAD_ID, "msg-1", "Wait on approval", DELIVERY_AUTOMATIC),
    );
    assert!(sent["cursor"].as_i64().is_some());
    let _waiting = poll_thread_projection(
        server.port,
        &server.session,
        THREAD_ID,
        engine_support::FRAME_TIMEOUT,
        "waiting approval request",
        |projection| {
            projection["items"].as_array().is_some_and(|items| {
                items.iter().any(|item| {
                    item["type"] == ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST
                        && item["status"] == ACTIVITY_ITEM_STATUS_WAITING
                })
            })
        },
    );
    let output = server.stop_in_order();
    let logs = parse_logs(&output.stderr);
    assert!(logs.iter().any(|log| log["event"] == EVENT_SERVER_STOPPED));
    assert!(!logs.iter().any(|log| log["event"] == EVENT_SERVER_STOP_CUT));
    assert_eq!(read_trimmed(&outcome_path), OUTCOME_CANCELLED);
    assert_waiting_approval_cancelled(&home);
}

async fn open_rig_in_home(home: TempHome, workspace: &Path) -> WorkerRig {
    let identity = load_or_create_environment_identity(&home.path).expect("identity");
    let store = Store::open(state_home::database_path(&home.path)).expect("open store");
    let mut system =
        CommandSystem::start_with_follow_up(store, identity, FollowUpConfig::default())
            .expect("command system");
    let workers = system.start_provider_workers(fast_config());
    WorkerRig {
        home,
        system,
        workers,
        workspace: workspace.to_path_buf(),
    }
}

async fn create_second_thread(rig: &WorkerRig, thread_id: &str) {
    let reply = rig
        .system
        .handle()
        .create_thread(CreateThreadInput {
            command_id: "cmd-thread-b",
            thread_id: Some(thread_id),
            project_id: PROJECT_ID,
            title: "Thread B",
            provider: LOCAL_PROVIDER_ID,
            model: turn_support::MODEL,
            permission_mode: PERMISSION_MODE_UNRESTRICTED,
            work_style: WORK_STYLE_NORMAL,
        })
        .await
        .expect("create second thread");
    assert!(matches!(
        reply.outcome,
        ThreadCreateOutcome::Accepted { .. }
    ));
}

async fn run_completed_turn(rig: &WorkerRig, command_id: &str, thread_id: &str, message_id: &str) {
    let run_id = turn_support::send_run_id(
        &rig.system.handle(),
        command_id,
        thread_id,
        message_id,
        "Run reopen turn",
        DeliveryChoice::Automatic,
    )
    .await;
    turn_support::wait_run_status(rig, thread_id, &run_id, THREAD_STATUS_COMPLETED).await;
}

fn has_conversation_lost_notice(
    projection: &raktar_server::thread_parts::ThreadProjection,
) -> bool {
    projection.items.iter().any(|item| {
        item.item_type == ACTIVITY_ITEM_TYPE_NOTICE
            && turn_support::body_text(item, "text") == Some(CONVERSATION_LOST_NOTICE_TEXT)
    })
}

fn assert_distinct_pids(lines: &[String]) {
    let unique: HashSet<&str> = lines.iter().map(String::as_str).collect();
    assert_eq!(
        unique.len(),
        lines.len(),
        "duplicate session/new pid: {lines:?}"
    );
}

fn reopen_agent_args(run_counter: &Path, pid_log: &Path, request_log: &Path) -> Vec<String> {
    vec![
        "--turn-script".to_string(),
        "end-turn".to_string(),
        "--load-session".to_string(),
        "--run-counter".to_string(),
        run_counter.to_string_lossy().into_owned(),
        "--fail-load-runs".to_string(),
        FAIL_LOAD_RUN_LIMIT.to_string(),
        "--new-session-pid-log".to_string(),
        pid_log.to_string_lossy().into_owned(),
        "--request-log".to_string(),
        request_log.to_string_lossy().into_owned(),
    ]
}

async fn run_reopen_round_two(rig: &WorkerRig, pid_log: &Path, request_log: &Path) {
    // Process 3 fails session/load and falls back to session/new while process 4 loads cleanly.
    run_completed_turn(rig, "cmd-send-a2", THREAD_A, "msg-a2").await;
    run_completed_turn(rig, "cmd-send-b2", THREAD_B, "msg-b2").await;
    let round_two_pids = log_lines(pid_log);
    assert_eq!(round_two_pids.len(), ROUND_TWO_PID_COUNT);
    assert_eq!(
        count_log_line(request_log, SESSION_LOAD_LINE),
        ROUND_TWO_LOAD_COUNT
    );
    assert_eq!(
        count_log_line(request_log, SESSION_NEW_LINE),
        ROUND_TWO_PID_COUNT
    );
    let proj_a = turn_support::projection_of(rig, THREAD_A)
        .await
        .expect("thread a projection");
    let proj_b = turn_support::projection_of(rig, THREAD_B)
        .await
        .expect("thread b projection");
    assert!(has_conversation_lost_notice(&proj_a));
    assert!(!has_conversation_lost_notice(&proj_b));
}

async fn run_reopen_round_one(rig: &WorkerRig, pid_log: &Path, request_log: &Path) {
    run_completed_turn(rig, "cmd-send-a1", THREAD_A, "msg-a1").await;
    run_completed_turn(rig, "cmd-send-b1", THREAD_B, "msg-b1").await;
    let round_one_pids = log_lines(pid_log);
    assert_eq!(round_one_pids.len(), ROUND_ONE_PID_COUNT);
    assert_distinct_pids(&round_one_pids);
    assert_eq!(
        count_log_line(request_log, SESSION_NEW_LINE),
        ROUND_ONE_PID_COUNT
    );
    assert_eq!(count_log_line(request_log, SESSION_LOAD_LINE), 0);
}

// Spec 05 A63, B10, and B184 (row P3-17): each agent process handles at most one session/new.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn spec05_a63_b10_b184_fallback_session_new_runs_at_most_once_per_agent_process() {
    let rig = start_rig("spec05-reopen-pid-once", fast_config()).await;
    let run_counter = rig.home.path.join(RUN_COUNTER_FILE_NAME);
    let pid_log = rig.home.path.join(PID_LOG_FILE_NAME);
    let request_log = rig.home.path.join(REQUEST_LOG_FILE_NAME);
    let agent_args = reopen_agent_args(&run_counter, &pid_log, &request_log);
    save_agent(
        &rig,
        "cmd-agent-reopen",
        agent_settings(&fake_agent_path(), &agent_args),
    )
    .await;
    turn_support::seed_ready(&rig, PROJECT_ID, THREAD_A).await;
    create_second_thread(&rig, THREAD_B).await;
    run_reopen_round_one(&rig, &pid_log, &request_log).await;
    let WorkerRig {
        home,
        mut system,
        workers,
        workspace,
    } = rig;
    system.shutdown().await;
    drop(workers);
    let rig = open_rig_in_home(home, &workspace).await;
    run_reopen_round_two(&rig, &pid_log, &request_log).await;
    run_completed_turn(&rig, "cmd-send-a3", THREAD_A, "msg-a3").await;
    run_completed_turn(&rig, "cmd-send-b3", THREAD_B, "msg-b3").await;
    assert_eq!(log_lines(&pid_log).len(), ROUND_TWO_PID_COUNT);
    assert_eq!(
        count_log_line(&request_log, SESSION_NEW_LINE),
        ROUND_TWO_PID_COUNT
    );
    stop_rig(rig).await;
}

struct SwitchModeCase {
    command_id: &'static str,
    thread_id: &'static str,
    outcome_file: &'static str,
    mode: PermissionMode,
    decision: Option<ApprovalDecision>,
    expected_outcome: &'static str,
}

async fn answer_switch_mode_approval(
    rig: &WorkerRig,
    events: &mut tokio::sync::broadcast::Receiver<ProviderEvent>,
    decision: ApprovalDecision,
) -> String {
    let event = next_event(events, |event| {
        matches!(event, ProviderEvent::ApprovalRequested(_))
    })
    .await;
    let ProviderEvent::ApprovalRequested(record) = event else {
        panic!("expected approval request event");
    };
    assert_eq!(record.tool_kind, ToolKind::SwitchMode);
    assert_eq!(record.kind, RequestKind::Command);
    let request_id = record.request_id;
    let reply = rig
        .workers
        .answer_request(RequestAnswer {
            request_id: request_id.clone(),
            decision,
        })
        .await;
    assert_eq!(reply, RequestAnswerReply::Answered);
    request_id
}

async fn run_switch_mode_case(rig: &WorkerRig, case: SwitchModeCase) {
    let outcome_path = home_file(&rig.home, case.outcome_file);
    let agent_args = args(&[
        "--turn-script",
        "full",
        "--permission-kind",
        "switch-mode",
        "--tool-call-kind",
        "switch-mode",
        "--permission-outcome-file",
        &outcome_path,
    ]);
    save_agent(
        rig,
        case.command_id,
        agent_settings(&fake_agent_path(), &agent_args),
    )
    .await;
    let mut events = rig.workers.subscribe();
    let request = turn_request(
        case.thread_id,
        &rig.workspace,
        case.mode,
        WorkStyle::PlanOnly,
    );
    let (turn_id, _) = start_accepted(rig, &mut events, request).await;
    let pending_id = match case.decision {
        Some(decision) => Some(answer_switch_mode_approval(rig, &mut events, decision).await),
        None => None,
    };
    let result = wait_turn_end_and_approval(&mut events, &turn_id, pending_id.as_deref()).await;
    assert_eq!(result.status, ProviderTurnStatus::Completed);
    assert!(result.error.is_none());
    if pending_id.is_some() {
        assert!(result.resolved);
    }
    assert_eq!(read_trimmed(&outcome_path), case.expected_outcome);
}

// Spec 05 A80 (row P3-19): switch-mode permission follows the permission mode under plan-only.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn spec05_a80_switch_mode_permission_under_plan_only() {
    let rig = start_rig("spec05-switch-mode-plan-only", fast_config()).await;
    let cases = [
        SwitchModeCase {
            command_id: "cmd-switch-unrestricted",
            thread_id: "thread-switch-unrestricted",
            outcome_file: "switch-unrestricted.txt",
            mode: PermissionMode::Unrestricted,
            decision: None,
            expected_outcome: OUTCOME_ALLOW_ONCE,
        },
        SwitchModeCase {
            command_id: "cmd-switch-accept-edits",
            thread_id: "thread-switch-accept-edits",
            outcome_file: "switch-accept-edits.txt",
            mode: PermissionMode::AcceptEdits,
            decision: Some(ApprovalDecision::Decline),
            expected_outcome: OUTCOME_REJECT_ONCE,
        },
        SwitchModeCase {
            command_id: "cmd-switch-ask-first",
            thread_id: "thread-switch-ask-first",
            outcome_file: "switch-ask-first.txt",
            mode: PermissionMode::AskFirst,
            decision: Some(ApprovalDecision::Approve),
            expected_outcome: OUTCOME_ALLOW_ONCE,
        },
    ];
    for case in cases {
        run_switch_mode_case(&rig, case).await;
    }
    stop_rig(rig).await;
}

// Spec 05 A25 and B92 (row A24L-2): version 2 initialize reply fails the turn with its tag.
#[test]
fn spec05_a25_b92_initialize_version_2_fails_turn_with_protocol_version_2_tag() {
    let home = TempHome::new("spec05-initialize-version-2");
    let workspace = workspace_folder(&home);
    let binary = server_fake_agent_path();
    let mut server = RunningServer::start(&home);
    server.configure_agent("cmd-agent-v1", &binary, &["--turn-script", "end-turn"]);
    server.create_project(&workspace);
    server.create_thread();
    server.configure_agent_expect_status(
        "cmd-agent-v2",
        &binary,
        &["--initialize-version-2", "--turn-script", "end-turn"],
        WARNING_STATUS,
    );
    let mut thread = server.open_thread();
    let (run_id, status) =
        thread.send_and_wait_run_end(&server, "cmd-send-v2", "msg-v2", "Try version 2");
    assert_eq!(status, THREAD_STATUS_FAILED);
    let projection = thread_projection(server.port, &server.session, THREAD_ID);
    assert_eq!(projection["thread"]["status"], THREAD_STATUS_FAILED);
    let run = projection["runs"]
        .as_array()
        .and_then(|runs| runs.iter().find(|row| row["run_id"] == run_id))
        .expect("failed run row");
    assert_eq!(run["status"], THREAD_STATUS_FAILED);
    let errors: Vec<&serde_json::Value> = projection["items"]
        .as_array()
        .expect("projection items")
        .iter()
        .filter(|item| {
            item["type"] == ACTIVITY_ITEM_TYPE_ERROR && item["run_id"].as_str() == Some(&run_id)
        })
        .collect();
    assert_eq!(errors.len(), SINGLE_ROW_COUNT);
    assert_eq!(errors[0]["body"]["tag"], PROTOCOL_VERSION_2_TAG);
    server.stop_in_order();
}
