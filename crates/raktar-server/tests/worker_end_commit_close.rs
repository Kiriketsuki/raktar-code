mod common;
mod provider_worker_support;
mod turn_support;
mod worker_end_retry_support;

use std::fs;
use std::time::Duration;

use common::WAIT_TIMEOUT;
use provider_worker_support::{
    WorkerRig, agent_settings, args, fake_agent_path, fast_config, save_agent, start_rig, stop_rig,
};
use raktar_core::{
    ACTIVITY_ITEM_TYPE_NOTICE, PERMISSION_MODE_ASK_FIRST, PERMISSION_MODE_UNRESTRICTED,
    THREAD_CONVERSATION_EVENT, THREAD_CONVERSATION_RECORD_KIND, THREAD_STATUS_COMPLETED,
    THREAD_STATUS_FAILED, THREAD_STATUS_INTERRUPTED,
};
use raktar_server::store_task::StoreHandle;
use worker_end_retry_support::{
    ACTIVITY_ITEM_COMMAND_NAME, APPROVAL_ENDED_COMMAND_NAME, PROJECT_ID, SNAPSHOT_POLL_INTERVAL,
    THREAD_ID, TURN_ENDED_COMMAND_NAME, TURN_SCRIPT_END_TURN, TURN_SCRIPT_FULL, assert_pid_gone,
    save_script_agent_args, send_turn, wait_pending_request, wait_pid_from_log,
};

const CLOSE_BUDGET: Duration = Duration::from_secs(5);
const SERVER_STOP_BUDGET: Duration = Duration::from_secs(6);
const COMMIT_POLL_INTERVAL: Duration = Duration::from_millis(2);
const MIN_LASTING_COMMIT_FAILURES: usize = 2;
const FIRST_COMMIT_FAILURE: usize = 1;
const CLEAR_FAULTS: usize = 0;
const MODELS_TWO: &str = "a=Alpha,b=Beta";
const MODEL_B: &str = "b";
const OLD_SESSION_ID: &str = "old-session";
const DEAD_SESSION_ID: &str = "dead-session";
const RUN_COUNTER_FILE: &str = "b208-runs.txt";
const FALLBACK_FAIL_RUNS: usize = 5;
const FALLBACK_FAIL_RUNS_ARG: &str = "5";
const EXPECTED_TOTAL_RUNS: usize = FALLBACK_FAIL_RUNS + 1;
const LOAD_OLD_SESSION_LINE: &str = "session/load id=old-session";
const SESSION_NEW_LINE: &str = "session/new";
const PROMPT_LINE: &str = "session/prompt";

async fn start_pid_logged_rig(
    name: &str,
    script: &str,
    pid_file: &str,
    permission_mode: &str,
) -> (WorkerRig, std::path::PathBuf) {
    let rig = start_rig(name, fast_config()).await;
    let pid_log = rig.home.path.join(pid_file);
    let pid_text = pid_log.to_string_lossy().into_owned();
    save_script_agent_args(
        &rig.system,
        &["--turn-script", script, "--prompt-pid-log", &pid_text],
    )
    .await;
    turn_support::seed_ready_with_mode(&rig, PROJECT_ID, THREAD_ID, permission_mode).await;
    (rig, pid_log)
}

async fn save_logged_agent(rig: &WorkerRig, command_id: &str, flags: &[&str]) {
    save_agent(
        rig,
        command_id,
        agent_settings(&fake_agent_path(), &args(flags)),
    )
    .await;
}

async fn wait_commit_failures(
    store: &StoreHandle,
    command_name: &str,
    expected: usize,
    poll: Duration,
) {
    let deadline = tokio::time::Instant::now() + WAIT_TIMEOUT;
    loop {
        if store.commit_failure_count(command_name) >= expected {
            return;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for commit failures on {command_name}"
        );
        tokio::time::sleep(poll).await;
    }
}

async fn stored_conversation_record(rig: &WorkerRig) -> Option<String> {
    tokio::time::timeout(
        WAIT_TIMEOUT,
        rig.system
            .store_handle()
            .read_model_row(THREAD_CONVERSATION_RECORD_KIND, THREAD_ID),
    )
    .await
    .expect("read conversation timeout")
    .expect("read conversation result")
}

fn count_log_line(path: &str, line: &str) -> usize {
    fs::read_to_string(path)
        .map(|text| text.lines().filter(|entry| *entry == line).count())
        .unwrap_or(0)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 B206 and B214. Orderly close stops a lasting turn end retry loop and the agent process.
async fn spec05_b206_b214_lasting_commit_fault_worker_close_ends_in_time_and_stops_agent() {
    let (rig, pid_log) = start_pid_logged_rig(
        "worker-end-close-fault",
        TURN_SCRIPT_END_TURN,
        "agent-close.pid",
        PERMISSION_MODE_UNRESTRICTED,
    )
    .await;
    let store = rig.system.store_handle();
    store.fail_next_commits_for_command(TURN_ENDED_COMMAND_NAME, usize::MAX);
    let _run_id = send_turn(&rig, 1).await;
    wait_commit_failures(
        &store,
        TURN_ENDED_COMMAND_NAME,
        MIN_LASTING_COMMIT_FAILURES,
        SNAPSHOT_POLL_INTERVAL,
    )
    .await;
    let pid = wait_pid_from_log(&pid_log).await;
    let closed = tokio::time::timeout(CLOSE_BUDGET, rig.workers.release_worker_orderly(THREAD_ID))
        .await
        .expect("worker close exceeded budget");
    assert!(closed, "worker close must complete cleanly");
    assert_pid_gone(pid);
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 B214 and 13 B24. Server stop ends in time and stops the agent during lasting commit faults.
async fn spec05_b214_lasting_commit_fault_server_stop_ends_in_time_and_stops_agent() {
    let (rig, pid_log) = start_pid_logged_rig(
        "worker-end-stop-fault",
        TURN_SCRIPT_FULL,
        "agent-stop.pid",
        PERMISSION_MODE_ASK_FIRST,
    )
    .await;
    let _run_id = send_turn(&rig, 1).await;
    let _request_id = wait_pending_request(&rig).await;
    let pid = wait_pid_from_log(&pid_log).await;
    let store = rig.system.store_handle();
    store.fail_next_commits_for_command(APPROVAL_ENDED_COMMAND_NAME, usize::MAX);
    store.fail_next_commits_for_command(TURN_ENDED_COMMAND_NAME, usize::MAX);
    store.fail_next_commits_for_command(ACTIVITY_ITEM_COMMAND_NAME, usize::MAX);
    tokio::time::timeout(SERVER_STOP_BUDGET, stop_rig(rig))
        .await
        .expect("server stop exceeded budget");
    assert_pid_gone(pid);
}

async fn save_load_session_agent(
    rig: &WorkerRig,
    command_id: &str,
    session_id: &str,
    log: &str,
    extra: &[&str],
) {
    let mut flags = vec![
        "--turn-script",
        TURN_SCRIPT_END_TURN,
        "--load-session",
        "--session-id",
        session_id,
        "--models",
        MODELS_TWO,
        "--request-log",
        log,
    ];
    flags.extend_from_slice(extra);
    save_logged_agent(rig, command_id, &flags).await;
}

fn thread_worker_id(rig: &WorkerRig) -> String {
    rig.workers
        .snapshot()
        .conversations
        .iter()
        .find(|conversation| conversation.thread_id == THREAD_ID)
        .and_then(|conversation| conversation.worker_id.clone())
        .expect("thread worker id")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 B208 and B210. Fallback then transport close clears pending open on the same worker.
async fn spec05_b208_b210_fallback_then_transport_close_reactivates_old_conversation_cleanly() {
    let rig = start_rig("worker-end-b208-stale-pending", fast_config()).await;
    let log1 = turn_support::request_log(&rig, "req-1.txt");
    let log2 = turn_support::request_log(&rig, "req-2.txt");
    let runs = turn_support::log_path(&rig.home, RUN_COUNTER_FILE);
    save_load_session_agent(&rig, "cmd-agent-1", OLD_SESSION_ID, &log1, &[]).await;
    turn_support::seed_ready_with_model(&rig, PROJECT_ID, THREAD_ID, MODEL_B).await;
    let run1 = send_turn(&rig, 1).await;
    turn_support::wait_run_status(&rig, THREAD_ID, &run1, THREAD_STATUS_COMPLETED).await;
    assert!(rig.workers.release_worker_orderly(THREAD_ID).await);
    save_load_session_agent(
        &rig,
        "cmd-agent-2",
        DEAD_SESSION_ID,
        &log2,
        &[
            "--run-counter",
            &runs,
            "--fail-load-runs",
            FALLBACK_FAIL_RUNS_ARG,
            "--exit-on-set-config-runs",
            FALLBACK_FAIL_RUNS_ARG,
        ],
    )
    .await;
    let run2 = send_turn(&rig, 2).await;
    turn_support::wait_run_status(&rig, THREAD_ID, &run2, THREAD_STATUS_FAILED).await;
    let worker_id_after_run2 = thread_worker_id(&rig);
    assert_eq!(turn_support::counter_lines(&runs), FALLBACK_FAIL_RUNS);
    assert_old_session_kept(&rig).await;
    let run3 = send_turn(&rig, 3).await;
    let projection =
        turn_support::wait_run_status(&rig, THREAD_ID, &run3, THREAD_STATUS_COMPLETED).await;
    assert_eq!(thread_worker_id(&rig), worker_id_after_run2);
    assert_eq!(turn_support::counter_lines(&runs), EXPECTED_TOTAL_RUNS);
    assert_eq!(
        count_log_line(&log2, LOAD_OLD_SESSION_LINE),
        EXPECTED_TOTAL_RUNS
    );
    assert_eq!(count_log_line(&log2, SESSION_NEW_LINE), FALLBACK_FAIL_RUNS);
    assert_old_session_kept(&rig).await;
    assert!(
        projection
            .items
            .iter()
            .all(|item| item.item_type != ACTIVITY_ITEM_TYPE_NOTICE)
    );
    stop_rig(rig).await;
}

async fn assert_old_session_kept(rig: &WorkerRig) {
    let record = stored_conversation_record(rig)
        .await
        .expect("stored conversation");
    assert!(record.contains(OLD_SESSION_ID), "missing old id: {record}");
    assert!(
        !record.contains(DEAD_SESSION_ID),
        "stored dead id: {record}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 B207. A settings save during conversation commit restarts the turn on the new settings.
async fn spec05_b207_settings_save_during_conversation_commit_restarts_turn_on_new_settings() {
    let rig = start_rig("worker-end-b207-commit-save", fast_config()).await;
    let log1 = turn_support::request_log(&rig, "save-1.txt");
    let log2 = turn_support::request_log(&rig, "save-2.txt");
    save_logged_agent(
        &rig,
        "cmd-agent-1",
        &[
            "--turn-script",
            TURN_SCRIPT_END_TURN,
            "--request-log",
            &log1,
        ],
    )
    .await;
    turn_support::seed_ready(&rig, PROJECT_ID, THREAD_ID).await;
    let store = rig.system.store_handle();
    store.fail_next_commits_for_command(THREAD_CONVERSATION_EVENT, usize::MAX);
    let run_id = send_turn(&rig, 1).await;
    wait_commit_failures(
        &store,
        THREAD_CONVERSATION_EVENT,
        FIRST_COMMIT_FAILURE,
        COMMIT_POLL_INTERVAL,
    )
    .await;
    save_logged_agent(
        &rig,
        "cmd-agent-2",
        &[
            "--turn-script",
            TURN_SCRIPT_END_TURN,
            "--request-log",
            &log2,
        ],
    )
    .await;
    store.fail_next_commits_for_command(THREAD_CONVERSATION_EVENT, CLEAR_FAULTS);
    turn_support::wait_run_status(&rig, THREAD_ID, &run_id, THREAD_STATUS_COMPLETED).await;
    assert_eq!(count_log_line(&log1, SESSION_NEW_LINE), 1);
    assert_eq!(count_log_line(&log1, PROMPT_LINE), 0);
    assert_eq!(count_log_line(&log2, PROMPT_LINE), 1);
    assert!(stored_conversation_record(&rig).await.is_some());
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 B127. A stop during conversation commit ends interrupted and sends no prompt.
async fn spec05_b127_stop_during_conversation_commit_ends_interrupted_with_no_prompt() {
    let rig = start_rig("worker-end-b127-commit-stop", fast_config()).await;
    let log = turn_support::request_log(&rig, "stop.txt");
    save_logged_agent(
        &rig,
        "cmd-agent-1",
        &["--turn-script", TURN_SCRIPT_END_TURN, "--request-log", &log],
    )
    .await;
    turn_support::seed_ready(&rig, PROJECT_ID, THREAD_ID).await;
    let store = rig.system.store_handle();
    store.fail_next_commits_for_command(THREAD_CONVERSATION_EVENT, usize::MAX);
    let first_run = send_turn(&rig, 1).await;
    wait_commit_failures(
        &store,
        THREAD_CONVERSATION_EVENT,
        FIRST_COMMIT_FAILURE,
        COMMIT_POLL_INTERVAL,
    )
    .await;
    turn_support::stop_thread(&rig.system.handle(), "cmd-stop", THREAD_ID).await;
    turn_support::wait_run_status(&rig, THREAD_ID, &first_run, THREAD_STATUS_INTERRUPTED).await;
    assert_eq!(count_log_line(&log, SESSION_NEW_LINE), 1);
    assert_eq!(count_log_line(&log, PROMPT_LINE), 0);
    store.fail_next_commits_for_command(THREAD_CONVERSATION_EVENT, CLEAR_FAULTS);
    let second_run = send_turn(&rig, 2).await;
    turn_support::wait_run_status(&rig, THREAD_ID, &second_run, THREAD_STATUS_COMPLETED).await;
    assert_eq!(count_log_line(&log, PROMPT_LINE), 1);
    assert!(stored_conversation_record(&rig).await.is_some());
    stop_rig(rig).await;
}
