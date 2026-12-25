mod common;
mod provider_worker_support;
mod turn_support;
mod worker_end_setup_support;

use std::fs;
use std::path::Path;
use std::time::Duration;

use provider_worker_support::{fast_config, start_rig, stop_rig, wait_log_line};
use raktar_core::{
    ATTEMPT_STATUS_INTERRUPTED, ATTEMPT_STATUS_PENDING, THREAD_STATUS_COMPLETED,
    THREAD_STATUS_FAILED, THREAD_STATUS_INTERRUPTED, THREAD_STATUS_STARTING,
};
use raktar_messages::AttemptRecord;
use raktar_server::thread_parts::ThreadProjection;
use worker_end_setup_support::{
    GATE_CONTENT, GATE_FILE_NAME, MODEL_ALPHA, MODEL_B, MODELS_TWO, PROJECT_ID, PROMPT_LINE,
    REQUEST_LOG_NAME, SET_CONFIG_LINE, TAG_FIELD, TAG_MODEL_NOT_ADVERTISED, THREAD_ID,
    assert_model_error_message, assert_started_thread_model_error_message, count_log_line,
    find_error_item, path_string, save_setup_agent, send_turn,
};

const HELD_SETUP_WAIT: Duration = Duration::from_millis(150);
const ZERO_PROMPTS: usize = 0;
const ONE_PROMPT: usize = 1;
const TWO_SETUP_CALLS: usize = 2;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 A38 and B126. A held setup call starts no turn and sends no prompt.
async fn spec05_a38_b126_held_setup_call_starts_no_turn_and_sends_no_prompt() {
    let rig = start_rig("worker-end-setup-held", fast_config()).await;
    let log_path = turn_support::request_log(&rig, REQUEST_LOG_NAME);
    let gate_path = rig.home.path.join(GATE_FILE_NAME);
    let gate_text = path_string(&gate_path);
    save_setup_agent(
        &rig,
        &[
            "--turn-script",
            "end-turn",
            "--models",
            MODELS_TWO,
            "--set-config-wait-for",
            &gate_text,
            "--request-log",
            &log_path,
        ],
    )
    .await;
    turn_support::seed_ready_with_model(&rig, PROJECT_ID, THREAD_ID, MODEL_B).await;
    let handle = rig.system.handle();
    let run_id = send_turn(&handle, "1", "First turn").await;
    wait_log_line(Path::new(&log_path), SET_CONFIG_LINE).await;
    tokio::time::sleep(HELD_SETUP_WAIT).await;
    assert_eq!(count_log_line(&log_path, PROMPT_LINE), ZERO_PROMPTS);
    let projection = turn_support::projection_of(&rig, THREAD_ID)
        .await
        .expect("thread projection");
    assert_run_and_attempt_status(
        &projection,
        &run_id,
        THREAD_STATUS_STARTING,
        ATTEMPT_STATUS_PENDING,
    );
    fs::write(&gate_path, GATE_CONTENT).expect("write setup gate");
    turn_support::wait_run_status(&rig, THREAD_ID, &run_id, THREAD_STATUS_COMPLETED).await;
    assert_eq!(count_log_line(&log_path, PROMPT_LINE), ONE_PROMPT);
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 A38 and B127. Stop during setup ends at once and the next turn repeats setup.
async fn spec05_a38_b127_stop_during_setup_call_ends_at_once_and_next_turn_repeats_setup() {
    let rig = start_rig("worker-end-setup-stop", fast_config()).await;
    let log_path = turn_support::request_log(&rig, REQUEST_LOG_NAME);
    let gate_path = rig.home.path.join(GATE_FILE_NAME);
    let gate_text = path_string(&gate_path);
    save_setup_agent(
        &rig,
        &[
            "--turn-script",
            "end-turn",
            "--models",
            MODELS_TWO,
            "--set-config-wait-for",
            &gate_text,
            "--request-log",
            &log_path,
        ],
    )
    .await;
    turn_support::seed_ready_with_model(&rig, PROJECT_ID, THREAD_ID, MODEL_B).await;
    let handle = rig.system.handle();
    let first_run = send_turn(&handle, "1", "First turn").await;
    wait_log_line(Path::new(&log_path), SET_CONFIG_LINE).await;
    turn_support::stop_thread(&handle, "cmd-stop", THREAD_ID).await;
    let stopped =
        turn_support::wait_run_status(&rig, THREAD_ID, &first_run, THREAD_STATUS_INTERRUPTED).await;
    let attempt = current_attempt(&stopped, &first_run);
    assert_eq!(attempt.status, ATTEMPT_STATUS_INTERRUPTED);
    assert!(attempt.started_at.is_none());
    assert_eq!(count_log_line(&log_path, PROMPT_LINE), ZERO_PROMPTS);
    let second_run = send_turn(&handle, "2", "Second turn").await;
    turn_support::wait_run_status(&rig, THREAD_ID, &second_run, THREAD_STATUS_COMPLETED).await;
    assert_eq!(count_log_line(&log_path, SET_CONFIG_LINE), TWO_SETUP_CALLS);
    assert_eq!(count_log_line(&log_path, PROMPT_LINE), ONE_PROMPT);
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 A38 and E20. Refused and removed models fail with a named error and no prompt.
async fn spec05_a38_e20_refused_and_removed_model_fail_with_named_error_and_no_prompt() {
    run_refused_model_case().await;
    run_removed_model_case().await;
}

async fn run_refused_model_case() {
    let rig = start_rig("worker-end-refused-model", fast_config()).await;
    let log_path = turn_support::request_log(&rig, REQUEST_LOG_NAME);
    save_setup_agent(
        &rig,
        &[
            "--turn-script",
            "end-turn",
            "--models",
            MODELS_TWO,
            "--fail-set-config",
            "--request-log",
            &log_path,
        ],
    )
    .await;
    turn_support::seed_ready_with_model(&rig, PROJECT_ID, THREAD_ID, MODEL_B).await;
    let handle = rig.system.handle();
    let run_id = send_turn(&handle, "1", "Refused model").await;
    let projection =
        turn_support::wait_run_status(&rig, THREAD_ID, &run_id, THREAD_STATUS_FAILED).await;
    let error = find_error_item(&projection, &run_id);
    assert_eq!(
        turn_support::body_text(error, TAG_FIELD),
        Some(TAG_MODEL_NOT_ADVERTISED)
    );
    assert_model_error_message(error, MODEL_B);
    assert_eq!(count_log_line(&log_path, PROMPT_LINE), ZERO_PROMPTS);
    stop_rig(rig).await;
}

async fn run_removed_model_case() {
    let rig = start_rig("worker-end-removed-model", fast_config()).await;
    let log_path = turn_support::request_log(&rig, REQUEST_LOG_NAME);
    save_setup_agent(
        &rig,
        &[
            "--turn-script",
            "end-turn",
            "--models",
            MODELS_TWO,
            "--remove-model-on-prompt",
            MODEL_ALPHA,
            "--request-log",
            &log_path,
        ],
    )
    .await;
    turn_support::seed_ready_with_model(&rig, PROJECT_ID, THREAD_ID, MODEL_B).await;
    let handle = rig.system.handle();
    let first_run = send_turn(&handle, "1", "First turn").await;
    turn_support::wait_run_status(&rig, THREAD_ID, &first_run, THREAD_STATUS_COMPLETED).await;
    assert_eq!(count_log_line(&log_path, PROMPT_LINE), ONE_PROMPT);
    let second_run = send_turn(&handle, "2", "Second turn").await;
    let projection =
        turn_support::wait_run_status(&rig, THREAD_ID, &second_run, THREAD_STATUS_FAILED).await;
    let error = find_error_item(&projection, &second_run);
    assert_eq!(
        turn_support::body_text(error, TAG_FIELD),
        Some(TAG_MODEL_NOT_ADVERTISED)
    );
    assert_started_thread_model_error_message(error, MODEL_B);
    assert_eq!(count_log_line(&log_path, PROMPT_LINE), ONE_PROMPT);
    stop_rig(rig).await;
}

fn assert_run_and_attempt_status(
    projection: &ThreadProjection,
    run_id: &str,
    run_status: &str,
    attempt_status: &str,
) {
    let run = projection
        .runs
        .iter()
        .find(|row| row.run_id == run_id)
        .expect("run row");
    assert_eq!(run.status, run_status);
    let attempt = current_attempt(projection, run_id);
    assert_eq!(attempt.status, attempt_status);
}

fn current_attempt<'a>(projection: &'a ThreadProjection, run_id: &str) -> &'a AttemptRecord {
    let run = projection
        .runs
        .iter()
        .find(|row| row.run_id == run_id)
        .expect("run row");
    let attempt_id = run.current_attempt.as_deref().expect("attempt id");
    projection
        .attempts
        .iter()
        .find(|row| row.attempt_id == attempt_id)
        .expect("attempt row")
}
