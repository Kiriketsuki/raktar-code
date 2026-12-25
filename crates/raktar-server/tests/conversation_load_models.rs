mod common;
mod provider_worker_support;

use std::path::Path;
use std::time::Duration;

use provider_worker_support::{
    WorkerRig, agent_settings, args, counter_lines, fake_agent_path, fast_config, has_text,
    log_lines, save_agent, simple_turn, start_rig, stop_rig, turn_request,
};
use raktar_messages::{FailureItem, PermissionMode, TurnStartReply, TurnStartRequest, WorkStyle};
use raktar_server::provider_worker::ProviderTurnStatus;

const THREAD_LOAD_MODELS: &str = "thread-load-models";
const THREAD_EXIT_FIRST_LOAD: &str = "thread-exit-first-load";
const OLD_SESSION: &str = "old-session";
const UPDATE_MODEL: &str = "update-only";
const REPLY_MODEL: &str = "reply-only";
const UPDATE_MODELS_ARG: &str = "update-only=Update";
const REPLY_MODELS_ARG: &str = "reply-only=Reply";
const NEW_SESSION_LINE: &str = "session/new";
const LOAD_SESSION_LINE: &str = "session/load id=old-session";
const PROMPT_LINE: &str = "session/prompt";
const DONE_TEXT: &str = "Done.";
const MODEL_NOT_ADVERTISED_TAG: &str = "model-not-advertised";
const CONVERSATION_OPEN_FAILED_TAG: &str = "conversation-open-failed";
const AGENT_EXIT_WAIT: Duration = Duration::from_millis(200);
const EXIT_ON_FIRST_LOAD: &str = "1";

fn model_request(rig: &WorkerRig, thread_id: &str, model: &str) -> TurnStartRequest {
    let mut request = turn_request(
        thread_id,
        &rig.workspace,
        PermissionMode::AskFirst,
        WorkStyle::Normal,
    );
    request.model = model.to_string();
    request
}

async fn start_failure(rig: &WorkerRig, request: TurnStartRequest) -> FailureItem {
    rig.system
        .handle()
        .seed_test_turn(&request.thread_id, &request.run_id, &request.attempt_id)
        .await
        .expect("seed test turn");
    match rig.workers.start_turn(request).await {
        TurnStartReply::Failed { error } => error,
        other => panic!("turn start must fail: {other:?}"),
    }
}

fn count_log(path: &Path, expected: &str) -> usize {
    log_lines(path)
        .iter()
        .filter(|line| line.as_str() == expected)
        .count()
}

fn worker_id_for_thread(rig: &WorkerRig, thread_id: &str) -> String {
    rig.workers
        .snapshot()
        .conversations
        .into_iter()
        .find(|conversation| conversation.thread_id == thread_id)
        .and_then(|conversation| conversation.worker_id)
        .expect("worker id for thread")
}

async fn create_conversation_and_close(
    rig: &WorkerRig,
    binary: &Path,
    thread_id: &str,
    request_log: &str,
    command_id: &str,
) -> String {
    save_agent(
        rig,
        command_id,
        agent_settings(
            binary,
            &args(&[
                "--turn-script",
                "end-turn",
                "--load-session",
                "--session-id",
                OLD_SESSION,
                "--request-log",
                request_log,
            ]),
        ),
    )
    .await;
    let first_request = turn_request(
        thread_id,
        &rig.workspace,
        PermissionMode::AskFirst,
        WorkStyle::Normal,
    );
    let (status, error, _) = simple_turn(rig, first_request).await;
    assert_eq!(status, ProviderTurnStatus::Completed);
    assert!(error.is_none());
    let worker_id = worker_id_for_thread(rig, thread_id);
    assert!(rig.workers.close_worker(&worker_id).await);
    worker_id
}

struct TestPaths {
    binary: std::path::PathBuf,
    request_log: std::path::PathBuf,
    run_counter: std::path::PathBuf,
    log_text: String,
    load_counter_text: String,
    run_counter_text: String,
}

impl TestPaths {
    fn new(rig: &WorkerRig, label: &str) -> Self {
        let request_log = rig.home.path.join(format!("requests-{label}.txt"));
        let load_counter = rig.home.path.join(format!("loads-{label}.txt"));
        let run_counter = rig.home.path.join(format!("runs-{label}.txt"));
        Self {
            binary: fake_agent_path(),
            log_text: request_log.to_string_lossy().into_owned(),
            load_counter_text: load_counter.to_string_lossy().into_owned(),
            run_counter_text: run_counter.to_string_lossy().into_owned(),
            request_log,
            run_counter,
        }
    }
}

async fn save_answer_then_exit_load_agent(rig: &WorkerRig, paths: &TestPaths) {
    let settings = agent_settings(
        &paths.binary,
        &args(&[
            "--turn-script",
            "answer-then-exit",
            "--load-session",
            "--session-id",
            OLD_SESSION,
            "--models",
            REPLY_MODELS_ARG,
            "--update-models",
            UPDATE_MODELS_ARG,
            "--early-model-update",
            "--request-log",
            &paths.log_text,
            "--run-counter",
            &paths.run_counter_text,
        ]),
    );
    save_agent(rig, "cmd-a65-load", settings).await;
}

async fn save_exit_on_first_load_agent(rig: &WorkerRig, paths: &TestPaths) {
    let settings = agent_settings(
        &paths.binary,
        &args(&[
            "--turn-script",
            "end-turn",
            "--load-session",
            "--session-id",
            OLD_SESSION,
            "--models",
            REPLY_MODELS_ARG,
            "--update-models",
            UPDATE_MODELS_ARG,
            "--early-model-update",
            "--load-counter",
            &paths.load_counter_text,
            "--exit-on-load-count",
            EXIT_ON_FIRST_LOAD,
            "--request-log",
            &paths.log_text,
            "--run-counter",
            &paths.run_counter_text,
        ]),
    );
    save_agent(rig, "cmd-b211-load", settings).await;
}

fn assert_same_worker(rig: &WorkerRig, thread_id: &str, worker_count: usize, expected_id: &str) {
    assert_eq!(rig.workers.snapshot().workers.len(), worker_count);
    assert_eq!(worker_id_for_thread(rig, thread_id), expected_id);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a65_b186_new_worker_uses_load_update_then_live_worker_uses_reply_model() {
    let rig = start_rig("load-models-a65", fast_config()).await;
    let paths = TestPaths::new(&rig, "load-models-a65");
    let first_worker = create_conversation_and_close(
        &rig,
        &paths.binary,
        THREAD_LOAD_MODELS,
        &paths.log_text,
        "cmd-a65-first",
    )
    .await;
    save_answer_then_exit_load_agent(&rig, &paths).await;
    let (status, error, _) =
        simple_turn(&rig, model_request(&rig, THREAD_LOAD_MODELS, UPDATE_MODEL)).await;
    assert_eq!(status, ProviderTurnStatus::Completed);
    assert!(error.is_none());
    let worker_count = rig.workers.snapshot().workers.len();
    let new_worker = worker_id_for_thread(&rig, THREAD_LOAD_MODELS);
    assert_ne!(new_worker, first_worker);
    tokio::time::sleep(AGENT_EXIT_WAIT).await;
    let (status, error, _) =
        simple_turn(&rig, model_request(&rig, THREAD_LOAD_MODELS, REPLY_MODEL)).await;
    assert_eq!(status, ProviderTurnStatus::Completed);
    assert!(error.is_none());
    assert_same_worker(&rig, THREAD_LOAD_MODELS, worker_count, &new_worker);
    assert_eq!(counter_lines(&paths.run_counter), 2);
    assert_eq!(count_log(&paths.request_log, LOAD_SESSION_LINE), 2);
    assert_eq!(count_log(&paths.request_log, NEW_SESSION_LINE), 1);
    tokio::time::sleep(AGENT_EXIT_WAIT).await;
    let error = start_failure(&rig, model_request(&rig, THREAD_LOAD_MODELS, UPDATE_MODEL)).await;
    assert_eq!(error.tag, MODEL_NOT_ADVERTISED_TAG);
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a65_b186_b211_agent_exit_during_first_load_uses_later_reply_model() {
    let rig = start_rig("load-models-b211", fast_config()).await;
    let paths = TestPaths::new(&rig, "load-models-b211");
    let first_worker = create_conversation_and_close(
        &rig,
        &paths.binary,
        THREAD_EXIT_FIRST_LOAD,
        &paths.log_text,
        "cmd-b211-first",
    )
    .await;
    std::fs::remove_file(&paths.request_log).expect("clear request log");
    save_exit_on_first_load_agent(&rig, &paths).await;
    let first_error = start_failure(
        &rig,
        model_request(&rig, THREAD_EXIT_FIRST_LOAD, REPLY_MODEL),
    )
    .await;
    assert_eq!(first_error.tag, CONVERSATION_OPEN_FAILED_TAG);
    assert_eq!(count_log(&paths.request_log, LOAD_SESSION_LINE), 1);
    assert_eq!(count_log(&paths.request_log, NEW_SESSION_LINE), 0);
    assert_eq!(count_log(&paths.request_log, PROMPT_LINE), 0);
    let worker_count = rig.workers.snapshot().workers.len();
    let new_worker = worker_id_for_thread(&rig, THREAD_EXIT_FIRST_LOAD);
    assert_ne!(new_worker, first_worker);
    let (status, error, items) = simple_turn(
        &rig,
        model_request(&rig, THREAD_EXIT_FIRST_LOAD, REPLY_MODEL),
    )
    .await;
    assert_eq!(status, ProviderTurnStatus::Completed);
    assert!(error.is_none());
    assert!(has_text(&items, DONE_TEXT));
    assert_eq!(count_log(&paths.request_log, LOAD_SESSION_LINE), 2);
    assert_eq!(count_log(&paths.request_log, NEW_SESSION_LINE), 0);
    assert_eq!(count_log(&paths.request_log, PROMPT_LINE), 1);
    assert_eq!(counter_lines(&paths.run_counter), 2);
    assert_same_worker(&rig, THREAD_EXIT_FIRST_LOAD, worker_count, &new_worker);
    let error = start_failure(
        &rig,
        model_request(&rig, THREAD_EXIT_FIRST_LOAD, UPDATE_MODEL),
    )
    .await;
    assert_eq!(error.tag, MODEL_NOT_ADVERTISED_TAG);
    stop_rig(rig).await;
}
