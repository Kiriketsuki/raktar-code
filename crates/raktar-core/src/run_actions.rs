use crate::run_types::{
    ACTIVITY_ITEM_STATUS_COMPLETED, ACTIVITY_ITEM_TYPE_MESSAGE, ATTEMPT_STATUS_PENDING,
    FIRST_ATTEMPT_ORDINAL, MESSAGE_MAKER_USER, MESSAGE_ROLE_USER, RELEASE_WORKER_ACTION_KIND,
    RunError, START_TURN_ACTION_KIND, THREAD_STATUS_QUEUED,
};
use crate::{CoreError, DecisionState};
use raktar_messages::{
    ActionRequest, ActionStatus, ActionTimes, ActivityItemRecord, AttemptRecord, QueuedMessage,
    RunRecord, ThreadRecord, Value, record_field,
};

const TURN_START_ACTION_PREFIX: &str = "turn-start:";
const TURN_STOP_ACTION_PREFIX: &str = "turn-stop:";
const RELEASE_WORKER_ACTION_PREFIX: &str = "worker-release:";

pub(crate) fn turn_start_action_id(attempt_id: &str) -> String {
    format!("{TURN_START_ACTION_PREFIX}{attempt_id}")
}

pub(crate) fn stop_turn_action_id(command_id: &str, attempt_id: &str) -> String {
    format!("{TURN_STOP_ACTION_PREFIX}{attempt_id}:{command_id}")
}

pub(crate) fn start_turn_action(
    state: &DecisionState,
    command_id: &str,
    occurred_at: &str,
    thread: &ThreadRecord,
    run: &RunRecord,
    attempt: &AttemptRecord,
) -> Result<ActionRequest, CoreError> {
    let item = state
        .activity_item(&run.user_message_id)
        .ok_or(CoreError::Run(RunError::MessageNotFound))?;
    let text = message_item_text(item)?;
    let folder = state
        .project(&thread.project_id)
        .map(|project| project.workspace_root.as_str())
        .unwrap_or_default();
    let body = Value::Record(vec![
        text_field("thread_id", &thread.thread_id),
        text_field("run_id", &run.run_id),
        text_field("attempt_id", &attempt.attempt_id),
        text_field("user_message_id", &item.item_id),
        text_field("message_text", text),
        text_field("provider", &thread.provider),
        text_field("model", &thread.model),
        text_field("permission_mode", &thread.permission_mode),
        text_field("work_style", &thread.work_style),
        text_field("folder", folder),
    ]);
    Ok(action_request(
        command_id,
        occurred_at,
        &thread.thread_id,
        START_TURN_ACTION_KIND,
        turn_start_action_id(&attempt.attempt_id),
        body,
    ))
}

pub(crate) fn stop_turn_action(
    command_id: &str,
    occurred_at: &str,
    thread_id: &str,
    run_id: &str,
    attempt_id: &str,
) -> ActionRequest {
    let body = Value::Record(vec![
        text_field("thread_id", thread_id),
        text_field("run_id", run_id),
        text_field("attempt_id", attempt_id),
    ]);
    action_request(
        command_id,
        occurred_at,
        thread_id,
        crate::STOP_ACTION_KIND,
        stop_turn_action_id(command_id, attempt_id),
        body,
    )
}

pub(crate) fn release_worker_action(
    command_id: &str,
    occurred_at: &str,
    thread: &ThreadRecord,
) -> ActionRequest {
    let body = Value::Record(vec![
        text_field("thread_id", &thread.thread_id),
        text_field("provider", &thread.provider),
    ]);
    let action_id = format!(
        "{RELEASE_WORKER_ACTION_PREFIX}{}:{command_id}",
        thread.thread_id
    );
    action_request(
        command_id,
        occurred_at,
        &thread.thread_id,
        RELEASE_WORKER_ACTION_KIND,
        action_id,
        body,
    )
}

fn action_request(
    command_id: &str,
    occurred_at: &str,
    thread_id: &str,
    kind: &str,
    action_id: String,
    request_body: Value,
) -> ActionRequest {
    ActionRequest {
        action_id,
        command_id: command_id.to_string(),
        thread_id: thread_id.to_string(),
        kind: kind.to_string(),
        request_body,
        status: ActionStatus::Pending,
        attempt_count: 0,
        available_at: occurred_at.to_string(),
        owner: None,
        times: ActionTimes {
            created_at: occurred_at.to_string(),
            updated_at: occurred_at.to_string(),
            completed_at: None,
        },
        last_error: None,
    }
}

fn text_field(name: &str, text: &str) -> (String, Value) {
    (name.to_string(), Value::Text(text.to_string()))
}

pub(crate) fn new_queued_run(
    run_id: String,
    thread: &ThreadRecord,
    ordinal: u64,
    user_message_id: String,
    attempt_id: String,
    occurred_at: &str,
    queued_message: Option<QueuedMessage>,
) -> RunRecord {
    RunRecord {
        run_id,
        thread_id: thread.thread_id.clone(),
        ordinal,
        user_message_id,
        status: THREAD_STATUS_QUEUED.to_string(),
        current_attempt: Some(attempt_id),
        provider: thread.provider.clone(),
        model: thread.model.clone(),
        requested_at: occurred_at.to_string(),
        started_at: None,
        completed_at: None,
        on_hold: false,
        stop_requested_at: None,
        queued_message,
    }
}

pub(crate) fn new_attempt(attempt_id: String, run_id: String) -> AttemptRecord {
    AttemptRecord {
        attempt_id,
        run_id,
        ordinal: FIRST_ATTEMPT_ORDINAL,
        status: ATTEMPT_STATUS_PENDING.to_string(),
        reason: crate::ATTEMPT_REASON_INITIAL.to_string(),
        provider_conversation_id: String::new(),
        started_at: None,
        completed_at: None,
    }
}

pub(crate) fn new_user_message_item(
    message_id: String,
    thread_id: &str,
    run_id: &str,
    text: String,
    ordinal: u64,
    occurred_at: &str,
) -> ActivityItemRecord {
    new_message_item(
        message_id,
        thread_id,
        run_id,
        ordinal,
        MESSAGE_MAKER_USER,
        text,
        occurred_at,
    )
}

pub(crate) fn queued_message_item(
    thread_id: &str,
    run_id: &str,
    ordinal: u64,
    queued: &QueuedMessage,
) -> ActivityItemRecord {
    new_message_item(
        queued.message_id.clone(),
        thread_id,
        run_id,
        ordinal,
        &queued.maker,
        queued.text.clone(),
        &queued.created_at,
    )
}

fn new_message_item(
    message_id: String,
    thread_id: &str,
    run_id: &str,
    ordinal: u64,
    maker: &str,
    text: String,
    created_at: &str,
) -> ActivityItemRecord {
    ActivityItemRecord {
        item_id: message_id,
        thread_id: thread_id.to_string(),
        run_id: Some(run_id.to_string()),
        ordinal,
        item_type: ACTIVITY_ITEM_TYPE_MESSAGE.to_string(),
        status: ACTIVITY_ITEM_STATUS_COMPLETED.to_string(),
        body: message_item_body(maker, text, created_at),
        updated_at: created_at.to_string(),
    }
}

fn message_item_body(maker: &str, text: String, created_at: &str) -> Value {
    Value::Record(vec![
        text_field("role", MESSAGE_ROLE_USER),
        text_field("maker", maker),
        text_field("text", &text),
        text_field("created_at", created_at),
    ])
}

fn message_item_text(item: &ActivityItemRecord) -> Result<&str, CoreError> {
    match record_field(&item.body, "text") {
        Ok(Value::Text(text)) => Ok(text.as_str()),
        _ => Err(CoreError::Run(RunError::MessageNotFound)),
    }
}
