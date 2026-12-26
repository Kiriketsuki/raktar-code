mod common;
mod provider_worker_support;

use std::time::{Duration, Instant};

use provider_worker_support::*;
use raktar_messages::{
    FailureItem, PermissionMode, TurnStartReply, TurnStopReply, TurnStopRequest, WorkStyle,
};
use raktar_server::provider_worker::{
    ActivityBody, ProviderActivityItem, ProviderEvent, ProviderTurnStatus, WorkerStatus,
};
use tokio::sync::broadcast::{self, error::RecvError};

// Four times the 3 second cancel wait so CI does not flake, while red hangs fail fast.
const TURN_END_LIMIT: Duration = Duration::from_secs(12);
// Proves the 3 second cancel wait actually ran before turn completion.
const MIN_CANCEL_WAIT: Duration = Duration::from_millis(2_500);
// Gives the worker time to enter the 3 second wait before the 800 ms quiet tick.
const ENTER_CANCEL_WAIT_DELAY: Duration = Duration::from_millis(250);
// Proves stop ends the turn before the 3 second cancel wait expires.
const STOP_MAX_ELAPSED: Duration = Duration::from_secs(2);
const CANCELLED_TEXT: &str = "Stopping.";
const CANCELLED_SCRIPT: &str = "cancelled";
const PROMPT_METHOD: &str = "session/prompt";
const TURN_ALREADY_ACTIVE_TAG: &str = "turn-already-active";

async fn wait_turn_end_within(
    events: &mut broadcast::Receiver<ProviderEvent>,
    turn_id: &str,
    limit: Duration,
) -> (
    ProviderTurnStatus,
    Option<FailureItem>,
    Vec<ProviderActivityItem>,
) {
    let deadline = tokio::time::Instant::now() + limit;
    let mut items = Vec::new();
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        assert!(!remaining.is_zero(), "timed out waiting for turn end");
        match tokio::time::timeout(remaining, events.recv()).await {
            Ok(Ok(ProviderEvent::Activity {
                turn_id: item_turn_id,
                item,
                ..
            })) if item_turn_id == turn_id => items.push(item),
            Ok(Ok(ProviderEvent::TurnEnded {
                turn_id: ended_id,
                status,
                error,
                ..
            })) if ended_id == turn_id => return (status, error, items),
            Ok(Ok(_)) => {}
            Ok(Err(RecvError::Lagged(_))) => {}
            Ok(Err(RecvError::Closed)) => panic!("provider event channel closed"),
            Err(_) => panic!("timed out waiting for turn end"),
        }
    }
}

fn has_streaming_text(items: &[ProviderActivityItem], needle: &str) -> bool {
    items.iter().any(|item| {
        item.streaming && matches!(&item.body, ActivityBody::Text { text } if text.contains(needle))
    })
}

async fn setup_cancelled_rig(name: &str, command_id: &str, log_file: Option<&str>) -> WorkerRig {
    let rig = start_rig(name, fast_config()).await;
    let binary = fake_agent_path();
    let agent_args = match log_file {
        Some(file_name) => {
            let log_text = rig.home.path.join(file_name).to_string_lossy().into_owned();
            args(&[
                "--turn-script",
                CANCELLED_SCRIPT,
                "--request-log",
                &log_text,
            ])
        }
        None => args(&["--turn-script", CANCELLED_SCRIPT]),
    };
    save_agent(&rig, command_id, agent_settings(&binary, &agent_args)).await;
    rig
}

fn assert_worker_ready(rig: &WorkerRig) {
    let snapshot = rig.workers.snapshot();
    assert_eq!(snapshot.workers[0].status, WorkerStatus::Ready);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn spec05_a8_e8_b137_cancelled_without_stop_with_held_text_ends_after_wait() {
    let rig = setup_cancelled_rig("worker-766-held-text", "cmd-766-held-text", None).await;
    let mut events = rig.workers.subscribe();
    let request = turn_request(
        "thread-766-held-text",
        &rig.workspace,
        PermissionMode::AskFirst,
        WorkStyle::Normal,
    );
    let (turn_id, _) = start_accepted(&rig, &mut events, request).await;
    let started = Instant::now();
    let (status, error, items) = wait_turn_end_within(&mut events, &turn_id, TURN_END_LIMIT).await;
    assert_eq!(status, ProviderTurnStatus::Cancelled);
    assert!(error.is_none());
    assert!(started.elapsed() >= MIN_CANCEL_WAIT);
    // Confirms the 800 ms quiet release fired while the 3 second cancel wait ran.
    assert!(has_streaming_text(&items, CANCELLED_TEXT));
    assert!(has_text(&items, CANCELLED_TEXT));
    assert_worker_ready(&rig);
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn spec05_a8_e8_cancelled_wait_survives_worker_command() {
    let log_name = "requests-766-cmd.txt";
    let rig = setup_cancelled_rig("worker-766-cmd", "cmd-766-cmd", Some(log_name)).await;
    let request_log = rig.home.path.join(log_name);
    let mut events = rig.workers.subscribe();
    let request = turn_request(
        "thread-766-cmd",
        &rig.workspace,
        PermissionMode::AskFirst,
        WorkStyle::Normal,
    );
    let (turn_id, _) = start_accepted(&rig, &mut events, request.clone()).await;
    let started = Instant::now();
    wait_log_line(&request_log, PROMPT_METHOD).await;
    tokio::time::sleep(ENTER_CANCEL_WAIT_DELAY).await;
    match rig.workers.start_turn(request).await {
        TurnStartReply::Failed { error } => assert_eq!(error.tag, TURN_ALREADY_ACTIVE_TAG),
        other => panic!("second turn must fail during cancel wait: {other:?}"),
    }
    let snapshot = rig.workers.snapshot();
    let turn = snapshot
        .turns
        .iter()
        .find(|record| record.id == turn_id)
        .expect("turn record");
    assert_eq!(turn.status, ProviderTurnStatus::Running);
    let (status, error, items) = wait_turn_end_within(&mut events, &turn_id, TURN_END_LIMIT).await;
    assert_eq!(status, ProviderTurnStatus::Cancelled);
    assert!(error.is_none());
    assert!(started.elapsed() >= MIN_CANCEL_WAIT);
    assert!(has_text(&items, CANCELLED_TEXT));
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn spec05_a8_e8_b28_stop_during_cancelled_wait_ends_turn() {
    let log_name = "requests-766-stop.txt";
    let rig = setup_cancelled_rig("worker-766-stop", "cmd-766-stop", Some(log_name)).await;
    let request_log = rig.home.path.join(log_name);
    let mut events = rig.workers.subscribe();
    let thread_id = "thread-766-stop";
    let request = turn_request(
        thread_id,
        &rig.workspace,
        PermissionMode::AskFirst,
        WorkStyle::Normal,
    );
    let (turn_id, conversation_id) = start_accepted(&rig, &mut events, request).await;
    wait_log_line(&request_log, PROMPT_METHOD).await;
    tokio::time::sleep(ENTER_CANCEL_WAIT_DELAY).await;
    let stop_started = Instant::now();
    let stop = rig
        .workers
        .stop_turn(TurnStopRequest {
            thread_id: thread_id.to_string(),
            conversation_id,
            turn_id: turn_id.clone(),
        })
        .await;
    assert_eq!(stop, TurnStopReply::Stopped);
    let (status, error, items) = wait_turn_end_within(&mut events, &turn_id, TURN_END_LIMIT).await;
    assert_eq!(status, ProviderTurnStatus::Interrupted);
    assert!(error.is_none());
    assert!(stop_started.elapsed() < STOP_MAX_ELAPSED);
    assert!(has_text(&items, CANCELLED_TEXT));
    assert_worker_ready(&rig);
    stop_rig(rig).await;
}
