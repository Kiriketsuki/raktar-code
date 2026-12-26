mod common;
mod provider_worker_support;

use std::time::{Duration, Instant};

use provider_worker_support::*;
use raktar_messages::{
    FailureItem, PermissionMode, TurnStartReply, TurnStopReply, TurnStopRequest, WorkStyle,
};
use raktar_server::provider_worker::{
    ActivityBody, ActivityStatus, ProviderActivityItem, ProviderEvent, ProviderTurnStatus,
    WorkerStatus,
};
use tokio::sync::broadcast::{self, error::RecvError};

// Four times the 3 second cancel wait so CI does not flake, while red hangs fail fast.
const TURN_END_LIMIT: Duration = Duration::from_secs(12);
// Proves the 3 second cancel wait actually ran before turn completion.
const MIN_CANCEL_WAIT: Duration = Duration::from_millis(2_500);
// Shorter than the remaining cancel wait after the 800 ms quiet release.
const STOP_MAX_ELAPSED: Duration = Duration::from_millis(1_500);
const CANCELLED_TEXT: &str = "Stopping.";
const CANCELLED_SCRIPT: &str = "cancelled";
const TURN_ALREADY_ACTIVE_TAG: &str = "turn-already-active";

fn is_streaming_text(item: &ProviderActivityItem, needle: &str) -> bool {
    item.streaming && matches!(&item.body, ActivityBody::Text { text } if text.contains(needle))
}

fn has_streaming_text(items: &[ProviderActivityItem], needle: &str) -> bool {
    items.iter().any(|item| is_streaming_text(item, needle))
}

fn has_final_text(items: &[ProviderActivityItem], needle: &str, status: ActivityStatus) -> bool {
    items.iter().any(|item| {
        !item.streaming
            && item.status == status
            && matches!(&item.body, ActivityBody::Text { text } if text.contains(needle))
    })
}

async fn wait_streaming_text(
    events: &mut broadcast::Receiver<ProviderEvent>,
    turn_id: &str,
    needle: &str,
    limit: Duration,
) {
    let deadline = tokio::time::Instant::now() + limit;
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        assert!(!remaining.is_zero(), "timed out waiting for streaming text");
        match tokio::time::timeout(remaining, events.recv()).await {
            Ok(Ok(ProviderEvent::Activity {
                turn_id: item_turn_id,
                item,
                ..
            })) if item_turn_id == turn_id && is_streaming_text(&item, needle) => return,
            Ok(Ok(ProviderEvent::TurnEnded {
                turn_id: ended_id,
                status,
                ..
            })) if ended_id == turn_id => {
                panic!("turn ended before streaming text arrived: {status:?}");
            }
            Ok(Ok(_)) | Ok(Err(RecvError::Lagged(_))) => {}
            Ok(Err(RecvError::Closed)) => panic!("provider event channel closed"),
            Err(_) => panic!("timed out waiting for streaming text"),
        }
    }
}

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
            Ok(Ok(_)) | Ok(Err(RecvError::Lagged(_))) => {}
            Ok(Err(RecvError::Closed)) => panic!("provider event channel closed"),
            Err(_) => panic!("timed out waiting for turn end"),
        }
    }
}

async fn setup_cancelled_rig(name: &str, command_id: &str) -> WorkerRig {
    let rig = start_rig(name, fast_config()).await;
    let binary = fake_agent_path();
    let agent_args = args(&["--turn-script", CANCELLED_SCRIPT]);
    save_agent(&rig, command_id, agent_settings(&binary, &agent_args)).await;
    rig
}

fn assert_worker_ready(rig: &WorkerRig) {
    let snapshot = rig.workers.snapshot();
    assert_eq!(snapshot.workers[0].status, WorkerStatus::Ready);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn spec05_a8_e8_b137_cancelled_without_stop_with_held_text_ends_after_wait() {
    let rig = setup_cancelled_rig("worker-766-held-text", "cmd-766-held-text").await;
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
    // Confirms both the 800 ms quiet release and the final non-streaming item.
    assert!(has_streaming_text(&items, CANCELLED_TEXT));
    assert!(has_final_text(
        &items,
        CANCELLED_TEXT,
        ActivityStatus::Cancelled
    ));
    assert_worker_ready(&rig);
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn spec05_a8_e8_cancelled_wait_survives_worker_command() {
    let rig = setup_cancelled_rig("worker-766-cmd", "cmd-766-cmd").await;
    let mut events = rig.workers.subscribe();
    let request = turn_request(
        "thread-766-cmd",
        &rig.workspace,
        PermissionMode::AskFirst,
        WorkStyle::Normal,
    );
    let (turn_id, _) = start_accepted(&rig, &mut events, request.clone()).await;
    let started = Instant::now();
    wait_streaming_text(&mut events, &turn_id, CANCELLED_TEXT, TURN_END_LIMIT).await;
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
    assert!(has_final_text(
        &items,
        CANCELLED_TEXT,
        ActivityStatus::Cancelled
    ));
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn spec05_a8_e8_b28_stop_during_cancelled_wait_ends_turn() {
    let rig = setup_cancelled_rig("worker-766-stop", "cmd-766-stop").await;
    let mut events = rig.workers.subscribe();
    let thread_id = "thread-766-stop";
    let request = turn_request(
        thread_id,
        &rig.workspace,
        PermissionMode::AskFirst,
        WorkStyle::Normal,
    );
    let (turn_id, conversation_id) = start_accepted(&rig, &mut events, request).await;
    wait_streaming_text(&mut events, &turn_id, CANCELLED_TEXT, TURN_END_LIMIT).await;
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
    assert!(has_final_text(
        &items,
        CANCELLED_TEXT,
        ActivityStatus::Interrupted
    ));
    assert_worker_ready(&rig);
    stop_rig(rig).await;
}
