//! Command payload parsing at the HTTP boundary.

use std::fmt;

use raktar_core::binding_rules::BindingRule;
use raktar_core::{DeliveryChoice, is_valid_provider_id, trim_white_space};
use raktar_messages::{ApprovalDecision, LocalAgentEnvironmentVariable, LocalAgentSettings};
use raktar_wire::{
    ANSWER_APPROVAL_REQUEST, CHECK_REQUEST, CREATE_THREAD, DELETE_THREAD, DELIVERY_AUTOMATIC,
    DELIVERY_QUEUE, DELIVERY_STEER, EDIT_QUEUED_MESSAGE, EMERGENCY_STOP, KEYBOARD_BINDING_RESET,
    KEYBOARD_BINDING_SAVE, LOCAL_AGENT_SETTINGS_UPDATE, MARK_THREAD_UNREAD, PAYLOAD_FIELD_ACTION,
    PAYLOAD_FIELD_APPROVAL_DECISION, PAYLOAD_FIELD_ARGUMENTS, PAYLOAD_FIELD_BINDING,
    PAYLOAD_FIELD_CHORD, PAYLOAD_FIELD_CONDITION, PAYLOAD_FIELD_CREATE_FOLDER,
    PAYLOAD_FIELD_DEFAULT_BINDING, PAYLOAD_FIELD_DELIVERY, PAYLOAD_FIELD_DISPLAY_NAME,
    PAYLOAD_FIELD_ENABLED, PAYLOAD_FIELD_ENVIRONMENT_VARIABLES, PAYLOAD_FIELD_EXECUTABLE,
    PAYLOAD_FIELD_FIRST_MESSAGE, PAYLOAD_FIELD_MESSAGE_ID, PAYLOAD_FIELD_MODEL, PAYLOAD_FIELD_NAME,
    PAYLOAD_FIELD_PERMISSION_MODE, PAYLOAD_FIELD_PROJECT_ID, PAYLOAD_FIELD_PROVIDER_ID,
    PAYLOAD_FIELD_REDACTED, PAYLOAD_FIELD_REPLACED_BINDING, PAYLOAD_FIELD_REQUEST_ID,
    PAYLOAD_FIELD_RUN_ID, PAYLOAD_FIELD_SENSITIVE, PAYLOAD_FIELD_TEXT, PAYLOAD_FIELD_THREAD_ID,
    PAYLOAD_FIELD_TITLE, PAYLOAD_FIELD_VALUE, PAYLOAD_FIELD_VISIT_TIME, PAYLOAD_FIELD_WORK_STYLE,
    PAYLOAD_FIELD_WORKSPACE_ROOT, PROJECT_CREATE, REMOVE_QUEUED_MESSAGE, RENAME_THREAD,
    RETIRE_THREAD, SEND_MESSAGE, SERVER_SETTINGS_RESET, SERVER_SETTINGS_SAVE,
    SET_THREAD_PERMISSION_MODE, STOP_THREAD, VISIT_THREAD,
};
use serde_json::{Map, Value};

use crate::http::session::{
    SCOPE_PROVIDERS_CONFIGURE, SCOPE_SETTINGS_UPDATE, SCOPE_STATE_OPERATE, SCOPE_STATE_READ,
};

const SETTINGS_UPDATE_SCOPES: &[&str] = &[SCOPE_SETTINGS_UPDATE];
const SETTINGS_RESET_SCOPES: &[&str] = &[SCOPE_SETTINGS_UPDATE, SCOPE_PROVIDERS_CONFIGURE];
const STATE_OPERATE_SCOPES: &[&str] = &[SCOPE_STATE_OPERATE];
const PROVIDERS_CONFIGURE_SCOPES: &[&str] = &[SCOPE_PROVIDERS_CONFIGURE];
const CHECK_REQUEST_SCOPES: &[&str] = &[SCOPE_STATE_READ, SCOPE_STATE_OPERATE];

const DECISION_APPROVE: &str = "approve";
const DECISION_DECLINE: &str = "decline";
const REDACTED_DEBUG: &str = "[redacted]";
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CommandOperation {
    Environment(EnvironmentOperation),
    Thread(ThreadOperation),
    RunOrProvider(RunOrProviderOperation),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum EnvironmentOperation {
    SaveServerSettings {
        display_name: Option<String>,
    },
    ResetServerSettings,
    SaveKeyboardBinding {
        binding: BindingRule,
        replaced_binding: Option<BindingRule>,
    },
    ResetKeyboardBinding {
        default_binding: BindingRule,
        replaced_binding: BindingRule,
    },
    CreateProject {
        project_id: String,
        title: String,
        workspace_root: String,
        create_folder: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ThreadOperation {
    CreateThread(CreateThreadOperation),
    SetThreadPermissionMode {
        thread_id: String,
        permission_mode: String,
    },
    VisitThread {
        thread_id: String,
        visit_time: String,
    },
    MarkThreadUnread {
        thread_id: String,
    },
    RenameThread {
        thread_id: String,
        title: String,
    },
    DeleteThread {
        thread_id: String,
    },
    RetireThread {
        thread_id: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RunOrProviderOperation {
    SendMessage(SendMessageOperation),
    EditQueuedMessage(EditQueuedMessageOperation),
    RemoveQueuedMessage {
        thread_id: String,
        run_id: String,
    },
    StopThread {
        thread_id: String,
    },
    EmergencyStop {
        thread_id: String,
        run_id: Option<String>,
    },
    AnswerApprovalRequest {
        thread_id: String,
        request_id: String,
        decision: ApprovalDecision,
    },
    UpdateLocalAgentSettings(LocalAgentSettings),
    CheckRequest {
        provider_id: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CreateThreadOperation {
    pub(crate) thread_id: Option<String>,
    pub(crate) project_id: String,
    pub(crate) title: String,
    pub(crate) provider_id: String,
    pub(crate) model: String,
    pub(crate) permission_mode: String,
    pub(crate) work_style: String,
    pub(crate) first_message: Option<CreateThreadMessage>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CreateThreadMessage {
    pub(crate) message_id: Option<String>,
    pub(crate) text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SendMessageOperation {
    pub(crate) thread_id: String,
    pub(crate) message_id: String,
    pub(crate) text: String,
    pub(crate) delivery: DeliveryChoice,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct EditQueuedMessageOperation {
    pub(crate) thread_id: String,
    pub(crate) run_id: String,
    pub(crate) text: String,
}

impl fmt::Debug for EditQueuedMessageOperation {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("EditQueuedMessageOperation")
            .field("thread_id", &self.thread_id)
            .field("run_id", &self.run_id)
            .field("text", &REDACTED_DEBUG)
            .finish()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CommandParseError {
    UnknownOperation,
    InvalidPayload,
}

/// Scopes that one command operation requires, in check order.
pub(crate) fn required_scopes(name: &str) -> Option<&'static [&'static str]> {
    match name {
        SERVER_SETTINGS_SAVE | KEYBOARD_BINDING_SAVE | KEYBOARD_BINDING_RESET => {
            Some(SETTINGS_UPDATE_SCOPES)
        }
        SERVER_SETTINGS_RESET => Some(SETTINGS_RESET_SCOPES),
        PROJECT_CREATE
        | CREATE_THREAD
        | SEND_MESSAGE
        | EDIT_QUEUED_MESSAGE
        | REMOVE_QUEUED_MESSAGE
        | STOP_THREAD
        | EMERGENCY_STOP
        | SET_THREAD_PERMISSION_MODE
        | VISIT_THREAD
        | MARK_THREAD_UNREAD
        | RENAME_THREAD
        | DELETE_THREAD
        | RETIRE_THREAD
        | ANSWER_APPROVAL_REQUEST => Some(STATE_OPERATE_SCOPES),
        LOCAL_AGENT_SETTINGS_UPDATE => Some(PROVIDERS_CONFIGURE_SCOPES),
        CHECK_REQUEST => Some(CHECK_REQUEST_SCOPES),
        _ => None,
    }
}

/// Check the operation payload at the HTTP boundary.
pub(crate) fn parse_operation(
    name: &str,
    payload: &Value,
) -> Result<CommandOperation, CommandParseError> {
    match name {
        SERVER_SETTINGS_SAVE => parse_server_settings_save(payload),
        SERVER_SETTINGS_RESET => parse_server_settings_reset(payload),
        KEYBOARD_BINDING_SAVE => parse_keyboard_binding_save(payload),
        KEYBOARD_BINDING_RESET => parse_keyboard_binding_reset(payload),
        PROJECT_CREATE => parse_project_create(payload),
        CREATE_THREAD => parse_create_thread(payload),
        SEND_MESSAGE => parse_send_message(payload),
        EDIT_QUEUED_MESSAGE => parse_edit_queued_message(payload),
        REMOVE_QUEUED_MESSAGE => parse_remove_queued_message(payload),
        STOP_THREAD => parse_stop_thread(payload),
        EMERGENCY_STOP => parse_emergency_stop(payload),
        SET_THREAD_PERMISSION_MODE => parse_set_thread_permission_mode(payload),
        VISIT_THREAD => parse_visit_thread(payload),
        MARK_THREAD_UNREAD => parse_mark_thread_unread(payload),
        RENAME_THREAD => parse_rename_thread(payload),
        DELETE_THREAD => parse_delete_thread(payload),
        RETIRE_THREAD => parse_retire_thread(payload),
        ANSWER_APPROVAL_REQUEST => parse_answer_approval_request(payload),
        LOCAL_AGENT_SETTINGS_UPDATE => parse_local_agent_settings_update(payload),
        CHECK_REQUEST => parse_check_request(payload),
        _ => Err(CommandParseError::UnknownOperation),
    }
}

fn parse_server_settings_reset(payload: &Value) -> Result<CommandOperation, CommandParseError> {
    payload_object(payload)?;
    Ok(CommandOperation::Environment(
        EnvironmentOperation::ResetServerSettings,
    ))
}

fn parse_server_settings_save(payload: &Value) -> Result<CommandOperation, CommandParseError> {
    let object = payload_object(payload)?;
    let display_name = match object.get(PAYLOAD_FIELD_DISPLAY_NAME) {
        None => None,
        Some(Value::String(display_name)) => Some(display_name.clone()),
        Some(_) => return Err(CommandParseError::InvalidPayload),
    };
    Ok(CommandOperation::Environment(
        EnvironmentOperation::SaveServerSettings { display_name },
    ))
}

fn parse_keyboard_binding_save(payload: &Value) -> Result<CommandOperation, CommandParseError> {
    let object = payload_object(payload)?;
    let binding_field = object
        .get(PAYLOAD_FIELD_BINDING)
        .ok_or(CommandParseError::InvalidPayload)?;
    let binding = parse_binding_rule(binding_field)?;
    let replaced_binding = optional_binding_rule(object, PAYLOAD_FIELD_REPLACED_BINDING)?;
    Ok(CommandOperation::Environment(
        EnvironmentOperation::SaveKeyboardBinding {
            binding,
            replaced_binding,
        },
    ))
}

fn parse_keyboard_binding_reset(payload: &Value) -> Result<CommandOperation, CommandParseError> {
    let object = payload_object(payload)?;
    let default_field = object
        .get(PAYLOAD_FIELD_DEFAULT_BINDING)
        .ok_or(CommandParseError::InvalidPayload)?;
    let replaced_field = object
        .get(PAYLOAD_FIELD_REPLACED_BINDING)
        .ok_or(CommandParseError::InvalidPayload)?;
    Ok(CommandOperation::Environment(
        EnvironmentOperation::ResetKeyboardBinding {
            default_binding: parse_binding_rule(default_field)?,
            replaced_binding: parse_binding_rule(replaced_field)?,
        },
    ))
}

fn parse_project_create(payload: &Value) -> Result<CommandOperation, CommandParseError> {
    let object = payload_object(payload)?;
    Ok(CommandOperation::Environment(
        EnvironmentOperation::CreateProject {
            project_id: required_string(object, PAYLOAD_FIELD_PROJECT_ID)?,
            title: required_string(object, PAYLOAD_FIELD_TITLE)?,
            workspace_root: required_string(object, PAYLOAD_FIELD_WORKSPACE_ROOT)?,
            create_folder: optional_bool(object, PAYLOAD_FIELD_CREATE_FOLDER)?.unwrap_or(false),
        },
    ))
}

fn parse_create_thread(payload: &Value) -> Result<CommandOperation, CommandParseError> {
    let object = payload_object(payload)?;
    let first_message = match object.get(PAYLOAD_FIELD_FIRST_MESSAGE) {
        None | Some(Value::Null) => None,
        Some(value) => Some(parse_create_thread_message(value)?),
    };
    Ok(CommandOperation::Thread(ThreadOperation::CreateThread(
        CreateThreadOperation {
            thread_id: optional_string(object, PAYLOAD_FIELD_THREAD_ID)?,
            project_id: required_string(object, PAYLOAD_FIELD_PROJECT_ID)?,
            title: required_string(object, PAYLOAD_FIELD_TITLE)?,
            provider_id: required_string(object, PAYLOAD_FIELD_PROVIDER_ID)?,
            model: required_string(object, PAYLOAD_FIELD_MODEL)?,
            permission_mode: required_string(object, PAYLOAD_FIELD_PERMISSION_MODE)?,
            work_style: required_string(object, PAYLOAD_FIELD_WORK_STYLE)?,
            first_message,
        },
    )))
}

fn parse_create_thread_message(value: &Value) -> Result<CreateThreadMessage, CommandParseError> {
    let object = payload_object(value)?;
    Ok(CreateThreadMessage {
        message_id: optional_string(object, PAYLOAD_FIELD_MESSAGE_ID)?,
        text: required_string(object, PAYLOAD_FIELD_TEXT)?,
    })
}

fn parse_send_message(payload: &Value) -> Result<CommandOperation, CommandParseError> {
    let object = payload_object(payload)?;
    let delivery = parse_delivery(&required_string(object, PAYLOAD_FIELD_DELIVERY)?)?;
    Ok(CommandOperation::RunOrProvider(
        RunOrProviderOperation::SendMessage(SendMessageOperation {
            thread_id: required_string(object, PAYLOAD_FIELD_THREAD_ID)?,
            message_id: required_string(object, PAYLOAD_FIELD_MESSAGE_ID)?,
            text: required_string(object, PAYLOAD_FIELD_TEXT)?,
            delivery,
        }),
    ))
}

fn parse_delivery(text: &str) -> Result<DeliveryChoice, CommandParseError> {
    match text {
        DELIVERY_AUTOMATIC => Ok(DeliveryChoice::Automatic),
        DELIVERY_QUEUE => Ok(DeliveryChoice::Queue),
        DELIVERY_STEER => Ok(DeliveryChoice::Steer),
        _ => Err(CommandParseError::InvalidPayload),
    }
}

fn parse_edit_queued_message(payload: &Value) -> Result<CommandOperation, CommandParseError> {
    let object = payload_object(payload)?;
    Ok(CommandOperation::RunOrProvider(
        RunOrProviderOperation::EditQueuedMessage(EditQueuedMessageOperation {
            thread_id: required_string(object, PAYLOAD_FIELD_THREAD_ID)?,
            run_id: required_string(object, PAYLOAD_FIELD_RUN_ID)?,
            text: required_string(object, PAYLOAD_FIELD_TEXT)?,
        }),
    ))
}

fn parse_remove_queued_message(payload: &Value) -> Result<CommandOperation, CommandParseError> {
    let object = payload_object(payload)?;
    Ok(CommandOperation::RunOrProvider(
        RunOrProviderOperation::RemoveQueuedMessage {
            thread_id: required_string(object, PAYLOAD_FIELD_THREAD_ID)?,
            run_id: required_string(object, PAYLOAD_FIELD_RUN_ID)?,
        },
    ))
}

fn parse_stop_thread(payload: &Value) -> Result<CommandOperation, CommandParseError> {
    let object = payload_object(payload)?;
    Ok(CommandOperation::RunOrProvider(
        RunOrProviderOperation::StopThread {
            thread_id: required_string(object, PAYLOAD_FIELD_THREAD_ID)?,
        },
    ))
}

fn parse_emergency_stop(payload: &Value) -> Result<CommandOperation, CommandParseError> {
    let object = payload_object(payload)?;
    Ok(CommandOperation::RunOrProvider(
        RunOrProviderOperation::EmergencyStop {
            thread_id: required_string(object, PAYLOAD_FIELD_THREAD_ID)?,
            run_id: optional_string(object, PAYLOAD_FIELD_RUN_ID)?,
        },
    ))
}

fn parse_set_thread_permission_mode(
    payload: &Value,
) -> Result<CommandOperation, CommandParseError> {
    let object = payload_object(payload)?;
    Ok(CommandOperation::Thread(
        ThreadOperation::SetThreadPermissionMode {
            thread_id: required_string(object, PAYLOAD_FIELD_THREAD_ID)?,
            permission_mode: required_string(object, PAYLOAD_FIELD_PERMISSION_MODE)?,
        },
    ))
}

fn parse_visit_thread(payload: &Value) -> Result<CommandOperation, CommandParseError> {
    let object = payload_object(payload)?;
    Ok(CommandOperation::Thread(ThreadOperation::VisitThread {
        thread_id: required_string(object, PAYLOAD_FIELD_THREAD_ID)?,
        visit_time: required_string(object, PAYLOAD_FIELD_VISIT_TIME)?,
    }))
}

fn parse_mark_thread_unread(payload: &Value) -> Result<CommandOperation, CommandParseError> {
    let object = payload_object(payload)?;
    Ok(CommandOperation::Thread(
        ThreadOperation::MarkThreadUnread {
            thread_id: required_string(object, PAYLOAD_FIELD_THREAD_ID)?,
        },
    ))
}

fn parse_rename_thread(payload: &Value) -> Result<CommandOperation, CommandParseError> {
    let object = payload_object(payload)?;
    Ok(CommandOperation::Thread(ThreadOperation::RenameThread {
        thread_id: required_string(object, PAYLOAD_FIELD_THREAD_ID)?,
        title: required_string(object, PAYLOAD_FIELD_TITLE)?,
    }))
}

fn parse_delete_thread(payload: &Value) -> Result<CommandOperation, CommandParseError> {
    let object = payload_object(payload)?;
    Ok(CommandOperation::Thread(ThreadOperation::DeleteThread {
        thread_id: required_string(object, PAYLOAD_FIELD_THREAD_ID)?,
    }))
}

fn parse_retire_thread(payload: &Value) -> Result<CommandOperation, CommandParseError> {
    let object = payload_object(payload)?;
    Ok(CommandOperation::Thread(ThreadOperation::RetireThread {
        thread_id: required_string(object, PAYLOAD_FIELD_THREAD_ID)?,
    }))
}

fn parse_answer_approval_request(payload: &Value) -> Result<CommandOperation, CommandParseError> {
    let object = payload_object(payload)?;
    let decision = match object.get(PAYLOAD_FIELD_APPROVAL_DECISION) {
        Some(Value::String(text)) => parse_approval_decision(text)?,
        _ => return Err(CommandParseError::InvalidPayload),
    };
    Ok(CommandOperation::RunOrProvider(
        RunOrProviderOperation::AnswerApprovalRequest {
            thread_id: required_string(object, PAYLOAD_FIELD_THREAD_ID)?,
            request_id: required_string(object, PAYLOAD_FIELD_REQUEST_ID)?,
            decision,
        },
    ))
}

fn parse_approval_decision(text: &str) -> Result<ApprovalDecision, CommandParseError> {
    match text {
        DECISION_APPROVE => Ok(ApprovalDecision::Approve),
        DECISION_DECLINE => Ok(ApprovalDecision::Decline),
        _ => Err(CommandParseError::InvalidPayload),
    }
}

fn parse_local_agent_settings_update(
    payload: &Value,
) -> Result<CommandOperation, CommandParseError> {
    let object = payload_object(payload)?;
    let enabled = optional_bool(object, PAYLOAD_FIELD_ENABLED)?.unwrap_or(true);
    let display_name = optional_text(object, PAYLOAD_FIELD_DISPLAY_NAME)?;
    let executable = optional_text(object, PAYLOAD_FIELD_EXECUTABLE)?.unwrap_or_default();
    let arguments = optional_string_list(object, PAYLOAD_FIELD_ARGUMENTS)?;
    let environment = parse_environment_list(object)?;
    Ok(CommandOperation::RunOrProvider(
        RunOrProviderOperation::UpdateLocalAgentSettings(LocalAgentSettings {
            enabled,
            display_name,
            executable,
            arguments,
            environment,
        }),
    ))
}

fn parse_environment_list(
    object: &Map<String, Value>,
) -> Result<Vec<LocalAgentEnvironmentVariable>, CommandParseError> {
    let value = object.get(PAYLOAD_FIELD_ENVIRONMENT_VARIABLES);
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    let Value::Array(items) = value else {
        return Err(CommandParseError::InvalidPayload);
    };
    items.iter().map(parse_environment_variable).collect()
}

fn parse_environment_variable(
    value: &Value,
) -> Result<LocalAgentEnvironmentVariable, CommandParseError> {
    let object = payload_object(value)?;
    Ok(LocalAgentEnvironmentVariable {
        name: required_string(object, PAYLOAD_FIELD_NAME)?,
        value: optional_text(object, PAYLOAD_FIELD_VALUE)?.unwrap_or_default(),
        sensitive: optional_bool(object, PAYLOAD_FIELD_SENSITIVE)?.unwrap_or(false),
        redacted: optional_bool(object, PAYLOAD_FIELD_REDACTED)?.unwrap_or(false),
    })
}

fn parse_check_request(payload: &Value) -> Result<CommandOperation, CommandParseError> {
    let object = payload_object(payload)?;
    let provider_id = match optional_text(object, PAYLOAD_FIELD_PROVIDER_ID)? {
        None => None,
        Some(text) => {
            let trimmed = trim_white_space(&text).to_string();
            if !is_valid_provider_id(&trimmed) {
                return Err(CommandParseError::InvalidPayload);
            }
            Some(trimmed)
        }
    };
    Ok(CommandOperation::RunOrProvider(
        RunOrProviderOperation::CheckRequest { provider_id },
    ))
}

fn parse_binding_rule(value: &Value) -> Result<BindingRule, CommandParseError> {
    let object = payload_object(value)?;
    Ok(BindingRule {
        action: required_string(object, PAYLOAD_FIELD_ACTION)?,
        chord: required_string(object, PAYLOAD_FIELD_CHORD)?,
        condition: optional_string(object, PAYLOAD_FIELD_CONDITION)?,
    })
}

fn optional_binding_rule(
    object: &Map<String, Value>,
    name: &str,
) -> Result<Option<BindingRule>, CommandParseError> {
    match object.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => parse_binding_rule(value).map(Some),
    }
}

fn payload_object(payload: &Value) -> Result<&Map<String, Value>, CommandParseError> {
    payload.as_object().ok_or(CommandParseError::InvalidPayload)
}

fn required_string(object: &Map<String, Value>, name: &str) -> Result<String, CommandParseError> {
    match object.get(name) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(CommandParseError::InvalidPayload),
    }
}

fn optional_string(
    object: &Map<String, Value>,
    name: &str,
) -> Result<Option<String>, CommandParseError> {
    match object.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(CommandParseError::InvalidPayload),
    }
}

fn optional_text(
    object: &Map<String, Value>,
    name: &str,
) -> Result<Option<String>, CommandParseError> {
    match object.get(name) {
        None => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(CommandParseError::InvalidPayload),
    }
}

fn optional_bool(
    object: &Map<String, Value>,
    name: &str,
) -> Result<Option<bool>, CommandParseError> {
    match object.get(name) {
        None => Ok(None),
        Some(Value::Bool(value)) => Ok(Some(*value)),
        Some(_) => Err(CommandParseError::InvalidPayload),
    }
}

fn optional_string_list(
    object: &Map<String, Value>,
    name: &str,
) -> Result<Vec<String>, CommandParseError> {
    let Some(value) = object.get(name) else {
        return Ok(Vec::new());
    };
    let Value::Array(items) = value else {
        return Err(CommandParseError::InvalidPayload);
    };
    let mut list = Vec::with_capacity(items.len());
    for item in items {
        let Value::String(text) = item else {
            return Err(CommandParseError::InvalidPayload);
        };
        list.push(text.clone());
    }
    Ok(list)
}
