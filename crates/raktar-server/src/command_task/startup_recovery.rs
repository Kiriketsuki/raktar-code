use std::collections::BTreeSet;

use raktar_core::{
    ACTIVITY_ITEM_RECORD_KIND, ACTIVITY_ITEM_STATUS_PENDING, ACTIVITY_ITEM_STATUS_RUNNING,
    ACTIVITY_ITEM_STATUS_WAITING, ActionQueue, DecisionState, PROCESS_ENDED_REASON, QueuedAction,
    RunDecision, START_TURN_ACTION_KIND, StartupRecovery, THREAD_STATUS_PREPARING,
    THREAD_STATUS_RUNNING, THREAD_STATUS_STARTING, THREAD_STREAM_PREFIX, approval_request_row_id,
    cancel_action, decide_startup_recovery, decode_start_turn_ids, queued_message_from_item,
    read_activity_item_record, record_request_row,
};
use raktar_messages::{ActionStatus, ActivityItemRecord, Event, QueuedMessage, RunRecord};
use raktar_store::{CommandStatus, CommitRequest, Store, TargetKind};

use super::action_records::records_from_requests;
use super::commit::{apply_events, convert_read_model_change, encode_event};
use super::types::CommandSystemError;
use crate::follow_up_task::{FollowUpConfig, encode_action};
use crate::thread_parts::THREAD_ROW_READ_BATCH;
use crate::timestamp::ServerTime;

const RECOVERY_COMMAND_NAME: &str = "run.recovery";
const ENVIRONMENT_STREAM_FALLBACK: &str = "environment";

pub(super) fn recover_at_startup(
    store: &mut Store,
    state: DecisionState,
    queue: ActionQueue,
    begun_starts: &[QueuedAction],
    config: &FollowUpConfig,
) -> Result<(DecisionState, ActionQueue), CommandSystemError> {
    let time = config.clock.now().map_err(CommandSystemError::Clock)?;
    let state = attach_request_rows(store, state)?;
    let begun = begun_run_ids(begun_starts);
    let queued_messages = collect_queued_messages(store, &state, &begun);
    let open_items = collect_open_items(store, &state)?;
    let input = StartupRecovery {
        command_id: uuid::Uuid::new_v4().to_string(),
        event_id: uuid::Uuid::new_v4().to_string(),
        occurred_at: time.timestamp.clone(),
        begun_start_run_ids: begun.into_iter().collect(),
        queued_messages,
        open_items,
    };
    let decision = decide_startup_recovery(&state, &input).map_err(CommandSystemError::Recovery)?;
    let state = commit_recovery(store, state, &decision, &time)?;
    let queue = cancel_startup_starts(store, queue, &decision, &time)?;
    Ok((state, queue))
}

fn attach_request_rows(
    store: &Store,
    mut state: DecisionState,
) -> Result<DecisionState, CommandSystemError> {
    for thread_id in state.pending_approval_threads() {
        for request_id in state.pending_request_ids(&thread_id) {
            let row_id = approval_request_row_id(&request_id);
            let Some(text) = store
                .read_model_row(ACTIVITY_ITEM_RECORD_KIND, &row_id)
                .map_err(CommandSystemError::Store)?
            else {
                continue;
            };
            let item = read_activity_item_record(&text).map_err(CommandSystemError::Recovery)?;
            record_request_row(&mut state, &item);
        }
    }
    Ok(state)
}

fn begun_run_ids(begun_starts: &[QueuedAction]) -> BTreeSet<String> {
    let mut ids = BTreeSet::new();
    for action in begun_starts {
        if let Ok(ids_for_action) = decode_start_turn_ids(&action.request_body) {
            ids.insert(ids_for_action.run_id);
        }
    }
    ids
}

fn collect_queued_messages(
    store: &Store,
    state: &DecisionState,
    begun: &BTreeSet<String>,
) -> Vec<QueuedMessage> {
    let mut messages = Vec::new();
    for thread in state.threads() {
        for run in state.thread_runs(&thread.thread_id) {
            if run.status != THREAD_STATUS_STARTING || begun.contains(&run.run_id) {
                continue;
            }
            match read_queued_message(store, &thread.thread_id, run) {
                Ok(message) => messages.push(message),
                Err(reason) => log_starting_run_without_message(&run.run_id, reason.as_str()),
            }
        }
    }
    messages
}

enum StartMessageFailure {
    Missing,
    Unreadable,
    Store,
}

impl StartMessageFailure {
    fn as_str(&self) -> &'static str {
        match self {
            Self::Missing => "message-row-missing",
            Self::Unreadable => "message-row-unreadable",
            Self::Store => "store-read-failed",
        }
    }
}

fn read_queued_message(
    store: &Store,
    thread_id: &str,
    run: &RunRecord,
) -> Result<QueuedMessage, StartMessageFailure> {
    let record_text = store
        .read_model_row(ACTIVITY_ITEM_RECORD_KIND, &run.user_message_id)
        .map_err(|_| StartMessageFailure::Store)?
        .ok_or(StartMessageFailure::Missing)?;
    let item =
        read_activity_item_record(&record_text).map_err(|_| StartMessageFailure::Unreadable)?;
    queued_message_from_item(&item, thread_id, &run.run_id)
        .map_err(|_| StartMessageFailure::Unreadable)
}

fn log_starting_run_without_message(run_id: &str, reason: &'static str) {
    tracing::warn!(
        component = crate::logging::COMPONENT,
        event = "startup_start_run_without_message",
        run_id = run_id,
        reason = reason,
        message = "a starting run has no readable user message and ends cancelled"
    );
}

fn collect_open_items(
    store: &Store,
    state: &DecisionState,
) -> Result<Vec<ActivityItemRecord>, CommandSystemError> {
    let mut items = Vec::new();
    for thread in state.threads() {
        if !thread_has_in_flight_run(state, &thread.thread_id) {
            continue;
        }
        read_thread_open_items(store, &thread.thread_id, &mut items)?;
    }
    Ok(items)
}

fn thread_has_in_flight_run(state: &DecisionState, thread_id: &str) -> bool {
    state.thread_runs(thread_id).iter().any(|run| {
        matches!(
            run.status.as_str(),
            THREAD_STATUS_PREPARING | THREAD_STATUS_RUNNING | THREAD_STATUS_STARTING
        )
    })
}

fn read_thread_open_items(
    store: &Store,
    thread_id: &str,
    items: &mut Vec<ActivityItemRecord>,
) -> Result<(), CommandSystemError> {
    let batch = THREAD_ROW_READ_BATCH;
    let batch_len = usize::try_from(batch).unwrap_or(usize::MAX);
    let mut below_place: Option<i64> = None;
    loop {
        let snapshot = store
            .read_model_thread_rows_snapshot(
                ACTIVITY_ITEM_RECORD_KIND,
                thread_id,
                below_place,
                batch,
            )
            .map_err(CommandSystemError::Store)?;
        let row_count = snapshot.rows.len();
        let mut last_place = None;
        for row in snapshot.rows {
            last_place = row.place;
            match read_activity_item_record(&row.record_text) {
                Ok(item) if is_open_item_status(&item.status) => items.push(item),
                Ok(_) => {}
                Err(_) => log_open_item_unreadable(),
            }
        }
        if row_count < batch_len {
            break;
        }
        let Some(place) = last_place else {
            break;
        };
        below_place = Some(place);
    }
    Ok(())
}

fn is_open_item_status(status: &str) -> bool {
    matches!(
        status,
        ACTIVITY_ITEM_STATUS_PENDING | ACTIVITY_ITEM_STATUS_RUNNING | ACTIVITY_ITEM_STATUS_WAITING
    )
}

fn log_open_item_unreadable() {
    tracing::warn!(
        component = crate::logging::COMPONENT,
        event = "startup_open_item_unreadable",
        message = "an activity item row could not be read at server start"
    );
}

fn commit_recovery(
    store: &mut Store,
    state: DecisionState,
    decision: &RunDecision,
    time: &ServerTime,
) -> Result<DecisionState, CommandSystemError> {
    let Some(first_event) = decision.events.first() else {
        return Ok(state);
    };
    let commit = build_recovery_commit(decision, first_event, time)?;
    store.commit(commit).map_err(CommandSystemError::Store)?;
    apply_events(state, &decision.events).map_err(CommandSystemError::Replay)
}

fn build_recovery_commit(
    decision: &RunDecision,
    first_event: &Event,
    time: &ServerTime,
) -> Result<CommitRequest, CommandSystemError> {
    let mut events = Vec::with_capacity(decision.events.len());
    for event in &decision.events {
        events.push(encode_event(event, time.unix_seconds).map_err(CommandSystemError::Command)?);
    }
    let read_model_changes = decision
        .read_model_changes
        .iter()
        .map(convert_read_model_change)
        .collect::<Result<Vec<_>, _>>()
        .map_err(CommandSystemError::Command)?;
    let queued_actions = records_from_requests(&decision.queued_actions, time.unix_millis)
        .map_err(CommandSystemError::Command)?;
    Ok(CommitRequest {
        command_id: decision_command_id(first_event),
        target_kind: TargetKind::Thread,
        target: event_thread_id(first_event),
        target_stream: first_event.stream.clone(),
        command_name: RECOVERY_COMMAND_NAME.to_string(),
        accepted_at: time.unix_seconds,
        status: CommandStatus::Accepted,
        error: None,
        reply_text: None,
        events,
        read_model_changes,
        queued_actions,
    })
}

fn decision_command_id(event: &Event) -> String {
    event
        .command_id
        .clone()
        .unwrap_or_else(|| RECOVERY_COMMAND_NAME.to_string())
}

fn event_thread_id(event: &Event) -> String {
    event
        .stream
        .strip_prefix(THREAD_STREAM_PREFIX)
        .unwrap_or(ENVIRONMENT_STREAM_FALLBACK)
        .to_string()
}

fn cancel_startup_starts(
    store: &mut Store,
    mut queue: ActionQueue,
    decision: &RunDecision,
    time: &ServerTime,
) -> Result<ActionQueue, CommandSystemError> {
    let mut ids = decision.cancelled_action_ids.clone();
    for action in queue.actions() {
        if action.kind == START_TURN_ACTION_KIND
            && action.status == ActionStatus::Pending
            && !ids.iter().any(|id| id == &action.action_id)
        {
            ids.push(action.action_id.clone());
        }
    }
    for action_id in ids {
        queue = cancel_one_start(store, queue, &action_id, time)?;
    }
    Ok(queue)
}

fn cancel_one_start(
    store: &mut Store,
    queue: ActionQueue,
    action_id: &str,
    time: &ServerTime,
) -> Result<ActionQueue, CommandSystemError> {
    let (next, result) = cancel_action(queue, action_id, PROCESS_ENDED_REASON, time.unix_millis);
    if result.is_err() {
        log_cancel_skipped(action_id);
        return Ok(next);
    }
    if let Some(action) = next.action(action_id) {
        let row = encode_action(action).map_err(CommandSystemError::FollowUp)?;
        store.save_action(&row).map_err(CommandSystemError::Store)?;
    }
    Ok(next)
}

fn log_cancel_skipped(action_id: &str) {
    tracing::debug!(
        component = crate::logging::COMPONENT,
        event = "startup_start_cancel_skipped",
        action_id = action_id,
        message = "a stale turn start action could not be cancelled"
    );
}
