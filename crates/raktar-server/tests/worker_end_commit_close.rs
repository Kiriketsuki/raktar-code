mod common;
mod provider_worker_support;
mod turn_support;
mod worker_end_retry_support;

use std::time::Duration;

use common::WAIT_TIMEOUT;
use provider_worker_support::{WorkerRig, fast_config, start_rig, stop_rig};
use raktar_core::{PERMISSION_MODE_ASK_FIRST, PERMISSION_MODE_UNRESTRICTED};
use raktar_server::store_task::StoreHandle;
use worker_end_retry_support::{
    ACTIVITY_ITEM_COMMAND_NAME, APPROVAL_ENDED_COMMAND_NAME, PROJECT_ID, SNAPSHOT_POLL_INTERVAL,
    THREAD_ID, TURN_ENDED_COMMAND_NAME, TURN_SCRIPT_END_TURN, TURN_SCRIPT_FULL, assert_pid_gone,
    save_script_agent_args, send_turn, wait_pending_request, wait_pid_from_log,
};

const CLOSE_BUDGET: Duration = Duration::from_secs(5);
const SERVER_STOP_BUDGET: Duration = Duration::from_secs(6);
const MIN_LASTING_COMMIT_FAILURES: usize = 2;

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

async fn wait_commit_failures(store: &StoreHandle, command_name: &str, expected: usize) {
    let deadline = tokio::time::Instant::now() + WAIT_TIMEOUT;
    loop {
        if store.commit_failure_count(command_name) >= expected {
            return;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for commit failures on {command_name}"
        );
        tokio::time::sleep(SNAPSHOT_POLL_INTERVAL).await;
    }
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
    wait_commit_failures(&store, TURN_ENDED_COMMAND_NAME, MIN_LASTING_COMMIT_FAILURES).await;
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
