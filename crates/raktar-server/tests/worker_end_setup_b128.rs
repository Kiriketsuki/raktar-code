mod common;
mod provider_worker_support;
mod turn_support;
mod worker_end_setup_support;

use std::fs;
use std::path::Path;

use provider_worker_support::{fast_config, start_rig, stop_rig, wait_log_line};
use raktar_core::{
    ACTIVITY_ITEM_TYPE_NOTICE, PERMISSION_MODE_ASK_FIRST, PERMISSION_MODE_UNRESTRICTED,
    THREAD_STATUS_COMPLETED, THREAD_STATUS_FAILED, THREAD_STATUS_INTERRUPTED, WORK_STYLE_NORMAL,
    WORK_STYLE_PLAN_ONLY,
};
use raktar_server::thread_parts::ThreadProjection;
use worker_end_setup_support::{
    GATE_CONTENT, GATE_FILE_NAME, MODEL_B, MODELS_TWO, PROJECT_ID, PROMPT_LINE, REQUEST_LOG_NAME,
    RUN_COUNTER_NAME, SET_CONFIG_LINE, TAG_FIELD, TAG_MODEL_NOT_ADVERTISED, THREAD_ID,
    assert_model_error_message, assert_started_thread_model_error_message, count_log_line,
    find_error_item, path_string, save_setup_agent, seed_ready_with_options, send_turn,
    set_permission_mode,
};

const MODES_CODE_PLAN: &str = "code:code=Code,plan=Plan";
const INITIALIZE_LINE: &str = "initialize";
const SET_MODE_LINE: &str = "session/set_mode";
const TAG_TRANSPORT_CLOSED: &str = "transport-closed";
const TAG_INVALID_FOLDER: &str = "invalid-folder";
const SECOND_CALL_ARG: &str = "2";
const ZERO_RUNS: usize = 0;
const SINGLE_RUN_COUNT: usize = 1;
const ZERO_PROMPTS: usize = 0;
const ONE_PROMPT: usize = 1;
const TWO_SETUP_CALLS: usize = 2;
const MAX_NEW_WORKER_TRIES: usize = 5;
const FAILED_START_PLUS_LIVE_TRY: usize = MAX_NEW_WORKER_TRIES + 1;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 A38 and B128. Live worker setup error and exit fail the turn at once.
async fn spec05_a38_b128_live_worker_setup_exit_and_error_fail_at_once() {
    run_live_worker_setup_case(
        "worker-end-live-error",
        "--fail-set-config-on",
        TAG_MODEL_NOT_ADVERTISED,
        true,
    )
    .await;
    run_live_worker_setup_case(
        "worker-end-live-exit",
        "--exit-on-set-config",
        TAG_TRANSPORT_CLOSED,
        false,
    )
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 A38 and B128. New worker setup exit and error try five times and can recover.
async fn spec05_a38_b128_new_worker_setup_exit_and_error_try_five_times() {
    run_new_worker_exit_case().await;
    run_new_worker_mode_error_case().await;
    run_new_worker_recovery_case().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 A38 and B128. A missing workspace folder fails at once with zero retries.
async fn spec05_a38_b128_missing_folder_fails_at_once_with_no_retry() {
    let rig = start_rig("worker-end-missing-folder", fast_config()).await;
    let runs_path = turn_support::log_path(&rig.home, RUN_COUNTER_NAME);
    save_setup_agent(
        &rig,
        &["--turn-script", "end-turn", "--run-counter", &runs_path],
    )
    .await;
    turn_support::seed_ready(&rig, PROJECT_ID, THREAD_ID).await;
    fs::remove_dir_all(&rig.workspace).expect("remove workspace");
    let handle = rig.system.handle();
    let run_id = send_turn(&handle, "1", "Missing folder turn").await;
    let projection =
        turn_support::wait_run_status(&rig, THREAD_ID, &run_id, THREAD_STATUS_FAILED).await;
    let error = find_error_item(&projection, &run_id);
    assert_eq!(
        turn_support::body_text(error, TAG_FIELD),
        Some(TAG_INVALID_FOLDER)
    );
    assert_eq!(turn_support::counter_lines(&runs_path), ZERO_RUNS);
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 A38 and B128. After a stopped or failed first start, turn two fails at once.
async fn spec05_a38_b128_failed_or_stopped_first_start_then_turn_two_fails_at_once() {
    run_failed_after_stopped_first_start().await;
    run_failed_after_failed_first_start().await;
}

async fn run_live_worker_setup_case(
    name: &str,
    failure_flag: &str,
    expected_tag: &str,
    check_model_message: bool,
) {
    let rig = start_rig(name, fast_config()).await;
    let log_path = turn_support::request_log(&rig, REQUEST_LOG_NAME);
    let runs_path = turn_support::log_path(&rig.home, RUN_COUNTER_NAME);
    save_setup_agent(&rig, &live_setup_flags(failure_flag, &runs_path, &log_path)).await;
    seed_ready_with_options(&rig, MODEL_B, PERMISSION_MODE_ASK_FIRST, WORK_STYLE_NORMAL).await;
    let handle = rig.system.handle();
    let first_run = send_turn(&handle, "1", "First turn").await;
    turn_support::wait_run_status(&rig, THREAD_ID, &first_run, THREAD_STATUS_COMPLETED).await;
    set_permission_mode(&handle, "cmd-perm", PERMISSION_MODE_UNRESTRICTED).await;
    let second_run = send_turn(&handle, "2", "Second turn").await;
    let projection =
        turn_support::wait_run_status(&rig, THREAD_ID, &second_run, THREAD_STATUS_FAILED).await;
    let error = find_error_item(&projection, &second_run);
    assert_eq!(
        turn_support::body_text(error, TAG_FIELD),
        Some(expected_tag)
    );
    if check_model_message {
        assert_started_thread_model_error_message(error, MODEL_B);
    }
    assert_eq!(turn_support::counter_lines(&runs_path), SINGLE_RUN_COUNT);
    assert_eq!(count_log_line(&log_path, SET_CONFIG_LINE), TWO_SETUP_CALLS);
    assert_eq!(count_log_line(&log_path, PROMPT_LINE), ONE_PROMPT);
    stop_rig(rig).await;
}

fn live_setup_flags<'a>(
    failure_flag: &'a str,
    runs_path: &'a str,
    log_path: &'a str,
) -> Vec<&'a str> {
    vec![
        "--turn-script",
        "end-turn",
        "--models",
        MODELS_TWO,
        failure_flag,
        SECOND_CALL_ARG,
        "--run-counter",
        runs_path,
        "--request-log",
        log_path,
    ]
}

async fn run_new_worker_exit_case() {
    let rig = start_rig("worker-end-new-exit", fast_config()).await;
    let log_path = turn_support::request_log(&rig, REQUEST_LOG_NAME);
    let runs_path = turn_support::log_path(&rig.home, RUN_COUNTER_NAME);
    save_setup_agent(
        &rig,
        &[
            "--turn-script",
            "end-turn",
            "--models",
            MODELS_TWO,
            "--exit-on-set-config",
            "1",
            "--run-counter",
            &runs_path,
            "--request-log",
            &log_path,
        ],
    )
    .await;
    turn_support::seed_ready_with_model(&rig, PROJECT_ID, THREAD_ID, MODEL_B).await;
    let handle = rig.system.handle();
    let run_id = send_turn(&handle, "1", "Exit on setup").await;
    let projection =
        turn_support::wait_run_status(&rig, THREAD_ID, &run_id, THREAD_STATUS_FAILED).await;
    let error = find_error_item(&projection, &run_id);
    assert_eq!(
        turn_support::body_text(error, TAG_FIELD),
        Some(TAG_TRANSPORT_CLOSED)
    );
    assert_eq!(
        turn_support::counter_lines(&runs_path),
        MAX_NEW_WORKER_TRIES
    );
    assert_eq!(
        count_log_line(&log_path, INITIALIZE_LINE),
        MAX_NEW_WORKER_TRIES
    );
    assert_eq!(
        count_log_line(&log_path, SET_CONFIG_LINE),
        MAX_NEW_WORKER_TRIES
    );
    assert_eq!(count_log_line(&log_path, PROMPT_LINE), ZERO_PROMPTS);
    stop_rig(rig).await;
}

async fn run_new_worker_mode_error_case() {
    let rig = start_rig("worker-end-new-mode", fast_config()).await;
    let log_path = turn_support::request_log(&rig, REQUEST_LOG_NAME);
    let runs_path = turn_support::log_path(&rig.home, RUN_COUNTER_NAME);
    save_setup_agent(
        &rig,
        &[
            "--turn-script",
            "end-turn",
            "--modes",
            MODES_CODE_PLAN,
            "--fail-set-mode",
            "--run-counter",
            &runs_path,
            "--request-log",
            &log_path,
        ],
    )
    .await;
    seed_ready_with_options(
        &rig,
        turn_support::MODEL,
        PERMISSION_MODE_UNRESTRICTED,
        WORK_STYLE_PLAN_ONLY,
    )
    .await;
    let handle = rig.system.handle();
    let run_id = send_turn(&handle, "1", "Mode error on setup").await;
    let projection =
        turn_support::wait_run_status(&rig, THREAD_ID, &run_id, THREAD_STATUS_FAILED).await;
    let _error = find_error_item(&projection, &run_id);
    assert_eq!(
        turn_support::counter_lines(&runs_path),
        MAX_NEW_WORKER_TRIES
    );
    assert_eq!(
        count_log_line(&log_path, INITIALIZE_LINE),
        MAX_NEW_WORKER_TRIES
    );
    assert_eq!(
        count_log_line(&log_path, SET_MODE_LINE),
        MAX_NEW_WORKER_TRIES
    );
    assert_eq!(count_log_line(&log_path, PROMPT_LINE), ZERO_PROMPTS);
    stop_rig(rig).await;
}

async fn run_new_worker_recovery_case() {
    let rig = start_rig("worker-end-new-recover", fast_config()).await;
    let log_path = turn_support::request_log(&rig, REQUEST_LOG_NAME);
    let runs_path = turn_support::log_path(&rig.home, RUN_COUNTER_NAME);
    save_setup_agent(
        &rig,
        &[
            "--turn-script",
            "end-turn",
            "--models",
            MODELS_TWO,
            "--exit-on-set-config-runs",
            "4",
            "--run-counter",
            &runs_path,
            "--request-log",
            &log_path,
        ],
    )
    .await;
    turn_support::seed_ready_with_model(&rig, PROJECT_ID, THREAD_ID, MODEL_B).await;
    let handle = rig.system.handle();
    let run_id = send_turn(&handle, "1", "Recover on fifth try").await;
    let projection =
        turn_support::wait_run_status(&rig, THREAD_ID, &run_id, THREAD_STATUS_COMPLETED).await;
    assert_eq!(
        turn_support::counter_lines(&runs_path),
        MAX_NEW_WORKER_TRIES
    );
    assert_eq!(count_log_line(&log_path, PROMPT_LINE), ONE_PROMPT);
    assert!(
        projection
            .items
            .iter()
            .all(|item| item.item_type != ACTIVITY_ITEM_TYPE_NOTICE)
    );
    stop_rig(rig).await;
}

async fn run_failed_after_stopped_first_start() {
    let rig = start_rig("worker-end-b128-after-stop", fast_config()).await;
    let log_path = turn_support::request_log(&rig, REQUEST_LOG_NAME);
    let runs_path = turn_support::log_path(&rig.home, RUN_COUNTER_NAME);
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
            "--fail-set-config-on",
            SECOND_CALL_ARG,
            "--run-counter",
            &runs_path,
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
    turn_support::wait_run_status(&rig, THREAD_ID, &first_run, THREAD_STATUS_INTERRUPTED).await;
    assert_eq!(turn_support::counter_lines(&runs_path), SINGLE_RUN_COUNT);
    let second_run = send_turn(&handle, "2", "Second turn").await;
    let projection =
        turn_support::wait_run_status(&rig, THREAD_ID, &second_run, THREAD_STATUS_FAILED).await;
    assert_model_failure(&projection, &second_run, MODEL_B);
    assert_eq!(turn_support::counter_lines(&runs_path), SINGLE_RUN_COUNT);
    assert_eq!(count_log_line(&log_path, SET_CONFIG_LINE), TWO_SETUP_CALLS);
    assert_eq!(count_log_line(&log_path, PROMPT_LINE), ZERO_PROMPTS);
    fs::write(&gate_path, GATE_CONTENT).expect("write setup gate");
    stop_rig(rig).await;
}

async fn run_failed_after_failed_first_start() {
    let rig = start_rig("worker-end-b128-after-fail", fast_config()).await;
    let log_path = turn_support::request_log(&rig, REQUEST_LOG_NAME);
    let runs_path = turn_support::log_path(&rig.home, RUN_COUNTER_NAME);
    save_setup_agent(
        &rig,
        &[
            "--turn-script",
            "end-turn",
            "--models",
            MODELS_TWO,
            "--fail-set-config",
            "--run-counter",
            &runs_path,
            "--request-log",
            &log_path,
        ],
    )
    .await;
    turn_support::seed_ready_with_model(&rig, PROJECT_ID, THREAD_ID, MODEL_B).await;
    let handle = rig.system.handle();
    let first_run = send_turn(&handle, "1", "First turn").await;
    let first =
        turn_support::wait_run_status(&rig, THREAD_ID, &first_run, THREAD_STATUS_FAILED).await;
    assert_model_failure(&first, &first_run, MODEL_B);
    assert_eq!(
        turn_support::counter_lines(&runs_path),
        MAX_NEW_WORKER_TRIES
    );
    assert_eq!(
        count_log_line(&log_path, SET_CONFIG_LINE),
        MAX_NEW_WORKER_TRIES
    );
    assert_eq!(count_log_line(&log_path, PROMPT_LINE), ZERO_PROMPTS);
    let second_run = send_turn(&handle, "2", "Second turn").await;
    let second =
        turn_support::wait_run_status(&rig, THREAD_ID, &second_run, THREAD_STATUS_FAILED).await;
    assert_model_failure(&second, &second_run, MODEL_B);
    assert_eq!(
        turn_support::counter_lines(&runs_path),
        MAX_NEW_WORKER_TRIES
    );
    assert_eq!(
        count_log_line(&log_path, SET_CONFIG_LINE),
        FAILED_START_PLUS_LIVE_TRY
    );
    assert_eq!(count_log_line(&log_path, PROMPT_LINE), ZERO_PROMPTS);
    stop_rig(rig).await;
}

fn assert_model_failure(projection: &ThreadProjection, run_id: &str, model: &str) {
    let error = find_error_item(projection, run_id);
    assert_eq!(
        turn_support::body_text(error, TAG_FIELD),
        Some(TAG_MODEL_NOT_ADVERTISED)
    );
    assert_model_error_message(error, model);
}
