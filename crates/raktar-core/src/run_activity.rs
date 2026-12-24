use crate::run_state::{RunBuilder, require_ids};
use crate::run_types::*;
use crate::text::{ID_MAX_LENGTH, cut_utf16, text_step, trim_white_space, utf16_length};
use crate::thread::ACTIVITY_ITEM_CHANGED_EVENT;
use crate::{CoreError, DecisionState};
use raktar_messages::{
    ActivityItemChanged, ActivityItemRecord, FailureItem, ToValue, Value, record_field,
};

const STORED_ITEM_ID_PREFIX_LENGTH: usize = 160;
const STORED_ITEM_ID_HASH_LENGTH: usize = 32;
const FNV_OFFSET_BASIS_128: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
const FNV_PRIME_128: u128 = 0x0000_0000_0100_0000_0000_0000_0000_013b;

/// One provider activity item change that the server sends to the core.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivityItemUpdate {
    pub command_id: String,
    pub event_id: String,
    pub occurred_at: String,
    pub thread_id: String,
    pub run_id: String,
    pub attempt_id: Option<String>,
    pub item_id: String,
    pub item_type: String,
    pub status: String,
    pub body: Value,
    pub previous: Option<ActivityItemRecord>,
}

pub fn decide_activity_item_changed(
    state: &DecisionState,
    input: &ActivityItemUpdate,
) -> Result<RunDecision, CoreError> {
    require_ids(&[&input.command_id, &input.thread_id, &input.run_id])?;
    validate_content(input)?;
    let thread_id = trim_white_space(&input.thread_id).to_string();
    let run_id = trim_white_space(&input.run_id).to_string();
    validate_run_thread(state, &thread_id, &run_id, input.attempt_id.as_deref())?;
    let item_id = stored_activity_item_id(&input.item_id);
    let (ordinal, record_run_id) = match &input.previous {
        Some(previous) => previous_place(previous, &thread_id, &run_id, &item_id)?,
        None => (state.next_item_ordinal(&run_id)?, run_id.clone()),
    };
    let item = build_item(input, &item_id, &thread_id, ordinal, record_run_id);
    let continues = continues_from(input.previous.as_ref(), &item);
    let payload = ActivityItemChanged {
        item,
        continues_from: continues,
    };
    let mut builder = RunBuilder::new(
        state,
        &input.command_id,
        &input.event_id,
        &input.occurred_at,
    );
    builder.emit(
        ACTIVITY_ITEM_CHANGED_EVENT,
        &thread_id,
        Some(&run_id),
        payload.to_value(),
    )?;
    builder.finish(RunReply::ActivityItemChanged { item_id })
}

fn validate_run_thread(
    state: &DecisionState,
    thread_id: &str,
    run_id: &str,
    attempt_id: Option<&str>,
) -> Result<(), CoreError> {
    let thread = state
        .thread(thread_id)
        .ok_or(CoreError::Thread(crate::ThreadError::ThreadNotFound))?;
    if thread.deleted_at.is_some() {
        return Err(CoreError::Thread(crate::ThreadError::ThreadNotFound));
    }
    let run = state
        .run(run_id)
        .ok_or(CoreError::Run(RunError::RunNotFound))?;
    if run.thread_id != thread_id {
        return Err(malformed());
    }
    if let Some(attempt_id) = attempt_id
        && run.current_attempt.as_deref() != Some(attempt_id)
    {
        return Err(CoreError::Run(RunError::AttemptNotActive));
    }
    Ok(())
}

fn build_item(
    input: &ActivityItemUpdate,
    item_id: &str,
    thread_id: &str,
    ordinal: u64,
    record_run_id: String,
) -> ActivityItemRecord {
    let attempt_id = input
        .previous
        .as_ref()
        .and_then(|previous| previous.attempt_id.clone())
        .or_else(|| input.attempt_id.clone());
    ActivityItemRecord {
        item_id: item_id.to_string(),
        thread_id: thread_id.to_string(),
        run_id: Some(record_run_id),
        attempt_id,
        ordinal,
        item_type: input.item_type.clone(),
        status: input.status.clone(),
        body: input.body.clone(),
        updated_at: input.occurred_at.clone(),
    }
}

fn validate_content(input: &ActivityItemUpdate) -> Result<(), CoreError> {
    let item_id = trim_white_space(&input.item_id);
    if item_id.is_empty() {
        return Err(malformed());
    }
    if trim_white_space(&input.item_type).is_empty() || trim_white_space(&input.status).is_empty() {
        return Err(malformed());
    }
    Ok(())
}

fn previous_place(
    previous: &ActivityItemRecord,
    thread_id: &str,
    run_id: &str,
    item_id: &str,
) -> Result<(u64, String), CoreError> {
    if previous.thread_id != thread_id || previous.item_id != item_id {
        return Err(malformed());
    }
    if previous
        .run_id
        .as_deref()
        .is_some_and(|old_run| old_run != run_id)
    {
        return Err(malformed());
    }
    Ok((
        previous.ordinal,
        previous
            .run_id
            .clone()
            .unwrap_or_else(|| run_id.to_string()),
    ))
}

fn continues_from(previous: Option<&ActivityItemRecord>, next: &ActivityItemRecord) -> Option<u64> {
    let old = previous?;
    if old.thread_id != next.thread_id
        || old.run_id != next.run_id
        || old.attempt_id != next.attempt_id
        || old.ordinal != next.ordinal
        || old.item_type != next.item_type
    {
        return None;
    }
    if old.status != ACTIVITY_ITEM_STATUS_RUNNING {
        return None;
    }
    if old.item_type != ACTIVITY_ITEM_TYPE_MESSAGE && old.item_type != ACTIVITY_ITEM_TYPE_REASONING
    {
        return None;
    }
    let completed = next.status == ACTIVITY_ITEM_STATUS_COMPLETED;
    if !completed && next.status != ACTIVITY_ITEM_STATUS_RUNNING {
        return None;
    }
    let old_text = body_text(&old.body)?;
    let new_text = body_text(&next.body)?;
    let offset = text_step(old_text, new_text)?;
    if !completed && new_text.len() == old_text.len() {
        return None;
    }
    if body_without_text(&old.body)? != body_without_text(&next.body)? {
        return None;
    }
    Some(offset)
}

fn body_text(body: &Value) -> Option<&str> {
    match record_field(body, "text") {
        Ok(Value::Text(text)) => Some(text.as_str()),
        _ => None,
    }
}

fn body_without_text(body: &Value) -> Option<Value> {
    let Value::Record(fields) = body else {
        return None;
    };
    let mut found = false;
    let mut replaced = Vec::with_capacity(fields.len());
    for (name, value) in fields {
        if name == "text" {
            found = true;
            replaced.push((name.clone(), Value::Text(String::new())));
        } else {
            replaced.push((name.clone(), value.clone()));
        }
    }
    found.then_some(Value::Record(replaced))
}

pub(crate) fn failure_body(error: &FailureItem, created_at: &str) -> Value {
    let mut fields = vec![
        ("tag".to_string(), Value::Text(error.tag.clone())),
        ("message".to_string(), Value::Text(error.message.clone())),
        (
            "created_at".to_string(),
            Value::Text(created_at.to_string()),
        ),
    ];
    if let Some(code) = &error.code {
        fields.push(("code".to_string(), Value::Text(code.clone())));
    }
    Value::Record(fields)
}

pub(crate) fn failed_start_item(
    attempt_id: &str,
    thread_id: &str,
    run_id: &str,
    ordinal: u64,
    occurred_at: &str,
    error: &FailureItem,
) -> ActivityItemRecord {
    ActivityItemRecord {
        item_id: format!("{attempt_id}-error"),
        thread_id: thread_id.to_string(),
        run_id: Some(run_id.to_string()),
        attempt_id: Some(attempt_id.to_string()),
        ordinal,
        item_type: ACTIVITY_ITEM_TYPE_ERROR.to_string(),
        status: ACTIVITY_ITEM_STATUS_FAILED.to_string(),
        body: failure_body(error, occurred_at),
        updated_at: occurred_at.to_string(),
    }
}

fn malformed() -> CoreError {
    CoreError::Run(RunError::MalformedStartAction)
}

pub fn stored_activity_item_id(item_id: &str) -> String {
    if utf16_length(item_id) <= ID_MAX_LENGTH {
        return item_id.to_string();
    }
    let prefix = cut_utf16(item_id, STORED_ITEM_ID_PREFIX_LENGTH);
    let hash = item_id_hash(item_id);
    format!("{prefix}:{hash}")
}

fn item_id_hash(item_id: &str) -> String {
    let mut hash = FNV_OFFSET_BASIS_128;
    for byte in item_id.as_bytes() {
        hash ^= u128::from(*byte);
        hash = hash.wrapping_mul(FNV_PRIME_128);
    }
    format!("{hash:0width$x}", width = STORED_ITEM_ID_HASH_LENGTH)
}
