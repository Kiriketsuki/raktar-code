use std::path::PathBuf;
use std::time::Duration;

use raktar_core::{
    ATTEMPT_REASON_INITIAL, ATTEMPT_REASON_STEER_RESTART, ATTEMPT_STATUS_COMPLETED,
    ATTEMPT_STATUS_SUPERSEDED, DeliveryChoice, FIRST_ATTEMPT_ORDINAL, PERMISSION_MODE_ASK_FIRST,
    PERMISSION_MODE_UNRESTRICTED, THREAD_STATUS_CANCELLED, THREAD_STATUS_COMPLETED,
    THREAD_STATUS_QUEUED, THREAD_STATUS_RUNNING,
};
use raktar_messages::AttemptRecord;
use raktar_server::thread_parts::ThreadProjection;

use super::provider_worker_support::{WorkerRig, fast_config, start_rig, stop_rig, wait_log_line};
use super::support::{
    MESSAGE_1_ID, MESSAGE_STEER_ID, PROJECT_ID, SECOND_ATTEMPT_ORDINAL, THREAD_ID, find_item,
    save_fake_agent, set_permission_mode_accepted,
};
use super::turn_support;

const MESSAGE_STEER_EARLY_ID: &str = "message-steer-early";
const EARLY_STARTUP_TIMEOUT: Duration = Duration::from_secs(5);
const INITIALIZE_LOG_LINE: &str = "initialize";
const SESSION_PROMPT_LOG_LINE: &str = "session/prompt";
const HANDSHAKE_GATE_FILE: &str = "handshake.go";
const PROMPT_GATE_FILE: &str = "prompt.go";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b21_b119_steer_before_turn_starts_joins_when_turn_starts_and_cancels_queued_run() {
    let mut config = fast_config();
    config.startup_timeout = EARLY_STARTUP_TIMEOUT;
    let rig = start_rig("steer-before-start", config).await;
    let request_log = turn_support::request_log(&rig, "requests-steer-early.txt");
    let gate_file = rig.home.path.join(HANDSHAKE_GATE_FILE);
    let gate_path = gate_file.to_string_lossy().into_owned();
    save_gated_end_turn_agent(&rig, &request_log, &gate_path).await;
    turn_support::seed_ready(&rig, PROJECT_ID, THREAD_ID).await;
    let handle = rig.system.handle();
    let run_1 = turn_support::send_run_id(
        &handle,
        "cmd-send-1",
        THREAD_ID,
        MESSAGE_1_ID,
        "First message",
        DeliveryChoice::Automatic,
    )
    .await;
    wait_log_line(&PathBuf::from(&request_log), INITIALIZE_LOG_LINE).await;
    let queued_run_id = turn_support::send_run_id(
        &handle,
        "cmd-steer-early",
        THREAD_ID,
        MESSAGE_STEER_EARLY_ID,
        "Early steer",
        DeliveryChoice::Steer,
    )
    .await;
    assert_ne!(queued_run_id, run_1);
    let queued = turn_support::projection_of(&rig, THREAD_ID)
        .await
        .expect("projection while starting");
    assert_early_steer_queued(&queued, &queued_run_id);
    std::fs::write(&gate_file, b"go").expect("release handshake");
    let completed =
        turn_support::wait_run_status(&rig, THREAD_ID, &run_1, THREAD_STATUS_COMPLETED).await;
    assert_early_steer_completed(&completed, &run_1, &queued_run_id);
    drop(handle);
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b125_running_turn_keeps_start_permission_mode_before_steer_uses_new_mode() {
    let rig = start_rig("steer-permission-mode", fast_config()).await;
    let request_log = turn_support::request_log(&rig, "requests-steer-mode.txt");
    let gate_file = rig.home.path.join(PROMPT_GATE_FILE);
    let gate_path = gate_file.to_string_lossy().into_owned();
    save_gated_full_agent(&rig, &request_log, &gate_path).await;
    turn_support::seed_ready_with_mode(&rig, PROJECT_ID, THREAD_ID, PERMISSION_MODE_ASK_FIRST)
        .await;
    let handle = rig.system.handle();
    let run_1 = turn_support::send_run_id(
        &handle,
        "cmd-send-1",
        THREAD_ID,
        MESSAGE_1_ID,
        "Start work",
        DeliveryChoice::Automatic,
    )
    .await;
    wait_log_line(&PathBuf::from(&request_log), SESSION_PROMPT_LOG_LINE).await;
    turn_support::wait_run_status(&rig, THREAD_ID, &run_1, THREAD_STATUS_RUNNING).await;
    set_permission_mode_accepted(&handle, "cmd-mode-1", PERMISSION_MODE_UNRESTRICTED).await;
    std::fs::write(&gate_file, b"go").expect("release prompt gate");
    let pending = turn_support::wait_projection(&rig, THREAD_ID, |projection| {
        !projection.pending_requests.is_empty()
    })
    .await;
    assert_eq!(pending.thread.permission_mode, PERMISSION_MODE_UNRESTRICTED);
    assert_eq!(pending.pending_requests.len(), 1);
    let steer_run = turn_support::send_run_id(
        &handle,
        "cmd-steer-1",
        THREAD_ID,
        MESSAGE_STEER_ID,
        "Change direction",
        DeliveryChoice::Steer,
    )
    .await;
    assert_eq!(steer_run, run_1);
    let completed =
        turn_support::wait_run_status(&rig, THREAD_ID, &run_1, THREAD_STATUS_COMPLETED).await;
    assert_steer_completed_with_new_mode(&completed, &run_1);
    drop(handle);
    stop_rig(rig).await;
}

async fn save_gated_end_turn_agent(rig: &WorkerRig, log: &str, gate: &str) {
    save_fake_agent(
        rig,
        &[
            "--turn-script",
            "end-turn",
            "--handshake-wait-for",
            gate,
            "--request-log",
            log,
        ],
    )
    .await;
}

async fn save_gated_full_agent(rig: &WorkerRig, log: &str, gate: &str) {
    save_fake_agent(
        rig,
        &[
            "--turn-script",
            "full",
            "--prompt-wait-for",
            gate,
            "--request-log",
            log,
        ],
    )
    .await;
}

fn assert_steer_completed_with_new_mode(projection: &ThreadProjection, run_1: &str) {
    assert!(projection.pending_requests.is_empty());
    let mut attempts: Vec<&AttemptRecord> = projection
        .attempts
        .iter()
        .filter(|attempt| attempt.run_id == run_1)
        .collect();
    attempts.sort_by_key(|attempt| attempt.ordinal);
    assert_eq!(attempts.len(), 2);
    assert_eq!(attempts[1].ordinal, SECOND_ATTEMPT_ORDINAL);
    assert_eq!(attempts[1].status, ATTEMPT_STATUS_COMPLETED);
    assert_eq!(attempts[1].reason, ATTEMPT_REASON_STEER_RESTART);
}

fn assert_early_steer_queued(projection: &ThreadProjection, queued_run_id: &str) {
    let queued = projection
        .runs
        .iter()
        .find(|run| run.run_id == queued_run_id)
        .expect("queued steer run");
    assert_eq!(queued.status, THREAD_STATUS_QUEUED);
    assert!(queued.steer_when_running);
    assert!(
        projection
            .items
            .iter()
            .all(|item| item.item_id != MESSAGE_STEER_EARLY_ID)
    );
}

fn assert_early_steer_completed(projection: &ThreadProjection, run_1: &str, queued_run_id: &str) {
    let queued = projection
        .runs
        .iter()
        .find(|run| run.run_id == queued_run_id)
        .expect("queued steer run row");
    assert_eq!(queued.status, THREAD_STATUS_CANCELLED);
    assert!(queued.started_at.is_none());
    let run = projection
        .runs
        .iter()
        .find(|row| row.run_id == run_1)
        .expect("run 1 row");
    assert_eq!(run.status, THREAD_STATUS_COMPLETED);
    let mut attempts: Vec<&AttemptRecord> = projection
        .attempts
        .iter()
        .filter(|attempt| attempt.run_id == run_1)
        .collect();
    attempts.sort_by_key(|attempt| attempt.ordinal);
    assert_eq!(attempts.len(), 2);
    assert_eq!(attempts[0].ordinal, FIRST_ATTEMPT_ORDINAL);
    assert_eq!(attempts[0].status, ATTEMPT_STATUS_SUPERSEDED);
    assert_eq!(attempts[0].reason, ATTEMPT_REASON_INITIAL);
    assert_eq!(attempts[1].ordinal, SECOND_ATTEMPT_ORDINAL);
    assert_eq!(attempts[1].status, ATTEMPT_STATUS_COMPLETED);
    assert_eq!(attempts[1].reason, ATTEMPT_REASON_STEER_RESTART);
    let attempt_2_id = attempts[1].attempt_id.as_str();
    let steer_item = find_item(projection, MESSAGE_STEER_EARLY_ID);
    assert_eq!(steer_item.run_id.as_deref(), Some(run_1));
    assert_eq!(steer_item.attempt_id, None);
    let has_attempt_2_item = projection.items.iter().any(|item| {
        item.attempt_id.as_deref() == Some(attempt_2_id) && item.ordinal > steer_item.ordinal
    });
    assert!(has_attempt_2_item, "missing attempt 2 agent item");
}
