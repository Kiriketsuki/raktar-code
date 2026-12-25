mod common;
mod provider_worker_support;
mod turn_support;

use std::path::Path;

use provider_worker_support::{
    WorkerRig, agent_settings, args, fake_agent_path, fast_config, log_lines, save_agent,
    start_rig, stop_rig,
};
use raktar_core::{
    ACTIVITY_ITEM_TYPE_ERROR, ACTIVITY_ITEM_TYPE_MESSAGE, ACTIVITY_ITEM_TYPE_NOTICE,
    CONVERSATION_LOST_NOTICE_TEXT, DeliveryChoice, MESSAGE_ROLE_ASSISTANT, THREAD_STATUS_COMPLETED,
    THREAD_STATUS_FAILED,
};
use raktar_server::provider_worker::{ConversationStatus, WorkerStatus};
use raktar_server::thread_parts::ThreadProjection;

const PROJECT_ID: &str = "project-e19-live-worker";
const THREAD_ID: &str = "thread-e19-live-worker";
const TRANSPORT_CLOSED_TAG: &str = "transport-closed";
const DONE_TEXT: &str = "Done.";
const EXIT_ON_SECOND_PROMPT: &str = "2";
const LOAD_CALL_LINE: &str = "session/load";
const NEW_CALL_LINE: &str = "session/new";
const PROMPT_CALL_LINE: &str = "session/prompt";
const THIRD_MESSAGE_ID: &str = "message-3";

// Spec 05 A35, B208, B210, E19.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a35_e19_new_agent_process_under_live_worker_load_error_opens_new_conversation() {
    let rig = start_rig("worker-e19-process", fast_config()).await;
    let request_log = turn_support::request_log(&rig, "requests-e19p.txt");
    let run_counter = turn_support::request_log(&rig, "runs-e19p.txt");
    let prompt_counter = turn_support::request_log(&rig, "prompts-e19p.txt");
    save_e19_agent(&rig, &request_log, &run_counter, &prompt_counter).await;
    turn_support::seed_ready(&rig, PROJECT_ID, THREAD_ID).await;
    send_turn(&rig, 1, "First", THREAD_STATUS_COMPLETED).await;
    let (second_run_id, second_projection) =
        send_turn(&rig, 2, "Second", THREAD_STATUS_FAILED).await;
    let snapshot = rig.workers.snapshot();
    assert_eq!(snapshot.workers[0].status, WorkerStatus::Ready);
    assert_eq!(turn_support::counter_lines(&run_counter), 1);
    let worker_id = snapshot.workers[0].id.clone();
    let (third_run_id, third_projection) =
        send_turn(&rig, 3, "Third", THREAD_STATUS_COMPLETED).await;
    assert_e19_projection(
        &second_projection,
        &second_run_id,
        &third_projection,
        &third_run_id,
    );
    assert_e19_worker(&rig, &worker_id, &request_log, &run_counter);
    stop_rig(rig).await;
}

async fn save_e19_agent(
    rig: &WorkerRig,
    request_log: &str,
    run_counter: &str,
    prompt_counter: &str,
) {
    let arguments = args(&[
        "--turn-script",
        "end-turn",
        "--exit-on-prompt",
        EXIT_ON_SECOND_PROMPT,
        "--prompt-counter",
        prompt_counter,
        "--load-session",
        "--fail-load",
        "--request-log",
        request_log,
        "--run-counter",
        run_counter,
    ]);
    save_agent(
        rig,
        "cmd-e19-live-worker",
        agent_settings(&fake_agent_path(), &arguments),
    )
    .await;
}

async fn send_turn(
    rig: &WorkerRig,
    turn_number: u8,
    text: &str,
    expected_status: &str,
) -> (String, ThreadProjection) {
    let command_id = format!("cmd-send-{turn_number}");
    let message_id = format!("message-{turn_number}");
    let handle = rig.system.handle();
    let run_id = turn_support::send_run_id(
        &handle,
        &command_id,
        THREAD_ID,
        &message_id,
        text,
        DeliveryChoice::Automatic,
    )
    .await;
    let projection = turn_support::wait_run_status(rig, THREAD_ID, &run_id, expected_status).await;
    (run_id, projection)
}

fn assert_e19_projection(
    second_projection: &ThreadProjection,
    second_run_id: &str,
    third_projection: &ThreadProjection,
    third_run_id: &str,
) {
    let has_transport_error = second_projection.items.iter().any(|item| {
        item.item_type == ACTIVITY_ITEM_TYPE_ERROR
            && item.run_id.as_deref() == Some(second_run_id)
            && turn_support::body_text(item, "tag") == Some(TRANSPORT_CLOSED_TAG)
    });
    assert!(has_transport_error);
    let has_third_error = third_projection.items.iter().any(|item| {
        item.item_type == ACTIVITY_ITEM_TYPE_ERROR && item.run_id.as_deref() == Some(third_run_id)
    });
    assert!(!has_third_error);
    let has_done_reply = third_projection.items.iter().any(|item| {
        item.item_type == ACTIVITY_ITEM_TYPE_MESSAGE
            && item.run_id.as_deref() == Some(third_run_id)
            && turn_support::body_text(item, "role") == Some(MESSAGE_ROLE_ASSISTANT)
            && turn_support::body_text(item, "text").is_some_and(|text| text.contains(DONE_TEXT))
    });
    assert!(has_done_reply);
    assert_single_notice_before_third_message(third_projection, third_run_id);
}

fn assert_single_notice_before_third_message(projection: &ThreadProjection, run_id: &str) {
    let notices: Vec<_> = projection
        .items
        .iter()
        .filter(|item| {
            item.item_type == ACTIVITY_ITEM_TYPE_NOTICE
                && turn_support::body_text(item, "text") == Some(CONVERSATION_LOST_NOTICE_TEXT)
        })
        .collect();
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0].run_id.as_deref(), Some(run_id));
    let third_message = projection
        .items
        .iter()
        .find(|item| item.item_id == THIRD_MESSAGE_ID)
        .expect("third user message item");
    assert!(notices[0].ordinal < third_message.ordinal);
}

fn assert_e19_worker(rig: &WorkerRig, worker_id: &str, request_log: &str, run_counter: &str) {
    let snapshot = rig.workers.snapshot();
    assert_eq!(snapshot.workers.len(), 1);
    assert_eq!(snapshot.workers[0].id, worker_id);
    assert_eq!(snapshot.workers[0].status, WorkerStatus::Ready);
    assert_eq!(snapshot.conversations[0].status, ConversationStatus::Idle);
    assert_eq!(turn_support::counter_lines(run_counter), 2);
    let lines = log_lines(Path::new(request_log));
    let load_count = lines
        .iter()
        .filter(|line| line.as_str() == LOAD_CALL_LINE)
        .count();
    let new_count = lines
        .iter()
        .filter(|line| line.as_str() == NEW_CALL_LINE)
        .count();
    let prompt_count = lines
        .iter()
        .filter(|line| line.as_str() == PROMPT_CALL_LINE)
        .count();
    assert_eq!((load_count, new_count, prompt_count), (1, 2, 3));
}
