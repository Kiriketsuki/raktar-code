use std::collections::BTreeSet;

use crate::run_actions::turn_start_action_id;
use crate::run_state::{RunBuilder, require_ids};
use crate::run_types::*;
use crate::thread::{ACTIVITY_ITEM_CHANGED_EVENT, cancel_run_and_attempt};
use crate::{CoreError, DecisionState};
use raktar_messages::{
    ActivityItemChanged, ActivityItemRecord, FromValue, MessageError, QueuedMessage, RunRecord,
    ToValue, Value, record_field,
};

const NOTICE_TEXT_FIELD: &str = "text";
const NOTICE_CREATED_AT_FIELD: &str = "created_at";
const NOTICE_MARK_FIELD: &str = "mark";
const NOTICE_ITEM_SUFFIX: &str = ":restart-notice";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartupRecovery {
    pub command_id: String,
    pub event_id: String,
    pub occurred_at: String,
    /// Runs with a begun start action are cleared by the turn start recovery.
    pub begun_start_run_ids: Vec<String>,
    /// The user message of each starting run that goes back to the queue.
    /// A starting run with no message ends cancelled with the restart notice.
    pub queued_messages: Vec<QueuedMessage>,
    /// Open items of the runs in flight. 04 B127 and 11 B16 end them cancelled.
    pub open_items: Vec<ActivityItemRecord>,
}

/// Recover the runs in flight when the server starts. Spec 04 B34 to B37.
pub fn decide_startup_recovery(
    state: &DecisionState,
    input: &StartupRecovery,
) -> Result<RunDecision, CoreError> {
    require_ids(&[&input.command_id])?;
    let mut builder = RunBuilder::new(
        state,
        &input.command_id,
        &input.event_id,
        &input.occurred_at,
    );
    let begun: BTreeSet<&str> = input
        .begun_start_run_ids
        .iter()
        .map(String::as_str)
        .collect();
    let thread_ids: Vec<String> = state
        .threads()
        .map(|thread| thread.thread_id.clone())
        .collect();
    for thread_id in thread_ids {
        recover_thread(&mut builder, &thread_id, input, &begun)?;
    }
    builder.finish(RunReply::ServerRecovered)
}

fn recover_thread(
    builder: &mut RunBuilder<'_>,
    thread_id: &str,
    input: &StartupRecovery,
    begun: &BTreeSet<&str>,
) -> Result<(), CoreError> {
    let runs: Vec<RunRecord> = builder
        .state
        .thread_runs(thread_id)
        .into_iter()
        .cloned()
        .collect();
    for run in runs {
        match run.status.as_str() {
            THREAD_STATUS_STARTING if run.started_at.is_some() => {
                cancel_in_flight(builder, thread_id, &run, &input.open_items)?;
            }
            THREAD_STATUS_STARTING if !begun.contains(run.run_id.as_str()) => {
                requeue_starting(builder, thread_id, &run, input)?;
            }
            THREAD_STATUS_STARTING => {}
            THREAD_STATUS_PREPARING | THREAD_STATUS_RUNNING => {
                cancel_in_flight(builder, thread_id, &run, &input.open_items)?;
            }
            THREAD_STATUS_QUEUED => hold_queued(builder, thread_id, &run)?,
            _ => {}
        }
    }
    expire_requests(builder, thread_id)
}

fn requeue_starting(
    builder: &mut RunBuilder<'_>,
    thread_id: &str,
    run: &RunRecord,
    input: &StartupRecovery,
) -> Result<(), CoreError> {
    let Some(message) = input
        .queued_messages
        .iter()
        .find(|message| message.message_id == run.user_message_id)
        .cloned()
    else {
        return cancel_in_flight(builder, thread_id, run, &input.open_items);
    };
    let attempt_id = run
        .current_attempt
        .clone()
        .ok_or(CoreError::Run(RunError::AttemptNotFound))?;
    let mut updated = run.clone();
    updated.status = THREAD_STATUS_QUEUED.to_string();
    updated.on_hold = true;
    updated.queued_message = Some(message);
    builder.emit(
        RUN_UPDATED_EVENT,
        thread_id,
        Some(&run.run_id),
        updated.to_value(),
    )?;
    builder
        .cancelled_action_ids
        .push(turn_start_action_id(&attempt_id, run.ordinal));
    Ok(())
}

fn cancel_in_flight(
    builder: &mut RunBuilder<'_>,
    thread_id: &str,
    run: &RunRecord,
    open_items: &[ActivityItemRecord],
) -> Result<(), CoreError> {
    cancel_run_and_attempt(builder, thread_id, run, true)?;
    cancel_open_items(builder, thread_id, run, open_items)?;
    let ordinal = builder.state.next_item_ordinal(&run.run_id)?;
    let item = restart_notice_item(thread_id, &run.run_id, ordinal, &builder.occurred_at);
    builder.emit(
        ACTIVITY_ITEM_CHANGED_EVENT,
        thread_id,
        Some(&run.run_id),
        ActivityItemChanged {
            item,
            continues_from: None,
        }
        .to_value(),
    )
}

pub(crate) fn cancel_open_items(
    builder: &mut RunBuilder<'_>,
    thread_id: &str,
    run: &RunRecord,
    open_items: &[ActivityItemRecord],
) -> Result<(), CoreError> {
    for item in open_items {
        if item.run_id.as_deref() != Some(run.run_id.as_str())
            || item.item_type == ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST
            || !is_open_item_status(&item.status)
        {
            continue;
        }
        let mut updated = item.clone();
        updated.status = ACTIVITY_ITEM_STATUS_CANCELLED.to_string();
        updated.updated_at = builder.occurred_at.clone();
        builder.emit(
            ACTIVITY_ITEM_CHANGED_EVENT,
            thread_id,
            Some(&run.run_id),
            ActivityItemChanged {
                item: updated,
                continues_from: None,
            }
            .to_value(),
        )?;
    }
    Ok(())
}

pub fn is_open_item_status(status: &str) -> bool {
    matches!(
        status,
        ACTIVITY_ITEM_STATUS_PENDING | ACTIVITY_ITEM_STATUS_RUNNING | ACTIVITY_ITEM_STATUS_WAITING
    )
}

fn hold_queued(
    builder: &mut RunBuilder<'_>,
    thread_id: &str,
    run: &RunRecord,
) -> Result<(), CoreError> {
    if run.on_hold && !run.steer_when_running {
        return Ok(());
    }
    let mut updated = run.clone();
    updated.on_hold = true;
    updated.steer_when_running = false;
    builder.emit(
        RUN_UPDATED_EVENT,
        thread_id,
        Some(&run.run_id),
        updated.to_value(),
    )
}

fn expire_requests(builder: &mut RunBuilder<'_>, thread_id: &str) -> Result<(), CoreError> {
    let pending = builder.state.pending_request_ids(thread_id);
    for request_id in pending {
        crate::approval::end_pending_request(
            builder,
            thread_id,
            &request_id,
            crate::ApprovalRequestEndReason::StartAfterCrash,
            None,
        )?;
    }
    Ok(())
}

pub fn recovery_notice_item_id(run_id: &str) -> String {
    crate::run_activity::stored_activity_item_id(&format!("{run_id}{NOTICE_ITEM_SUFFIX}"))
}

fn restart_notice_item(
    thread_id: &str,
    run_id: &str,
    ordinal: u64,
    occurred_at: &str,
) -> ActivityItemRecord {
    let body = Value::Record(vec![
        (
            NOTICE_TEXT_FIELD.to_string(),
            Value::Text(RESTART_NOTICE_TEXT.to_string()),
        ),
        (
            NOTICE_MARK_FIELD.to_string(),
            Value::Text(NOTICE_MARK_WARNING.to_string()),
        ),
        (
            NOTICE_CREATED_AT_FIELD.to_string(),
            Value::Text(occurred_at.to_string()),
        ),
    ]);
    ActivityItemRecord {
        item_id: recovery_notice_item_id(run_id),
        thread_id: thread_id.to_string(),
        run_id: Some(run_id.to_string()),
        attempt_id: None,
        ordinal,
        item_type: ACTIVITY_ITEM_TYPE_NOTICE.to_string(),
        status: ACTIVITY_ITEM_STATUS_COMPLETED.to_string(),
        body,
        updated_at: occurred_at.to_string(),
    }
}

pub fn queued_message_from_item(
    item: &ActivityItemRecord,
    thread_id: &str,
    run_id: &str,
) -> Result<QueuedMessage, CoreError> {
    if item.thread_id != thread_id || item.run_id.as_deref() != Some(run_id) {
        return Err(CoreError::Run(RunError::MessageNotFound));
    }
    Ok(QueuedMessage {
        message_id: item.item_id.clone(),
        maker: item_text_field(&item.body, "maker")?,
        text: item_text_field(&item.body, "text")?,
        created_at: item_text_field(&item.body, "created_at")?,
    })
}

fn item_text_field(body: &Value, name: &str) -> Result<String, CoreError> {
    let field =
        record_field(body, name).map_err(|error| CoreError::Message(MessageError::Value(error)))?;
    String::from_value(field.clone())
        .map_err(|error| CoreError::Message(MessageError::Value(error)))
}
