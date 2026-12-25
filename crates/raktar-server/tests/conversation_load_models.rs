mod common;
mod provider_worker_support;
mod turn_support;

use std::path::{Path, PathBuf};

use common::WAIT_TIMEOUT;
use common::process::wait_process_gone;
use provider_worker_support::{
    WorkerRig, agent_settings, args, counter_lines, fake_agent_path, fast_config, log_lines,
    save_agent, simple_turn, start_rig, stop_rig, turn_request,
};
use raktar_core::{
    ACTIVITY_ITEM_TYPE_ERROR, ACTIVITY_ITEM_TYPE_MESSAGE, ACTIVITY_ITEM_TYPE_NOTICE,
    DeliveryChoice, MESSAGE_ROLE_ASSISTANT, THREAD_STATUS_COMPLETED, THREAD_STATUS_FAILED,
};
use raktar_messages::{FailureItem, PermissionMode, TurnStartReply, TurnStartRequest, WorkStyle};
use raktar_server::provider_worker::ProviderTurnStatus;
use raktar_server::thread_parts::ThreadProjection;

const PROJECT_EXIT_FIRST_LOAD: &str = "project-exit-first-load";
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

async fn start_seeded_failure(rig: &WorkerRig, request: TurnStartRequest) -> FailureItem {
    rig.system
        .handle()
        .seed_test_turn(&request.thread_id, &request.run_id, &request.attempt_id)
        .await
        .expect("seed test turn");
    start_direct_failure(rig, request).await
}

async fn start_direct_failure(rig: &WorkerRig, request: TurnStartRequest) -> FailureItem {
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

async fn wait_agent_exit(pid_file: &Path) -> u32 {
    let pid_text = std::fs::read_to_string(pid_file).expect("read agent pid file");
    let pid = pid_text.trim().parse::<u32>().expect("parse agent pid");
    let gone = tokio::task::spawn_blocking(move || wait_process_gone(pid, WAIT_TIMEOUT))
        .await
        .expect("join agent exit wait");
    assert!(gone, "agent process {pid} did not exit within timeout");
    if let Err(error) = std::fs::remove_file(pid_file) {
        assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
    }
    tokio::task::yield_now().await;
    pid
}

struct TestPaths {
    binary: PathBuf,
    request_log: PathBuf,
    run_counter: PathBuf,
    pid_file: PathBuf,
    log_text: String,
    load_counter_text: String,
    run_counter_text: String,
    pid_file_text: String,
}

impl TestPaths {
    fn new(rig: &WorkerRig, label: &str) -> Self {
        let request_log = rig.home.path.join(format!("requests-{label}.txt"));
        let load_counter = rig.home.path.join(format!("loads-{label}.txt"));
        let run_counter = rig.home.path.join(format!("runs-{label}.txt"));
        let pid_file = rig.home.path.join(format!("agent-{label}.pid"));
        Self {
            binary: fake_agent_path(),
            log_text: request_log.to_string_lossy().into_owned(),
            load_counter_text: load_counter.to_string_lossy().into_owned(),
            run_counter_text: run_counter.to_string_lossy().into_owned(),
            pid_file_text: pid_file.to_string_lossy().into_owned(),
            request_log,
            run_counter,
            pid_file,
        }
    }
}

async fn create_worker_conversation_and_close(rig: &WorkerRig, paths: &TestPaths) -> String {
    save_agent(
        rig,
        "cmd-a65-first",
        agent_settings(
            &paths.binary,
            &args(&[
                "--turn-script",
                "end-turn",
                "--load-session",
                "--session-id",
                OLD_SESSION,
                "--request-log",
                &paths.log_text,
            ]),
        ),
    )
    .await;
    let first_request = turn_request(
        THREAD_LOAD_MODELS,
        &rig.workspace,
        PermissionMode::AskFirst,
        WorkStyle::Normal,
    );
    let (status, error, _) = simple_turn(rig, first_request).await;
    assert_eq!(status, ProviderTurnStatus::Completed);
    assert!(error.is_none());
    let worker_id = worker_id_for_thread(rig, THREAD_LOAD_MODELS);
    assert!(rig.workers.close_worker(&worker_id).await);
    worker_id
}

async fn create_command_conversation_and_close(rig: &WorkerRig, paths: &TestPaths) -> String {
    save_agent(
        rig,
        "cmd-b211-first",
        agent_settings(
            &paths.binary,
            &args(&[
                "--turn-script",
                "end-turn",
                "--load-session",
                "--session-id",
                OLD_SESSION,
                "--models",
                REPLY_MODELS_ARG,
                "--request-log",
                &paths.log_text,
            ]),
        ),
    )
    .await;
    turn_support::seed_ready_with_model(
        rig,
        PROJECT_EXIT_FIRST_LOAD,
        THREAD_EXIT_FIRST_LOAD,
        REPLY_MODEL,
    )
    .await;
    let first_run = send_command_turn(
        rig,
        "cmd-b211-send-1",
        "message-1",
        "First message",
        THREAD_STATUS_COMPLETED,
    )
    .await
    .0;
    assert!(!first_run.is_empty());
    let worker_id = worker_id_for_thread(rig, THREAD_EXIT_FIRST_LOAD);
    assert!(rig.workers.close_worker(&worker_id).await);
    worker_id
}

async fn send_command_turn(
    rig: &WorkerRig,
    command_id: &str,
    message_id: &str,
    text: &str,
    expected_status: &str,
) -> (String, ThreadProjection) {
    let run_id = turn_support::send_run_id(
        &rig.system.handle(),
        command_id,
        THREAD_EXIT_FIRST_LOAD,
        message_id,
        text,
        DeliveryChoice::Automatic,
    )
    .await;
    let projection =
        turn_support::wait_run_status(rig, THREAD_EXIT_FIRST_LOAD, &run_id, expected_status).await;
    (run_id, projection)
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
            "--pid-file",
            &paths.pid_file_text,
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

fn assert_b211_failed_projection(projection: &ThreadProjection, run_id: &str) {
    let has_open_error = projection.items.iter().any(|item| {
        item.item_type == ACTIVITY_ITEM_TYPE_ERROR
            && item.run_id.as_deref() == Some(run_id)
            && turn_support::body_text(item, "tag") == Some(CONVERSATION_OPEN_FAILED_TAG)
    });
    assert!(has_open_error);
    assert!(
        !projection
            .items
            .iter()
            .any(|item| item.item_type == ACTIVITY_ITEM_TYPE_NOTICE)
    );
}

fn assert_b211_completed_projection(projection: &ThreadProjection, run_id: &str) {
    let has_done = projection.items.iter().any(|item| {
        item.item_type == ACTIVITY_ITEM_TYPE_MESSAGE
            && item.run_id.as_deref() == Some(run_id)
            && turn_support::body_text(item, "role") == Some(MESSAGE_ROLE_ASSISTANT)
            && turn_support::body_text(item, "text").is_some_and(|text| text.contains(DONE_TEXT))
    });
    assert!(has_done);
    assert!(!projection.items.iter().any(|item| {
        item.item_type == ACTIVITY_ITEM_TYPE_ERROR && item.run_id.as_deref() == Some(run_id)
    }));
    assert!(
        !projection
            .items
            .iter()
            .any(|item| item.item_type == ACTIVITY_ITEM_TYPE_NOTICE)
    );
}

// Spec 05 A65, B186.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a65_b186_new_worker_uses_load_update_then_live_worker_uses_reply_model() {
    let rig = start_rig("load-models-a65", fast_config()).await;
    let paths = TestPaths::new(&rig, "load-models-a65");
    let first_worker = create_worker_conversation_and_close(&rig, &paths).await;
    save_answer_then_exit_load_agent(&rig, &paths).await;
    let (status, error, _) =
        simple_turn(&rig, model_request(&rig, THREAD_LOAD_MODELS, UPDATE_MODEL)).await;
    assert_eq!(status, ProviderTurnStatus::Completed);
    assert!(error.is_none());
    let worker_count = rig.workers.snapshot().workers.len();
    let new_worker = worker_id_for_thread(&rig, THREAD_LOAD_MODELS);
    assert_ne!(new_worker, first_worker);
    let first_pid = wait_agent_exit(&paths.pid_file).await;
    let (status, error, _) =
        simple_turn(&rig, model_request(&rig, THREAD_LOAD_MODELS, REPLY_MODEL)).await;
    assert_eq!(status, ProviderTurnStatus::Completed);
    assert!(error.is_none());
    assert_same_worker(&rig, THREAD_LOAD_MODELS, worker_count, &new_worker);
    assert_eq!(counter_lines(&paths.run_counter), 2);
    assert_eq!(count_log(&paths.request_log, LOAD_SESSION_LINE), 2);
    assert_eq!(count_log(&paths.request_log, NEW_SESSION_LINE), 1);
    let second_pid = wait_agent_exit(&paths.pid_file).await;
    assert_ne!(second_pid, first_pid);
    let error =
        start_seeded_failure(&rig, model_request(&rig, THREAD_LOAD_MODELS, UPDATE_MODEL)).await;
    assert_eq!(error.tag, MODEL_NOT_ADVERTISED_TAG);
    stop_rig(rig).await;
}

// Spec 05 A65, B186, B211.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a65_b186_b211_agent_exit_during_first_load_uses_later_reply_model() {
    let rig = start_rig("load-models-b211", fast_config()).await;
    let paths = TestPaths::new(&rig, "load-models-b211");
    let first_worker = create_command_conversation_and_close(&rig, &paths).await;
    std::fs::remove_file(&paths.request_log).expect("clear request log");
    save_exit_on_first_load_agent(&rig, &paths).await;
    let (failed_run, failed_projection) = send_command_turn(
        &rig,
        "cmd-b211-send-2",
        "message-2",
        "Second message",
        THREAD_STATUS_FAILED,
    )
    .await;
    assert_b211_failed_projection(&failed_projection, &failed_run);
    assert_eq!(count_log(&paths.request_log, LOAD_SESSION_LINE), 1);
    assert_eq!(count_log(&paths.request_log, NEW_SESSION_LINE), 0);
    assert_eq!(count_log(&paths.request_log, PROMPT_LINE), 0);
    let worker_count = rig.workers.snapshot().workers.len();
    let new_worker = worker_id_for_thread(&rig, THREAD_EXIT_FIRST_LOAD);
    assert_ne!(new_worker, first_worker);
    let (completed_run, completed_projection) = send_command_turn(
        &rig,
        "cmd-b211-send-3",
        "message-3",
        "Third message",
        THREAD_STATUS_COMPLETED,
    )
    .await;
    assert_b211_completed_projection(&completed_projection, &completed_run);
    assert_eq!(count_log(&paths.request_log, LOAD_SESSION_LINE), 2);
    assert_eq!(count_log(&paths.request_log, NEW_SESSION_LINE), 0);
    assert_eq!(count_log(&paths.request_log, PROMPT_LINE), 1);
    assert_eq!(counter_lines(&paths.run_counter), 2);
    assert_same_worker(&rig, THREAD_EXIT_FIRST_LOAD, worker_count, &new_worker);
    let error = start_direct_failure(
        &rig,
        model_request(&rig, THREAD_EXIT_FIRST_LOAD, UPDATE_MODEL),
    )
    .await;
    assert_eq!(error.tag, MODEL_NOT_ADVERTISED_TAG);
    stop_rig(rig).await;
}
