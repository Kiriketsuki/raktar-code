mod common;
mod provider_worker_support;
mod turn_support;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use provider_worker_support::{
    WorkerRig, agent_settings, args, fake_agent_path, fast_config, save_agent, start_rig, stop_rig,
    wait_log_line,
};
use raktar_core::{
    ACTIVITY_ITEM_TYPE_ERROR, ACTIVITY_ITEM_TYPE_NOTICE, ATTEMPT_STATUS_INTERRUPTED,
    ATTEMPT_STATUS_PENDING, DeliveryChoice, LOCAL_PROVIDER_ID, PERMISSION_MODE_ASK_FIRST,
    PERMISSION_MODE_UNRESTRICTED, ProviderCheckResult, RecordProviderCheck,
    THREAD_STATUS_COMPLETED, THREAD_STATUS_FAILED, THREAD_STATUS_INTERRUPTED,
    THREAD_STATUS_STARTING, WORK_STYLE_NORMAL, WORK_STYLE_PLAN_ONLY,
};
use raktar_messages::ActivityItemRecord;
use raktar_server::command_task::{CommandOutcome, CreateThreadInput, ThreadCreateOutcome};
use raktar_server::thread_parts::ThreadProjection;

const PROJECT_ID: &str = "project-1";
const THREAD_ID: &str = "thread-1";
const AGENT_COMMAND_ID: &str = "cmd-agent";
const REQUEST_LOG_NAME: &str = "requests.txt";
const RUN_COUNTER_NAME: &str = "runs.txt";
const GATE_FILE_NAME: &str = "setup.go";
const GATE_CONTENT: &[u8] = b"go";
const MODELS_TWO: &str = "a=Alpha,b=Beta";
const MODEL_ALPHA: &str = "a=Alpha";
const MODEL_B: &str = "b";
const MODES_CODE_PLAN: &str = "code:code=Code,plan=Plan";
const INITIALIZE_LINE: &str = "initialize";
const SET_CONFIG_LINE: &str = "session/set_config_option";
const SET_MODE_LINE: &str = "session/set_mode";
const PROMPT_LINE: &str = "session/prompt";
const TAG_FIELD: &str = "tag";
const MESSAGE_FIELD: &str = "message";
const TAG_MODEL_NOT_ADVERTISED: &str = "model-not-advertised";
const TAG_TRANSPORT_CLOSED: &str = "transport-closed";
const TAG_INVALID_FOLDER: &str = "invalid-folder";
const MSG_ANOTHER_MODEL: &str = "another model";
const MSG_NEW_THREAD: &str = "new thread";
const MSG_AGENT_OFFERS: &str = "agent that offers";
const HELD_SETUP_WAIT: Duration = Duration::from_millis(150);
const MAX_NEW_WORKER_TRIES: usize = 5;
const WAIT_LIMIT: Duration = common::WAIT_TIMEOUT;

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
    assert_eq!(count_log_line(&log_path, PROMPT_LINE), 0);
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
    assert_eq!(count_log_line(&log_path, PROMPT_LINE), 1);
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
    assert_eq!(count_log_line(&log_path, PROMPT_LINE), 0);
    let second_run = send_turn(&handle, "2", "Second turn").await;
    turn_support::wait_run_status(&rig, THREAD_ID, &second_run, THREAD_STATUS_COMPLETED).await;
    assert_eq!(count_log_line(&log_path, SET_CONFIG_LINE), 2);
    assert_eq!(count_log_line(&log_path, PROMPT_LINE), 1);
    stop_rig(rig).await;
}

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
    assert_eq!(turn_support::counter_lines(&runs_path), 0);
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 A38 and E20. Refused and removed models fail with a named error and no prompt.
async fn spec05_a38_e20_refused_and_removed_model_fail_with_named_error_and_no_prompt() {
    run_refused_model_case().await;
    run_removed_model_case().await;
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
        assert_model_error_message(error, MODEL_B);
    }
    assert_eq!(turn_support::counter_lines(&runs_path), 1);
    assert_eq!(count_log_line(&log_path, SET_CONFIG_LINE), 2);
    assert_eq!(count_log_line(&log_path, PROMPT_LINE), 1);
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
        "2",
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
    assert_eq!(count_log_line(&log_path, PROMPT_LINE), 0);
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
    assert_eq!(count_log_line(&log_path, PROMPT_LINE), 0);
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
    assert_eq!(count_log_line(&log_path, PROMPT_LINE), 1);
    assert!(
        projection
            .items
            .iter()
            .all(|item| item.item_type != ACTIVITY_ITEM_TYPE_NOTICE)
    );
    stop_rig(rig).await;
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
    assert_eq!(count_log_line(&log_path, PROMPT_LINE), 0);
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
    assert_eq!(count_log_line(&log_path, PROMPT_LINE), 1);
    let second_run = send_turn(&handle, "2", "Second turn").await;
    let projection =
        turn_support::wait_run_status(&rig, THREAD_ID, &second_run, THREAD_STATUS_FAILED).await;
    let error = find_error_item(&projection, &second_run);
    assert_eq!(
        turn_support::body_text(error, TAG_FIELD),
        Some(TAG_MODEL_NOT_ADVERTISED)
    );
    assert_model_error_message(error, MODEL_B);
    assert_eq!(count_log_line(&log_path, PROMPT_LINE), 1);
    stop_rig(rig).await;
}

async fn save_setup_agent(rig: &WorkerRig, flags: &[&str]) {
    save_agent(
        rig,
        AGENT_COMMAND_ID,
        agent_settings(&fake_agent_path(), &args(flags)),
    )
    .await;
}

async fn send_turn(
    handle: &raktar_server::command_task::CommandHandle,
    suffix: &str,
    text: &str,
) -> String {
    turn_support::send_run_id(
        handle,
        &format!("cmd-send-{suffix}"),
        THREAD_ID,
        &format!("message-{suffix}"),
        text,
        DeliveryChoice::Automatic,
    )
    .await
}

async fn set_permission_mode(
    handle: &raktar_server::command_task::CommandHandle,
    command_id: &str,
    mode: &str,
) {
    let reply = tokio::time::timeout(
        WAIT_LIMIT,
        handle.set_thread_permission_mode(command_id, THREAD_ID, mode),
    )
    .await
    .expect("permission mode timeout")
    .expect("permission mode result");
    assert!(matches!(reply.outcome, CommandOutcome::Accepted { .. }));
}

async fn seed_ready_with_options(
    rig: &WorkerRig,
    model: &str,
    permission_mode: &str,
    work_style: &str,
) {
    let handle = rig.system.handle();
    record_ready_provider(&handle).await;
    let root = path_string(&rig.workspace);
    let project_reply = tokio::time::timeout(
        WAIT_LIMIT,
        handle.create_project("cmd-project", PROJECT_ID, "Project", &root, false),
    )
    .await
    .expect("project timeout")
    .expect("project result");
    assert!(matches!(
        project_reply.outcome,
        CommandOutcome::Accepted { .. }
    ));
    let thread_reply = tokio::time::timeout(
        WAIT_LIMIT,
        handle.create_thread(CreateThreadInput {
            command_id: "cmd-thread",
            thread_id: Some(THREAD_ID),
            project_id: PROJECT_ID,
            title: "Thread",
            provider: LOCAL_PROVIDER_ID,
            model,
            permission_mode,
            work_style,
        }),
    )
    .await
    .expect("thread timeout")
    .expect("thread result");
    assert!(matches!(
        thread_reply.outcome,
        ThreadCreateOutcome::Accepted { .. }
    ));
}

async fn record_ready_provider(handle: &raktar_server::command_task::CommandHandle) {
    let input = RecordProviderCheck {
        command_id: "cmd-provider".to_string(),
        event_id: "evt-provider".to_string(),
        stream: String::new(),
        occurred_at: turn_support::FIXED_TIME.to_string(),
        provider_id: LOCAL_PROVIDER_ID.to_string(),
        checked_at: turn_support::FIXED_TIME.to_string(),
        result: ProviderCheckResult::CheckSuccess {
            agent_version: None,
            models: None,
        },
    };
    tokio::time::timeout(WAIT_LIMIT, handle.record_provider_check(input))
        .await
        .expect("provider check timeout")
        .expect("provider check");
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

fn current_attempt<'a>(
    projection: &'a ThreadProjection,
    run_id: &str,
) -> &'a raktar_messages::AttemptRecord {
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

fn find_error_item<'a>(projection: &'a ThreadProjection, run_id: &str) -> &'a ActivityItemRecord {
    projection
        .items
        .iter()
        .find(|item| {
            item.item_type == ACTIVITY_ITEM_TYPE_ERROR && item.run_id.as_deref() == Some(run_id)
        })
        .expect("error item")
}

fn assert_model_error_message(error: &ActivityItemRecord, model: &str) {
    let message = turn_support::body_text(error, MESSAGE_FIELD).expect("error message");
    assert!(message.contains(model), "message missing model: {message}");
    assert!(
        message.contains(MSG_ANOTHER_MODEL),
        "message missing hint: {message}"
    );
    assert!(
        message.contains(MSG_NEW_THREAD),
        "message missing hint: {message}"
    );
    assert!(
        message.contains(MSG_AGENT_OFFERS),
        "message missing hint: {message}"
    );
}

fn count_log_line(path: &str, line: &str) -> usize {
    let path_ref = PathBuf::from(path);
    fs::read_to_string(path_ref)
        .map(|text| text.lines().filter(|entry| *entry == line).count())
        .unwrap_or(0)
}

fn path_string(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}
