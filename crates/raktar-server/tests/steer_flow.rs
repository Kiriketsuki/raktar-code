mod common;
mod provider_worker_support;
mod turn_support;

use std::path::PathBuf;
use std::time::Duration;

use provider_worker_support::{
    WorkerRig, agent_settings, args, fake_agent_path, fast_config, save_agent, start_rig, stop_rig,
    wait_log_line,
};
use raktar_core::{
    ACTIVITY_ITEM_CHANGED_EVENT, ACTIVITY_ITEM_STATUS_CANCELLED, ACTIVITY_ITEM_STATUS_COMPLETED,
    ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST, ACTIVITY_ITEM_TYPE_MESSAGE, ATTEMPT_REASON_INITIAL,
    ATTEMPT_REASON_STEER_RESTART, ATTEMPT_STATUS_COMPLETED, ATTEMPT_STATUS_SUPERSEDED,
    DeliveryChoice, FIRST_ATTEMPT_ORDINAL, PERMISSION_MODE_ASK_FIRST, PERMISSION_MODE_UNRESTRICTED,
    THREAD_STATUS_CANCELLED, THREAD_STATUS_COMPLETED, THREAD_STATUS_QUEUED, THREAD_STATUS_RUNNING,
    is_open_item_status,
};
use raktar_messages::{
    ActivityItemChanged, ActivityItemRecord, AttemptRecord, CapabilityReport, FromValue, RunRecord,
};
use raktar_server::command_task::{
    CommandHandle, CommandOutcome, CommandSystem, LiveEvent, RunCommandOutcome,
};
use raktar_server::follow_up_task::FollowUpConfig;
use raktar_server::identity::load_or_create_environment_identity;
use raktar_server::state_home;
use raktar_server::thread_parts::{ThreadProjection, thread_projection};
use raktar_store::Store;
use tokio::sync::broadcast;
use tokio::sync::broadcast::error::TryRecvError;

const PROJECT_ID: &str = "project-1";
const THREAD_ID: &str = "thread-1";
const MESSAGE_1_ID: &str = "message-1";
const MESSAGE_STEER_ID: &str = "message-steer-1";
const MESSAGE_STEER_EARLY_ID: &str = "message-steer-early";
const SECOND_ATTEMPT_ORDINAL: u64 = 2;
const CONFLICT_TAG: &str = "conflict";
const EARLY_STARTUP_TIMEOUT: Duration = Duration::from_secs(5);
const COMMAND_ITEM_TYPE: &str = "command";
const INITIALIZE_LOG_LINE: &str = "initialize";
const SESSION_PROMPT_LOG_LINE: &str = "session/prompt";
const HANDSHAKE_GATE_FILE: &str = "handshake.go";
const PROMPT_DELAY_MS: &str = "1000";

struct SavedProjection {
    runs: Vec<RunRecord>,
    attempts: Vec<AttemptRecord>,
    capability_report: Option<CapabilityReport>,
    item_keys: Vec<(String, Option<String>, String, u64)>,
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a6_b20_b80_b119_b125_b126_steer_restart_keeps_attempt_ids_across_restart() {
    let rig = start_rig("steer-restart", fast_config()).await;
    let request_log = turn_support::request_log(&rig, "requests-steer-restart.txt");
    save_fake_agent(
        &rig,
        &["--turn-script", "full", "--request-log", &request_log],
    )
    .await;
    turn_support::seed_ready_with_mode(&rig, PROJECT_ID, THREAD_ID, PERMISSION_MODE_ASK_FIRST)
        .await;
    let handle = rig.system.handle();
    let mut live = handle.subscribe();
    let run_1 = turn_support::send_run_id(
        &handle,
        "cmd-send-1",
        THREAD_ID,
        MESSAGE_1_ID,
        "Start work",
        DeliveryChoice::Automatic,
    )
    .await;
    let running = wait_running_with_pending_and_item(&rig, &run_1).await;
    let attempt_1_id = running_attempt_id(&running, &run_1);
    set_permission_mode_accepted(&handle, "cmd-mode-1", PERMISSION_MODE_UNRESTRICTED).await;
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
    let attempt_2_id = assert_completed_steer_projection(&completed, &run_1, &attempt_1_id);
    let live_items = drain_activity_items(&mut live);
    assert_live_attempt_ids(&live_items, &attempt_1_id, &attempt_2_id);
    assert_duplicate_steer_rejected(&handle, "cmd-dup-steer-1", MESSAGE_STEER_ID, "Duplicate")
        .await;
    let before = snapshot_keys(&completed);
    drop(live);
    drop(handle);
    restart_and_verify_after_steer(rig, &before).await;
}

async fn restart_and_verify_after_steer(rig: WorkerRig, before: &SavedProjection) {
    let WorkerRig {
        home,
        mut system,
        workers,
        workspace: _,
    } = rig;
    drop(workers);
    system.shutdown().await;
    let mut restarted = restart_command_system(&home);
    assert_restarted_projection_matches(&restarted, before).await;
    let restarted_handle = restarted.handle();
    assert_duplicate_steer_rejected(
        &restarted_handle,
        "cmd-dup-steer-2",
        MESSAGE_STEER_ID,
        "Duplicate after restart",
    )
    .await;
    drop(restarted_handle);
    restarted.shutdown().await;
}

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
    save_delayed_full_agent(&rig, &request_log).await;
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

async fn save_delayed_full_agent(rig: &WorkerRig, log: &str) {
    save_fake_agent(
        rig,
        &[
            "--turn-script",
            "full",
            "--prompt-delay-ms",
            PROMPT_DELAY_MS,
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

async fn save_fake_agent(rig: &WorkerRig, flags: &[&str]) {
    let binary = fake_agent_path();
    save_agent(rig, "cmd-agent", agent_settings(&binary, &args(flags))).await;
}

async fn wait_running_with_pending_and_item(rig: &WorkerRig, run_id: &str) -> ThreadProjection {
    turn_support::wait_projection(rig, THREAD_ID, |projection| {
        let is_running = projection
            .runs
            .iter()
            .any(|run| run.run_id == run_id && run.status == THREAD_STATUS_RUNNING);
        let has_open_command = projection.items.iter().any(|item| {
            item.run_id.as_deref() == Some(run_id)
                && item.item_type == COMMAND_ITEM_TYPE
                && is_open_item_status(&item.status)
        });
        is_running && !projection.pending_requests.is_empty() && has_open_command
    })
    .await
}

fn running_attempt_id(projection: &ThreadProjection, run_id: &str) -> String {
    let run = projection
        .runs
        .iter()
        .find(|row| row.run_id == run_id)
        .expect("running run");
    let attempt_id = run.current_attempt.clone().expect("attempt 1 id");
    let attempt = projection
        .attempts
        .iter()
        .find(|row| row.attempt_id == attempt_id)
        .expect("attempt 1 row");
    assert_eq!(attempt.ordinal, FIRST_ATTEMPT_ORDINAL);
    attempt_id
}

async fn set_permission_mode_accepted(handle: &CommandHandle, command_id: &str, mode: &str) {
    let reply = tokio::time::timeout(
        common::WAIT_TIMEOUT,
        handle.set_thread_permission_mode(command_id, THREAD_ID, mode),
    )
    .await
    .expect("permission mode timeout")
    .expect("permission mode result");
    assert!(
        matches!(reply.outcome, CommandOutcome::Accepted { .. }),
        "permission mode change must be accepted: {reply:?}"
    );
}

fn assert_completed_steer_projection(
    projection: &ThreadProjection,
    run_1: &str,
    attempt_1_id: &str,
) -> String {
    assert_eq!(projection.runs.len(), 1);
    let run = &projection.runs[0];
    assert_eq!(run.run_id, run_1);
    assert_eq!(run.status, THREAD_STATUS_COMPLETED);
    assert!(projection.pending_requests.is_empty());
    let attempt_2_id = assert_completed_steer_attempts(projection, run_1, attempt_1_id);
    assert_capabilities(projection);
    assert_steer_item_order_and_attempts(projection, run_1, attempt_1_id, &attempt_2_id);
    attempt_2_id
}

fn assert_completed_steer_attempts(
    projection: &ThreadProjection,
    run_id: &str,
    attempt_1_id: &str,
) -> String {
    let mut attempts: Vec<&AttemptRecord> = projection
        .attempts
        .iter()
        .filter(|attempt| attempt.run_id == run_id)
        .collect();
    attempts.sort_by_key(|attempt| attempt.ordinal);
    assert_eq!(attempts.len(), 2);
    assert_eq!(attempts[0].attempt_id, attempt_1_id);
    assert_eq!(attempts[0].ordinal, FIRST_ATTEMPT_ORDINAL);
    assert_eq!(attempts[0].status, ATTEMPT_STATUS_SUPERSEDED);
    assert_eq!(attempts[0].reason, ATTEMPT_REASON_INITIAL);
    assert_eq!(attempts[1].ordinal, SECOND_ATTEMPT_ORDINAL);
    assert_eq!(attempts[1].status, ATTEMPT_STATUS_COMPLETED);
    assert_eq!(attempts[1].reason, ATTEMPT_REASON_STEER_RESTART);
    assert_ne!(attempts[1].attempt_id, attempt_1_id);
    attempts[1].attempt_id.clone()
}

fn assert_capabilities(projection: &ThreadProjection) {
    let report = projection
        .capability_report
        .as_ref()
        .expect("stored capability report");
    assert!(report.turns.steer_by_interrupt_and_restart);
    assert!(!report.turns.active_steering);
    assert!(report.turns.queued_messages);
}

fn assert_steer_item_order_and_attempts(
    projection: &ThreadProjection,
    run_1: &str,
    attempt_1_id: &str,
    attempt_2_id: &str,
) {
    let first_user = find_item(projection, MESSAGE_1_ID);
    assert_eq!(first_user.run_id.as_deref(), Some(run_1));
    assert_eq!(first_user.attempt_id, None);
    let steer_item = find_item(projection, MESSAGE_STEER_ID);
    assert_eq!(steer_item.run_id.as_deref(), Some(run_1));
    assert_eq!(steer_item.attempt_id, None);
    let non_user: Vec<&ActivityItemRecord> = projection
        .items
        .iter()
        .filter(|item| {
            item.run_id.as_deref() == Some(run_1)
                && item.item_id != MESSAGE_1_ID
                && item.item_id != MESSAGE_STEER_ID
        })
        .collect();
    let attempt_1_items: Vec<&&ActivityItemRecord> = non_user
        .iter()
        .filter(|item| item.attempt_id.as_deref() == Some(attempt_1_id))
        .collect();
    let attempt_2_items: Vec<&&ActivityItemRecord> = non_user
        .iter()
        .filter(|item| item.attempt_id.as_deref() == Some(attempt_2_id))
        .collect();
    assert!(!attempt_1_items.is_empty());
    assert!(!attempt_2_items.is_empty());
    assert_eq!(
        non_user.len(),
        attempt_1_items.len() + attempt_2_items.len()
    );
    assert!(
        attempt_1_items
            .iter()
            .all(|item| item.ordinal < steer_item.ordinal)
    );
    assert!(
        attempt_2_items
            .iter()
            .all(|item| item.ordinal > steer_item.ordinal)
    );
    assert_attempt_one_closed(projection, &attempt_1_items);
}

fn assert_attempt_one_closed(
    projection: &ThreadProjection,
    attempt_1_items: &[&&ActivityItemRecord],
) {
    assert!(
        projection
            .items
            .iter()
            .all(|item| !is_open_item_status(&item.status)),
        "completed run must have no open items"
    );
    let mut saw_cancelled_command = false;
    let mut saw_cancelled_request = false;
    for item in attempt_1_items {
        assert!(!is_open_item_status(&item.status));
        if item.item_type == COMMAND_ITEM_TYPE {
            assert_eq!(item.status, ACTIVITY_ITEM_STATUS_CANCELLED);
            saw_cancelled_command = true;
        } else if item.item_type == ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST {
            assert_eq!(item.status, ACTIVITY_ITEM_STATUS_CANCELLED);
            saw_cancelled_request = true;
        } else if item.item_type == ACTIVITY_ITEM_TYPE_MESSAGE {
            assert!(matches!(
                item.status.as_str(),
                ACTIVITY_ITEM_STATUS_COMPLETED | ACTIVITY_ITEM_STATUS_CANCELLED
            ));
        }
    }
    assert!(saw_cancelled_command, "missing cancelled attempt 1 command");
    assert!(saw_cancelled_request, "missing cancelled attempt 1 request");
}

fn find_item<'a>(projection: &'a ThreadProjection, item_id: &str) -> &'a ActivityItemRecord {
    projection
        .items
        .iter()
        .find(|item| item.item_id == item_id)
        .expect("activity item")
}

fn drain_activity_items(live: &mut broadcast::Receiver<LiveEvent>) -> Vec<ActivityItemRecord> {
    let mut items = Vec::new();
    loop {
        match live.try_recv() {
            Ok(live_event) if live_event.event.event_type == ACTIVITY_ITEM_CHANGED_EVENT => {
                let changed = ActivityItemChanged::from_value(live_event.event.payload)
                    .expect("decode activity item changed");
                items.push(changed.item);
            }
            Ok(_) => {}
            Err(TryRecvError::Empty | TryRecvError::Closed) => break,
            Err(TryRecvError::Lagged(skipped)) => {
                panic!("live event channel lagged by {skipped}");
            }
        }
    }
    items
}

fn assert_live_attempt_ids(items: &[ActivityItemRecord], attempt_1_id: &str, attempt_2_id: &str) {
    let has_attempt_1 = items.iter().any(|item| {
        item.item_id != MESSAGE_1_ID
            && item.item_id != MESSAGE_STEER_ID
            && item.attempt_id.as_deref() == Some(attempt_1_id)
    });
    let has_attempt_2 = items.iter().any(|item| {
        item.item_id != MESSAGE_1_ID
            && item.item_id != MESSAGE_STEER_ID
            && item.attempt_id.as_deref() == Some(attempt_2_id)
    });
    assert!(has_attempt_1, "missing live item for attempt 1");
    assert!(has_attempt_2, "missing live item for attempt 2");
    for message_id in [MESSAGE_1_ID, MESSAGE_STEER_ID] {
        let matched: Vec<&ActivityItemRecord> = items
            .iter()
            .filter(|item| item.item_id == message_id)
            .collect();
        assert!(!matched.is_empty(), "missing live item for {message_id}");
        assert!(matched.iter().all(|item| item.attempt_id.is_none()));
    }
}

async fn assert_duplicate_steer_rejected(
    handle: &CommandHandle,
    command_id: &str,
    message_id: &str,
    text: &str,
) {
    let reply = tokio::time::timeout(
        common::WAIT_TIMEOUT,
        handle.send_message(
            command_id,
            THREAD_ID,
            message_id,
            text,
            DeliveryChoice::Automatic,
        ),
    )
    .await
    .expect("duplicate send timeout")
    .expect("duplicate send result");
    match reply.outcome {
        RunCommandOutcome::Rejected { rejection, .. } => {
            assert_eq!(rejection.tag, CONFLICT_TAG);
        }
        other => panic!("expected conflict rejection, got {other:?}"),
    }
}

fn snapshot_keys(projection: &ThreadProjection) -> SavedProjection {
    let mut item_keys: Vec<(String, Option<String>, String, u64)> = projection
        .items
        .iter()
        .map(|item| {
            (
                item.item_id.clone(),
                item.attempt_id.clone(),
                item.status.clone(),
                item.ordinal,
            )
        })
        .collect();
    item_keys.sort_by_key(|(_, _, _, ordinal)| *ordinal);
    SavedProjection {
        runs: projection.runs.clone(),
        attempts: projection.attempts.clone(),
        capability_report: projection.capability_report.clone(),
        item_keys,
    }
}

fn restart_command_system(home: &common::TempHome) -> CommandSystem {
    let identity = load_or_create_environment_identity(&home.path).expect("identity");
    let store = Store::open(state_home::database_path(&home.path)).expect("reopen store");
    CommandSystem::start_with_follow_up(store, identity, FollowUpConfig::default())
        .expect("restart command system")
}

async fn assert_restarted_projection_matches(restarted: &CommandSystem, before: &SavedProjection) {
    let after = tokio::time::timeout(
        common::WAIT_TIMEOUT,
        thread_projection(&restarted.store_handle(), THREAD_ID),
    )
    .await
    .expect("restarted projection timeout")
    .expect("restarted projection result")
    .expect("restarted projection");
    let after_keys = snapshot_keys(&after);
    assert_eq!(after_keys.runs, before.runs);
    assert_eq!(after_keys.attempts, before.attempts);
    assert_eq!(after_keys.capability_report, before.capability_report);
    assert_eq!(after_keys.item_keys, before.item_keys);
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
