//! Integration tests for spec 05 worker capabilities, approvals, reopen fallback, and version 2.
//! Covers rows P3-7, P3-17, P3-19, and A24L-2.

mod common;
mod conversation_support;
mod engine_support;
mod provider_worker_support;
mod turn_support;

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use common::TempHome;
use common::process::{kill_matching_process, wait_process_gone};
use conversation_support::{
    PROJECT_ID, RunningServer, THREAD_ID, count_log_line, log_lines, thread_projection,
};
use engine_support::{fake_agent_path as server_fake_agent_path, workspace_folder};
use provider_worker_support::{
    WorkerRig, agent_settings, args, fake_agent_path, fast_config, next_event, save_agent,
    start_accepted, start_rig, stop_rig, turn_request, wait_turn_end_and_approval,
};
use raktar_core::{
    ACTIVITY_ITEM_TYPE_ERROR, ACTIVITY_ITEM_TYPE_NOTICE, CONVERSATION_LOST_NOTICE_TEXT,
    DeliveryChoice, LOCAL_PROVIDER_ID, PERMISSION_MODE_UNRESTRICTED, RequestKind,
    THREAD_STATUS_COMPLETED, THREAD_STATUS_FAILED, ToolKind, WORK_STYLE_NORMAL,
};
use raktar_messages::{
    ApprovalDecision, PermissionMode, RequestAnswer, RequestAnswerReply, WorkStyle,
};
use raktar_server::command_task::{CreateThreadInput, ThreadCreateOutcome};
use raktar_server::provider_worker::{ProviderEvent, ProviderTurnStatus};

const THREAD_A: &str = "thread-reopen-a";
const THREAD_B: &str = "thread-reopen-b";
const THREAD_RESUME_EXIT: &str = "thread-resume-exit";
const MODEL_ALPHA_ARG: &str = "model-a=Alpha";
const MODEL_ALPHA_ID: &str = "model-a";
const DEFAULT_MODEL: &str = "default";
const RUN_COUNTER_FILE_NAME: &str = "run-counter.log";
const PID_LOG_FILE_NAME: &str = "new-session-pids.log";
const REQUEST_LOG_FILE_NAME: &str = "requests.log";
const FAIL_LOAD_RUN_LIMIT: &str = "3";
const SESSION_NEW_LINE: &str = "session/new";
const SESSION_LOAD_LINE: &str = "session/load";
const OUTCOME_ALLOW_ONCE: &str = "allow-once";
const OUTCOME_REJECT_ONCE: &str = "reject-once";
const WARNING_STATUS: &str = "warning";
const PROTOCOL_VERSION_2_TAG: &str = "protocol-version-2";
const CONVERSATION_RESUME_FAILED_TAG: &str = "conversation-resume-failed";
const SINGLE_ROW_COUNT: usize = 1;
const ROUND_ONE_PID_COUNT: usize = 2;
const ROUND_TWO_PID_COUNT: usize = 3;
const ROUND_TWO_LOAD_COUNT: usize = 2;
const PROCESS_EXIT_TIMEOUT: Duration = Duration::from_secs(15);
const PIPE_EOF_SETTLE_DELAY: Duration = Duration::from_millis(200);

fn home_file(home: &TempHome, name: &str) -> String {
    home.path.join(name).to_string_lossy().into_owned()
}

fn read_trimmed(path: &str) -> String {
    std::fs::read_to_string(path)
        .expect("read output file")
        .trim()
        .to_string()
}

fn assert_worker_capabilities(
    report: &raktar_provider_acp::CapabilityReport,
    expect_agent_flags: bool,
) {
    assert!(report.turns.interrupt);
    assert!(report.approvals.command);
    assert!(report.policy.permission_policy_enforced_at_client_boundary);
    assert!(!report.sessions.many_conversations_per_worker);
    assert!(report.tools.mcp_tools);
    assert_eq!(report.sessions.model_switch, expect_agent_flags);
    assert_eq!(report.conversations.snapshot_read, expect_agent_flags);
    assert_eq!(report.checkpoints.agent_reads_snapshot, expect_agent_flags);
    assert_eq!(report.conversations.fork, expect_agent_flags);
}

fn assert_projected_capabilities(
    report: &raktar_messages::CapabilityReport,
    expect_agent_flags: bool,
) {
    assert!(report.turns.interrupt);
    assert!(report.approvals.command);
    assert!(report.policy.permission_policy_enforced_at_client_boundary);
    assert!(!report.sessions.many_conversations_per_worker);
    assert!(report.tools.mcp_tools);
    assert_eq!(report.sessions.model_switch, expect_agent_flags);
    assert_eq!(report.conversations.snapshot_read, expect_agent_flags);
    assert_eq!(report.checkpoints.agent_reads_snapshot, expect_agent_flags);
    assert_eq!(report.conversations.fork, expect_agent_flags);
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
    turn_support::seed_ready_with_model(&rig, PROJECT_ID, thread_id, model).await;
    run_completed_turn(&rig, "cmd-send-cap", thread_id, "msg-cap").await;
    let snapshot = rig.workers.snapshot();
    assert_eq!(snapshot.workers.len(), SINGLE_ROW_COUNT);
    assert_worker_capabilities(&snapshot.workers[0].capability_report, expect_agent_flags);
    let projected = turn_support::projection_of(&rig, thread_id)
        .await
        .expect("projection")
        .capability_report
        .expect("projected capability report");
    assert_projected_capabilities(&projected, expect_agent_flags);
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
            "--fork-session",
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

struct AgentPidGuard {
    program_name: String,
    home_marker: String,
    pid_log: PathBuf,
}

impl AgentPidGuard {
    fn new(home: &Path, pid_log: &Path) -> Self {
        let program_name = fake_agent_path()
            .file_name()
            .and_then(|name| name.to_str())
            .expect("fake agent file name")
            .to_string();
        Self {
            program_name,
            home_marker: home.to_string_lossy().into_owned(),
            pid_log: pid_log.to_path_buf(),
        }
    }

    fn kill_and_wait(&self, pid: u32) {
        kill_matching_process(pid, &self.program_name, &self.home_marker);
        assert!(
            wait_process_gone(pid, PROCESS_EXIT_TIMEOUT),
            "agent process {pid} stayed alive"
        );
    }
}

impl Drop for AgentPidGuard {
    fn drop(&mut self) {
        if let Ok(text) = std::fs::read_to_string(&self.pid_log) {
            for line in text.lines() {
                if let Ok(pid) = line.trim().parse::<u32>() {
                    kill_matching_process(pid, &self.program_name, &self.home_marker);
                }
            }
        }
    }
}

async fn kill_logged_pids_and_wait(guard: &AgentPidGuard, pid_log: &Path, expected: usize) {
    let lines = log_lines(pid_log);
    assert_eq!(lines.len(), expected);
    assert_distinct_pids(&lines);
    for line in lines {
        let pid = line.parse::<u32>().expect("parse agent pid");
        guard.kill_and_wait(pid);
    }
    // Idle workers expose no event or status change on agent EOF; wait for the driver pipe read.
    tokio::time::sleep(PIPE_EOF_SETTLE_DELAY).await;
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
    assert_distinct_pids(&round_two_pids);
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
    let guard = AgentPidGuard::new(&rig.home.path, &pid_log);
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
    kill_logged_pids_and_wait(&guard, &pid_log, ROUND_ONE_PID_COUNT).await;
    run_reopen_round_two(&rig, &pid_log, &request_log).await;
    run_completed_turn(&rig, "cmd-send-a3", THREAD_A, "msg-a3").await;
    run_completed_turn(&rig, "cmd-send-b3", THREAD_B, "msg-b3").await;
    assert_eq!(log_lines(&pid_log).len(), ROUND_TWO_PID_COUNT);
    assert_eq!(
        count_log_line(&request_log, SESSION_NEW_LINE),
        ROUND_TWO_PID_COUNT
    );
    drop(guard);
    stop_rig(rig).await;
}

// Spec 05 A63 and B184: live worker exit during session/load reports resume failure.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn spec05_a63_b184_live_worker_load_exit_reports_resume_failed() {
    let rig = start_rig("spec05-live-load-exit", fast_config()).await;
    let pid_log = rig.home.path.join(PID_LOG_FILE_NAME);
    let pid_log_text = pid_log.to_string_lossy().into_owned();
    let guard = AgentPidGuard::new(&rig.home.path, &pid_log);
    let agent_args = args(&[
        "--turn-script",
        "end-turn",
        "--load-session",
        "--exit-on-load",
        "--new-session-pid-log",
        &pid_log_text,
    ]);
    save_agent(
        &rig,
        "cmd-agent-resume-exit",
        agent_settings(&fake_agent_path(), &agent_args),
    )
    .await;
    turn_support::seed_ready(&rig, PROJECT_ID, THREAD_RESUME_EXIT).await;
    run_completed_turn(&rig, "cmd-resume-1", THREAD_RESUME_EXIT, "msg-resume-1").await;
    kill_logged_pids_and_wait(&guard, &pid_log, SINGLE_ROW_COUNT).await;
    let run_id = turn_support::send_run_id(
        &rig.system.handle(),
        "cmd-resume-2",
        THREAD_RESUME_EXIT,
        "msg-resume-2",
        "Resume after agent exit",
        DeliveryChoice::Automatic,
    )
    .await;
    let projection =
        turn_support::wait_run_status(&rig, THREAD_RESUME_EXIT, &run_id, THREAD_STATUS_FAILED)
            .await;
    let tags: Vec<Option<&str>> = projection
        .items
        .iter()
        .filter(|item| {
            item.item_type == ACTIVITY_ITEM_TYPE_ERROR
                && item.run_id.as_deref() == Some(run_id.as_str())
        })
        .map(|item| turn_support::body_text(item, "tag"))
        .collect();
    assert_eq!(tags, vec![Some(CONVERSATION_RESUME_FAILED_TAG)]);
    drop(guard);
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
