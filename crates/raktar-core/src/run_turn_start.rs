use crate::thread::{
    PERMISSION_MODE_ACCEPT_EDITS, PERMISSION_MODE_ASK_FIRST, PERMISSION_MODE_ROUTINE_ACTIONS,
    PERMISSION_MODE_UNRESTRICTED, WORK_STYLE_NORMAL, WORK_STYLE_PLAN_ONLY,
};
use crate::{CoreError, DecisionState, LOCAL_AGENT_PERMISSION_MODES, LOCAL_PROVIDER_ID};
use raktar_messages::{
    ActivityItemRecord, AttemptRecord, FromValue, MessageError, PermissionMode, RunRecord,
    ThreadRecord, TurnStartRequest, Value, WorkStyle, record_field,
};

const FIELD_THREAD_ID: &str = "thread_id";
const FIELD_RUN_ID: &str = "run_id";
const FIELD_ATTEMPT_ID: &str = "attempt_id";
const FIELD_USER_MESSAGE_ID: &str = "user_message_id";
const MESSAGE_TEXT_FIELD: &str = "text";

/// Ids that the turn start action holds from the orchestration core.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartTurnIds {
    pub thread_id: String,
    pub run_id: String,
    pub attempt_id: String,
    pub user_message_id: String,
}

impl StartTurnIds {
    pub(crate) fn for_run(run: &RunRecord, attempt: &AttemptRecord) -> Self {
        Self {
            thread_id: run.thread_id.clone(),
            run_id: run.run_id.clone(),
            attempt_id: attempt.attempt_id.clone(),
            user_message_id: run.user_message_id.clone(),
        }
    }

    pub(crate) fn to_body(&self) -> Value {
        Value::Record(vec![
            (
                FIELD_THREAD_ID.to_string(),
                Value::Text(self.thread_id.clone()),
            ),
            (FIELD_RUN_ID.to_string(), Value::Text(self.run_id.clone())),
            (
                FIELD_ATTEMPT_ID.to_string(),
                Value::Text(self.attempt_id.clone()),
            ),
            (
                FIELD_USER_MESSAGE_ID.to_string(),
                Value::Text(self.user_message_id.clone()),
            ),
        ])
    }
}

/// Decode the ids of a turn start action body.
pub fn decode_start_turn_ids(body: &Value) -> Result<StartTurnIds, CoreError> {
    Ok(StartTurnIds {
        thread_id: required_text(body, FIELD_THREAD_ID)?,
        run_id: required_text(body, FIELD_RUN_ID)?,
        attempt_id: required_text(body, FIELD_ATTEMPT_ID)?,
        user_message_id: required_text(body, FIELD_USER_MESSAGE_ID)?,
    })
}

/// Read the turn inputs from the current state at the time the turn starts.
pub fn turn_start_request(
    state: &DecisionState,
    ids: &StartTurnIds,
    message_item: &ActivityItemRecord,
) -> Result<TurnStartRequest, CoreError> {
    let run = state
        .run(&ids.run_id)
        .ok_or(CoreError::Run(crate::RunError::RunNotFound))?;
    if run.thread_id != ids.thread_id || run.user_message_id != ids.user_message_id {
        return Err(CoreError::Run(crate::RunError::MalformedStartAction));
    }
    let attempt = state
        .attempt(&ids.attempt_id)
        .ok_or(CoreError::Run(crate::RunError::AttemptNotFound))?;
    if attempt.run_id != ids.run_id {
        return Err(CoreError::Run(crate::RunError::AttemptNotActive));
    }
    let thread = state
        .thread(&ids.thread_id)
        .ok_or(CoreError::Thread(crate::ThreadError::ThreadNotFound))?;
    if thread.deleted_at.is_some() {
        return Err(CoreError::Thread(crate::ThreadError::ThreadNotFound));
    }
    if message_item.item_id != ids.user_message_id || message_item.thread_id != ids.thread_id {
        return Err(CoreError::Run(crate::RunError::MessageNotFound));
    }
    let message_text = message_item_text(message_item)?;
    let folder = state
        .project(&thread.project_id)
        .map(|project| project.workspace_root.clone())
        .unwrap_or_default();
    let permission_mode = effective_permission_mode(state, thread)?;
    let work_style = work_style_from_text(&thread.work_style)?;
    Ok(TurnStartRequest {
        thread_id: ids.thread_id.clone(),
        run_id: ids.run_id.clone(),
        attempt_id: ids.attempt_id.clone(),
        configured_provider: thread.provider.clone(),
        user_message: message_text.to_string(),
        model: thread.model.clone(),
        permission_mode,
        work_style,
        folder,
    })
}

fn required_text(body: &Value, name: &str) -> Result<String, CoreError> {
    let field =
        record_field(body, name).map_err(|error| CoreError::Message(MessageError::Value(error)))?;
    String::from_value(field.clone())
        .map_err(|error| CoreError::Message(MessageError::Value(error)))
}

fn message_item_text(item: &ActivityItemRecord) -> Result<&str, CoreError> {
    match record_field(&item.body, MESSAGE_TEXT_FIELD) {
        Ok(Value::Text(text)) => Ok(text.as_str()),
        _ => Err(CoreError::Run(crate::RunError::MessageNotFound)),
    }
}

fn effective_permission_mode(
    state: &DecisionState,
    thread: &ThreadRecord,
) -> Result<PermissionMode, CoreError> {
    let supported = if thread.provider == LOCAL_PROVIDER_ID {
        LOCAL_AGENT_PERMISSION_MODES.contains(&thread.permission_mode.as_str())
    } else {
        state
            .provider_record(&thread.provider)
            .is_none_or(|record| {
                record.permission_modes.is_empty()
                    || record
                        .permission_modes
                        .iter()
                        .any(|mode| mode == &thread.permission_mode)
            })
    };
    let mode = if supported {
        thread.permission_mode.as_str()
    } else {
        PERMISSION_MODE_ASK_FIRST
    };
    permission_mode_from_text(mode)
}

fn permission_mode_from_text(text: &str) -> Result<PermissionMode, CoreError> {
    match text {
        PERMISSION_MODE_ASK_FIRST => Ok(PermissionMode::AskFirst),
        PERMISSION_MODE_ACCEPT_EDITS => Ok(PermissionMode::AcceptEdits),
        PERMISSION_MODE_ROUTINE_ACTIONS => Ok(PermissionMode::RoutineActions),
        PERMISSION_MODE_UNRESTRICTED => Ok(PermissionMode::Unrestricted),
        _ => Err(CoreError::Thread(crate::ThreadError::InvalidPermissionMode)),
    }
}

fn work_style_from_text(text: &str) -> Result<WorkStyle, CoreError> {
    match text {
        WORK_STYLE_NORMAL => Ok(WorkStyle::Normal),
        WORK_STYLE_PLAN_ONLY => Ok(WorkStyle::PlanOnly),
        _ => Err(CoreError::Thread(crate::ThreadError::InvalidWorkStyle)),
    }
}
