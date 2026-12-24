use crate::run_activity::stored_activity_item_id;
use crate::run_state::record_stream_position;
use crate::run_types::{
    ACTIVITY_ITEM_RECORD_KIND, ACTIVITY_ITEM_STATUS_COMPLETED, ACTIVITY_ITEM_TYPE_NOTICE,
    NOTICE_MARK_WARNING, RUN_ORDINAL_STRIDE,
};
use crate::text::{id_within_limit, trim_white_space};
use crate::thread::{
    ACTIVITY_ITEM_CHANGED_EVENT, THREAD_CONVERSATION_EVENT, THREAD_CONVERSATION_RECORD_KIND,
    thread_stream,
};
use crate::{CoreError, DecisionState, RunError, ThreadError};
use raktar_messages::{
    ActivityItemChanged, ActivityItemRecord, Event, FromValue, MessageError, ReadModelChange,
    ThreadConversationRecord, ToValue, Value, to_text,
};

const NOTICE_TEXT_FIELD: &str = "text";
const NOTICE_CREATED_AT_FIELD: &str = "created_at";
const NOTICE_MARK_FIELD: &str = "mark";
const NOTICE_ITEM_SUFFIX: &str = ":conversation-notice";

/// Spec 05 B208 and the Owner update: the agent lost the earlier conversation.
pub const CONVERSATION_LOST_NOTICE_TEXT: &str =
    "The agent could not open the earlier conversation and does not know the messages above.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordThreadConversation {
    pub command_id: String,
    pub event_id: String,
    pub occurred_at: String,
    pub thread_id: String,
    pub run_id: String,
    pub native_conversation_id: String,
    pub replace_existing: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadConversationDecision {
    pub events: Vec<Event>,
    pub read_model_changes: Vec<ReadModelChange>,
}

/// Record the native conversation id of one thread and, when it replaced an
/// earlier conversation, the notice at the start of the run.
pub fn decide_record_thread_conversation(
    state: &DecisionState,
    input: &RecordThreadConversation,
) -> Result<ThreadConversationDecision, CoreError> {
    validate_input(input)?;
    let thread_id = trim_white_space(&input.thread_id).to_string();
    let run_id = trim_white_space(&input.run_id).to_string();
    require_active_thread(state, &thread_id)?;
    require_run_in_thread(state, &thread_id, &run_id)?;
    let record = ThreadConversationRecord {
        thread_id: thread_id.clone(),
        native_conversation_id: input.native_conversation_id.clone(),
    };
    let mut events = Vec::new();
    let mut changes = Vec::new();
    let event = conversation_event(state, input, &record)?;
    let working = record_stream_position(state.clone(), &event)?;
    events.push(event);
    changes.push(conversation_record_change(input, &record)?);
    if input.replace_existing {
        let (event, change) = lost_notice(&working, input, &thread_id, &run_id)?;
        events.push(event);
        changes.push(change);
    }
    Ok(ThreadConversationDecision {
        events,
        read_model_changes: changes,
    })
}

fn validate_input(input: &RecordThreadConversation) -> Result<(), CoreError> {
    for id in [
        &input.command_id,
        &input.event_id,
        &input.thread_id,
        &input.run_id,
    ] {
        if trim_white_space(id).is_empty() || !id_within_limit(id) {
            return Err(CoreError::Thread(ThreadError::InvalidId));
        }
    }
    if input.native_conversation_id.is_empty() {
        return Err(CoreError::Thread(ThreadError::MalformedEventPayload));
    }
    Ok(())
}

fn require_active_thread(state: &DecisionState, thread_id: &str) -> Result<(), CoreError> {
    let thread = state
        .thread(thread_id)
        .ok_or(CoreError::Thread(ThreadError::ThreadNotFound))?;
    if thread.deleted_at.is_some() {
        return Err(CoreError::Thread(ThreadError::ThreadNotFound));
    }
    Ok(())
}

fn require_run_in_thread(
    state: &DecisionState,
    thread_id: &str,
    run_id: &str,
) -> Result<(), CoreError> {
    let run = state
        .run(run_id)
        .ok_or(CoreError::Run(RunError::RunNotFound))?;
    if run.thread_id != thread_id {
        return Err(CoreError::Run(RunError::MalformedStartAction));
    }
    Ok(())
}

fn conversation_event(
    state: &DecisionState,
    input: &RecordThreadConversation,
    record: &ThreadConversationRecord,
) -> Result<Event, CoreError> {
    let stream_position = state.next_thread_stream_position(&input.thread_id)?;
    Ok(Event {
        event_sequence: 0,
        event_id: input.event_id.clone(),
        command_id: Some(input.command_id.clone()),
        stream: thread_stream(&input.thread_id),
        stream_position,
        event_type: THREAD_CONVERSATION_EVENT.to_string(),
        occurred_at: input.occurred_at.clone(),
        run_id: None,
        turn_step_id: None,
        payload: record.to_value(),
    })
}

fn conversation_record_change(
    input: &RecordThreadConversation,
    record: &ThreadConversationRecord,
) -> Result<ReadModelChange, CoreError> {
    let record_text =
        to_text(record).map_err(|error| CoreError::Message(MessageError::Write(error)))?;
    Ok(ReadModelChange::Put {
        kind: THREAD_CONVERSATION_RECORD_KIND.to_string(),
        key: input.thread_id.clone(),
        record_text,
        thread_id: None,
        place: None,
    })
}

fn lost_notice(
    state: &DecisionState,
    input: &RecordThreadConversation,
    thread_id: &str,
    run_id: &str,
) -> Result<(Event, ReadModelChange), CoreError> {
    let run = state
        .run(run_id)
        .ok_or(CoreError::Run(RunError::RunNotFound))?;
    let ordinal = run
        .ordinal
        .checked_mul(RUN_ORDINAL_STRIDE)
        .ok_or(CoreError::Run(RunError::OrdinalOverflow))?;
    let item = lost_notice_item(thread_id, run_id, ordinal, &input.occurred_at);
    let stream_position = state.next_thread_stream_position(thread_id)?;
    let event = Event {
        event_sequence: 0,
        event_id: format!("{}:notice", input.event_id),
        command_id: Some(input.command_id.clone()),
        stream: thread_stream(thread_id),
        stream_position,
        event_type: ACTIVITY_ITEM_CHANGED_EVENT.to_string(),
        occurred_at: input.occurred_at.clone(),
        run_id: Some(run_id.to_string()),
        turn_step_id: None,
        payload: ActivityItemChanged {
            item: item.clone(),
            continues_from: None,
        }
        .to_value(),
    };
    let record_text =
        to_text(&item).map_err(|error| CoreError::Message(MessageError::Write(error)))?;
    let change = ReadModelChange::Put {
        kind: ACTIVITY_ITEM_RECORD_KIND.to_string(),
        key: item.item_id,
        record_text,
        thread_id: Some(thread_id.to_string()),
        place: Some(ordinal),
    };
    Ok((event, change))
}

fn lost_notice_item(
    thread_id: &str,
    run_id: &str,
    ordinal: u64,
    occurred_at: &str,
) -> ActivityItemRecord {
    let body = Value::Record(vec![
        (
            NOTICE_TEXT_FIELD.to_string(),
            Value::Text(CONVERSATION_LOST_NOTICE_TEXT.to_string()),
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
    let item_id = stored_activity_item_id(&format!("{run_id}{NOTICE_ITEM_SUFFIX}"));
    ActivityItemRecord {
        item_id,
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

pub(crate) fn apply_thread_conversation_event(
    state: DecisionState,
    event: &Event,
) -> Result<DecisionState, CoreError> {
    let record = ThreadConversationRecord::from_value(event.payload.clone())
        .map_err(|error| CoreError::Message(MessageError::Value(error)))?;
    if event.stream != thread_stream(&record.thread_id) {
        return Err(CoreError::Thread(ThreadError::MalformedEventPayload));
    }
    record_stream_position(state, event)
}
