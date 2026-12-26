//! Typed calls for the first commands of spec 04, 06, 07 and 12.

use std::fmt;

use raktar_wire::{
    ANSWER_APPROVAL_REQUEST, CHECK_REQUEST, CREATE_THREAD, DELIVERY_AUTOMATIC, DELIVERY_QUEUE,
    DELIVERY_STEER, EMERGENCY_STOP, LOCAL_AGENT_SETTINGS_UPDATE, MARK_THREAD_UNREAD,
    PAYLOAD_FIELD_APPROVAL_DECISION, PAYLOAD_FIELD_ARGUMENTS, PAYLOAD_FIELD_CREATE_FOLDER,
    PAYLOAD_FIELD_DELIVERY, PAYLOAD_FIELD_DISPLAY_NAME, PAYLOAD_FIELD_ENABLED,
    PAYLOAD_FIELD_ENVIRONMENT_VARIABLES, PAYLOAD_FIELD_EXECUTABLE, PAYLOAD_FIELD_FIRST_MESSAGE,
    PAYLOAD_FIELD_MESSAGE_ID, PAYLOAD_FIELD_MODEL, PAYLOAD_FIELD_NAME,
    PAYLOAD_FIELD_PERMISSION_MODE, PAYLOAD_FIELD_PROJECT_ID, PAYLOAD_FIELD_PROVIDER_ID,
    PAYLOAD_FIELD_REDACTED, PAYLOAD_FIELD_REQUEST_ID, PAYLOAD_FIELD_RUN_ID,
    PAYLOAD_FIELD_SENSITIVE, PAYLOAD_FIELD_TEXT, PAYLOAD_FIELD_THREAD_ID, PAYLOAD_FIELD_TITLE,
    PAYLOAD_FIELD_VALUE, PAYLOAD_FIELD_VISIT_TIME, PAYLOAD_FIELD_WORK_STYLE,
    PAYLOAD_FIELD_WORKSPACE_ROOT, PROJECT_CREATE, SEND_MESSAGE, SET_THREAD_PERMISSION_MODE,
    STOP_THREAD, VISIT_THREAD,
};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::connection::ConnectionClient;
use crate::error::ClientError;

const REDACTED_DEBUG: &str = "[redacted]";
pub(crate) const BAD_PROJECT_REPLY: &str = "the project create reply is not valid";
pub(crate) const BAD_THREAD_REPLY: &str = "the create thread reply is not valid";
pub(crate) const BAD_SEND_REPLY: &str = "the send message reply is not valid";
pub(crate) const BAD_STOP_REPLY: &str = "the stop thread reply is not valid";
pub(crate) const BAD_EMERGENCY_STOP_REPLY: &str = "the emergency stop reply is not valid";
pub(crate) const BAD_PERMISSION_MODE_REPLY: &str =
    "the set thread permission mode reply is not valid";
pub(crate) const BAD_VISIT_REPLY: &str = "the visit thread reply is not valid";
pub(crate) const BAD_MARK_UNREAD_REPLY: &str = "the mark thread unread reply is not valid";
pub(crate) const BAD_SETTINGS_REPLY: &str = "the local agent settings update reply is not valid";
pub(crate) const BAD_CHECK_REPLY: &str = "the check request reply is not valid";
pub(crate) const BAD_ANSWER_REPLY: &str = "the answer approval request reply is not valid";

/// Input of the create project call of spec 07.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreateProjectInput {
    pub project_id: String,
    pub title: String,
    pub workspace_root: String,
    pub create_folder: bool,
}

/// One project record in a create project reply.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectRecord {
    pub project_id: String,
    pub title: String,
    pub workspace_root: String,
    pub created_at: String,
    pub updated_at: String,
    #[serde(default)]
    pub deleted_at: Option<String>,
}

/// Reply of the create project call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateProjectReply {
    pub cursor: i64,
    pub project: ProjectRecord,
}

/// Permission mode value of a thread command in spec 04.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionMode {
    AskFirst,
    AcceptEdits,
    RoutineActions,
    Unrestricted,
}

impl PermissionMode {
    /// Wire text of the permission mode.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AskFirst => "ask_first",
            Self::AcceptEdits => "accept_edits",
            Self::RoutineActions => "routine_actions",
            Self::Unrestricted => "unrestricted",
        }
    }
}

/// Work style value of a thread command in spec 04.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkStyle {
    PlanOnly,
    NormalWork,
}

impl WorkStyle {
    /// Wire text of the work style.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PlanOnly => "plan_only",
            Self::NormalWork => "normal_work",
        }
    }
}

/// Approval decision value of the answer approval request call in spec 12.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalDecision {
    Approve,
    Decline,
}

impl ApprovalDecision {
    /// Wire text of the approval decision.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Approve => "approve",
            Self::Decline => "decline",
        }
    }
}

/// Delivery choice of the send message call in spec 04.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageDelivery {
    Automatic,
    Queue,
    Steer,
}

impl MessageDelivery {
    /// Wire text of the delivery choice.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Automatic => DELIVERY_AUTOMATIC,
            Self::Queue => DELIVERY_QUEUE,
            Self::Steer => DELIVERY_STEER,
        }
    }
}

/// Optional first message of the create thread call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreateThreadMessage {
    pub message_id: Option<String>,
    pub text: String,
}

/// Input of the create thread call of spec 04.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreateThreadInput {
    pub thread_id: Option<String>,
    pub project_id: String,
    pub title: String,
    pub provider_id: String,
    pub model: String,
    pub permission_mode: PermissionMode,
    pub work_style: WorkStyle,
    pub first_message: Option<CreateThreadMessage>,
}

/// Reply of the create thread call.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CreateThreadReply {
    pub cursor: i64,
    pub thread_id: String,
    pub projection: Value,
    pub repeat: bool,
}

/// Input of the send message call of spec 04.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SendMessageInput {
    pub thread_id: String,
    pub message_id: String,
    pub text: String,
    pub delivery: MessageDelivery,
}

/// Reply of the send message call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SendMessageReply {
    pub cursor: i64,
}

/// Input of the stop thread call of spec 04.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StopThreadInput {
    pub thread_id: String,
}

/// Reply of the stop thread call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StopThreadReply {
    pub cursor: i64,
}

/// Outcome values of the emergency stop call in spec 13 B25.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EmergencyStopOutcome {
    Released,
    Releasing,
    Killed,
}

impl EmergencyStopOutcome {
    /// Wire text of the emergency stop outcome.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Released => "released",
            Self::Releasing => "releasing",
            Self::Killed => "killed",
        }
    }
}

/// Input of the emergency stop call of spec 13 B23.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmergencyStopInput {
    pub thread_id: String,
    pub run_id: Option<String>,
}

/// Reply of the emergency stop call of spec 13 B25.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmergencyStopReply {
    pub cursor: i64,
    pub outcome: EmergencyStopOutcome,
    pub shared_thread_ids: Vec<String>,
}

/// Input of the set thread permission mode call of spec 04 B125.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetThreadPermissionModeInput {
    pub thread_id: String,
    pub permission_mode: PermissionMode,
}

/// Reply of the set thread permission mode call of spec 04 B125.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetThreadPermissionModeReply {
    pub cursor: i64,
}

/// Input of the visit thread call of spec 13.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisitThreadInput {
    pub thread_id: String,
    pub visit_time: String,
}

/// Reply of the visit thread call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VisitThreadReply {
    pub cursor: i64,
}

/// Input of the mark thread unread call of spec 13.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarkThreadUnreadInput {
    pub thread_id: String,
}

/// Reply of the mark thread unread call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MarkThreadUnreadReply {
    pub cursor: i64,
}

/// Input of the answer approval request call of spec 12.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnswerApprovalRequestInput {
    pub thread_id: String,
    pub request_id: String,
    pub decision: ApprovalDecision,
}

/// Reply of the answer approval request call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnswerApprovalRequestReply {
    pub cursor: i64,
}

/// One local agent environment variable in an update request.
#[derive(Clone, PartialEq, Eq)]
pub struct LocalAgentVariable {
    pub name: String,
    pub value: String,
    pub sensitive: bool,
    pub redacted: bool,
}

impl LocalAgentVariable {
    /// A plain variable with a visible value.
    pub fn plain(name: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            value: value.into(),
            sensitive: false,
            redacted: false,
        }
    }

    /// A sensitive variable with a new value.
    pub fn sensitive(name: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            value: value.into(),
            sensitive: true,
            redacted: false,
        }
    }

    /// A sensitive variable that keeps its stored value.
    pub fn redacted(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            value: String::new(),
            sensitive: true,
            redacted: true,
        }
    }
}

impl fmt::Debug for LocalAgentVariable {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("LocalAgentVariable")
            .field("name", &self.name)
            .field("value", &REDACTED_DEBUG)
            .field("sensitive", &self.sensitive)
            .field("redacted", &self.redacted)
            .finish()
    }
}

/// Input of the local agent settings update call of spec 06.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalAgentSettingsUpdate {
    pub enabled: bool,
    pub display_name: Option<String>,
    pub executable: String,
    pub arguments: Vec<String>,
    pub environment_variables: Vec<LocalAgentVariable>,
}

/// One environment variable in a saved local agent settings reply.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalAgentVariableView {
    pub name: String,
    #[serde(default)]
    pub value: Option<String>,
    pub sensitive: bool,
    pub redacted: bool,
}

/// Saved local agent settings in an update reply.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalAgentSettingsView {
    pub provider_id: String,
    pub enabled: bool,
    #[serde(default)]
    pub display_name: Option<String>,
    pub executable: String,
    pub arguments: Vec<String>,
    pub environment_variables: Vec<LocalAgentVariableView>,
}

/// Reply of the local agent settings update call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalAgentSettingsReply {
    pub cursor: i64,
    pub settings: LocalAgentSettingsView,
}

/// Status of one provider record in spec 06.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProviderStatus {
    Ready,
    Warning,
    Error,
    Disabled,
}

/// Sign-in status of one provider record in spec 06.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SignInStatus {
    Unknown,
    Unauthenticated,
    Authenticated,
}

/// One model entry of a provider record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderModel {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub default_flag: Option<bool>,
}

/// One provider record in a check request reply.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderRecord {
    pub provider_id: String,
    pub status: ProviderStatus,
    pub found: bool,
    #[serde(default)]
    pub version: Option<String>,
    pub sign_in_status: SignInStatus,
    #[serde(default)]
    pub message: Option<String>,
    pub checked_at: String,
    pub models: Vec<ProviderModel>,
    #[serde(default)]
    pub permission_modes: Vec<PermissionMode>,
}

/// Input of the check request call of spec 06.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckRequestInput {
    pub provider_id: Option<String>,
}

/// Reply of the check request call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckRequestReply {
    pub cursor: i64,
    pub provider_records: Vec<ProviderRecord>,
}

impl ConnectionClient {
    /// Create a project with the typed call of spec 07.
    pub async fn create_project(
        &self,
        command_id: &str,
        input: CreateProjectInput,
    ) -> Result<CreateProjectReply, ClientError> {
        let reply = self
            .command(command_id, PROJECT_CREATE, project_create_payload(&input))
            .await?;
        parse_reply(reply, BAD_PROJECT_REPLY)
    }

    /// Create a thread, with or without a first message, with spec 04.
    pub async fn create_thread(
        &self,
        command_id: &str,
        input: CreateThreadInput,
    ) -> Result<CreateThreadReply, ClientError> {
        let reply = self
            .command(command_id, CREATE_THREAD, create_thread_payload(&input))
            .await?;
        parse_reply(reply, BAD_THREAD_REPLY)
    }

    /// Send a message with the automatic, queue or steer delivery choice.
    pub async fn send_message(
        &self,
        command_id: &str,
        input: SendMessageInput,
    ) -> Result<SendMessageReply, ClientError> {
        let reply = self
            .command(command_id, SEND_MESSAGE, send_message_payload(&input))
            .await?;
        parse_reply(reply, BAD_SEND_REPLY)
    }

    /// Stop a thread with the typed call of spec 04.
    pub async fn stop_thread(
        &self,
        command_id: &str,
        input: StopThreadInput,
    ) -> Result<StopThreadReply, ClientError> {
        let reply = self
            .command(command_id, STOP_THREAD, stop_thread_payload(&input))
            .await?;
        parse_reply(reply, BAD_STOP_REPLY)
    }

    /// Emergency stop a thread with the typed call of spec 13 B23.
    pub async fn emergency_stop(
        &self,
        command_id: &str,
        input: EmergencyStopInput,
    ) -> Result<EmergencyStopReply, ClientError> {
        let reply = self
            .command(command_id, EMERGENCY_STOP, emergency_stop_payload(&input))
            .await?;
        parse_reply(reply, BAD_EMERGENCY_STOP_REPLY)
    }

    /// Change the permission mode of a thread with the typed call of spec 04 B125.
    pub async fn set_thread_permission_mode(
        &self,
        command_id: &str,
        input: SetThreadPermissionModeInput,
    ) -> Result<SetThreadPermissionModeReply, ClientError> {
        let reply = self
            .command(
                command_id,
                SET_THREAD_PERMISSION_MODE,
                set_thread_permission_mode_payload(&input),
            )
            .await?;
        parse_reply(reply, BAD_PERMISSION_MODE_REPLY)
    }

    /// Record a visit to a thread with the typed call of spec 13.
    pub async fn visit_thread(
        &self,
        command_id: &str,
        input: VisitThreadInput,
    ) -> Result<VisitThreadReply, ClientError> {
        let reply = self
            .command(command_id, VISIT_THREAD, visit_thread_payload(&input))
            .await?;
        parse_reply(reply, BAD_VISIT_REPLY)
    }

    /// Mark a thread unread with the typed call of spec 13.
    pub async fn mark_thread_unread(
        &self,
        command_id: &str,
        input: MarkThreadUnreadInput,
    ) -> Result<MarkThreadUnreadReply, ClientError> {
        let reply = self
            .command(
                command_id,
                MARK_THREAD_UNREAD,
                mark_thread_unread_payload(&input),
            )
            .await?;
        parse_reply(reply, BAD_MARK_UNREAD_REPLY)
    }

    /// Answer one approval request with the typed call of spec 12.
    pub async fn answer_approval_request(
        &self,
        command_id: &str,
        input: AnswerApprovalRequestInput,
    ) -> Result<AnswerApprovalRequestReply, ClientError> {
        let reply = self
            .command(
                command_id,
                ANSWER_APPROVAL_REQUEST,
                answer_approval_request_payload(&input),
            )
            .await?;
        parse_reply(reply, BAD_ANSWER_REPLY)
    }

    /// Update the local agent settings with spec 06 and spec 15 B192 to B196.
    pub async fn update_local_agent_settings(
        &self,
        command_id: &str,
        input: LocalAgentSettingsUpdate,
    ) -> Result<LocalAgentSettingsReply, ClientError> {
        let reply = self
            .command(
                command_id,
                LOCAL_AGENT_SETTINGS_UPDATE,
                local_agent_settings_payload(&input),
            )
            .await?;
        parse_reply(reply, BAD_SETTINGS_REPLY)
    }

    /// Send a check request with or without a provider id.
    pub async fn check_request(
        &self,
        command_id: &str,
        input: CheckRequestInput,
    ) -> Result<CheckRequestReply, ClientError> {
        let reply = self
            .command(command_id, CHECK_REQUEST, check_request_payload(&input))
            .await?;
        parse_reply(reply, BAD_CHECK_REPLY)
    }
}

pub(crate) fn project_create_payload(input: &CreateProjectInput) -> Value {
    let mut payload = Map::new();
    insert_text(&mut payload, PAYLOAD_FIELD_PROJECT_ID, &input.project_id);
    insert_text(&mut payload, PAYLOAD_FIELD_TITLE, &input.title);
    insert_text(
        &mut payload,
        PAYLOAD_FIELD_WORKSPACE_ROOT,
        &input.workspace_root,
    );
    payload.insert(
        PAYLOAD_FIELD_CREATE_FOLDER.to_string(),
        Value::Bool(input.create_folder),
    );
    Value::Object(payload)
}

pub(crate) fn create_thread_payload(input: &CreateThreadInput) -> Value {
    let mut payload = Map::new();
    if let Some(thread_id) = &input.thread_id {
        insert_text(&mut payload, PAYLOAD_FIELD_THREAD_ID, thread_id);
    }
    insert_text(&mut payload, PAYLOAD_FIELD_PROJECT_ID, &input.project_id);
    insert_text(&mut payload, PAYLOAD_FIELD_TITLE, &input.title);
    insert_text(&mut payload, PAYLOAD_FIELD_PROVIDER_ID, &input.provider_id);
    insert_text(&mut payload, PAYLOAD_FIELD_MODEL, &input.model);
    insert_text(
        &mut payload,
        PAYLOAD_FIELD_PERMISSION_MODE,
        input.permission_mode.as_str(),
    );
    insert_text(
        &mut payload,
        PAYLOAD_FIELD_WORK_STYLE,
        input.work_style.as_str(),
    );
    if let Some(message) = &input.first_message {
        payload.insert(
            PAYLOAD_FIELD_FIRST_MESSAGE.to_string(),
            first_message_payload(message),
        );
    }
    Value::Object(payload)
}

fn first_message_payload(message: &CreateThreadMessage) -> Value {
    let mut payload = Map::new();
    if let Some(message_id) = &message.message_id {
        insert_text(&mut payload, PAYLOAD_FIELD_MESSAGE_ID, message_id);
    }
    insert_text(&mut payload, PAYLOAD_FIELD_TEXT, &message.text);
    Value::Object(payload)
}

pub(crate) fn send_message_payload(input: &SendMessageInput) -> Value {
    let mut payload = Map::new();
    insert_text(&mut payload, PAYLOAD_FIELD_THREAD_ID, &input.thread_id);
    insert_text(&mut payload, PAYLOAD_FIELD_MESSAGE_ID, &input.message_id);
    insert_text(&mut payload, PAYLOAD_FIELD_TEXT, &input.text);
    insert_text(
        &mut payload,
        PAYLOAD_FIELD_DELIVERY,
        input.delivery.as_str(),
    );
    Value::Object(payload)
}

pub(crate) fn stop_thread_payload(input: &StopThreadInput) -> Value {
    let mut payload = Map::new();
    insert_text(&mut payload, PAYLOAD_FIELD_THREAD_ID, &input.thread_id);
    Value::Object(payload)
}

pub(crate) fn emergency_stop_payload(input: &EmergencyStopInput) -> Value {
    let mut payload = Map::new();
    insert_text(&mut payload, PAYLOAD_FIELD_THREAD_ID, &input.thread_id);
    if let Some(run_id) = &input.run_id {
        insert_text(&mut payload, PAYLOAD_FIELD_RUN_ID, run_id);
    }
    Value::Object(payload)
}

pub(crate) fn set_thread_permission_mode_payload(input: &SetThreadPermissionModeInput) -> Value {
    let mut payload = Map::new();
    insert_text(&mut payload, PAYLOAD_FIELD_THREAD_ID, &input.thread_id);
    insert_text(
        &mut payload,
        PAYLOAD_FIELD_PERMISSION_MODE,
        input.permission_mode.as_str(),
    );
    Value::Object(payload)
}

pub(crate) fn visit_thread_payload(input: &VisitThreadInput) -> Value {
    let mut payload = Map::new();
    insert_text(&mut payload, PAYLOAD_FIELD_THREAD_ID, &input.thread_id);
    insert_text(&mut payload, PAYLOAD_FIELD_VISIT_TIME, &input.visit_time);
    Value::Object(payload)
}

pub(crate) fn mark_thread_unread_payload(input: &MarkThreadUnreadInput) -> Value {
    let mut payload = Map::new();
    insert_text(&mut payload, PAYLOAD_FIELD_THREAD_ID, &input.thread_id);
    Value::Object(payload)
}

pub(crate) fn answer_approval_request_payload(input: &AnswerApprovalRequestInput) -> Value {
    let mut payload = Map::new();
    insert_text(&mut payload, PAYLOAD_FIELD_THREAD_ID, &input.thread_id);
    insert_text(&mut payload, PAYLOAD_FIELD_REQUEST_ID, &input.request_id);
    insert_text(
        &mut payload,
        PAYLOAD_FIELD_APPROVAL_DECISION,
        input.decision.as_str(),
    );
    Value::Object(payload)
}

pub(crate) fn local_agent_settings_payload(input: &LocalAgentSettingsUpdate) -> Value {
    let mut payload = Map::new();
    payload.insert(
        PAYLOAD_FIELD_ENABLED.to_string(),
        Value::Bool(input.enabled),
    );
    if let Some(display_name) = &input.display_name {
        insert_text(&mut payload, PAYLOAD_FIELD_DISPLAY_NAME, display_name);
    }
    insert_text(&mut payload, PAYLOAD_FIELD_EXECUTABLE, &input.executable);
    payload.insert(
        PAYLOAD_FIELD_ARGUMENTS.to_string(),
        Value::Array(
            input
                .arguments
                .iter()
                .map(|argument| Value::String(argument.clone()))
                .collect(),
        ),
    );
    payload.insert(
        PAYLOAD_FIELD_ENVIRONMENT_VARIABLES.to_string(),
        Value::Array(
            input
                .environment_variables
                .iter()
                .map(local_agent_variable_payload)
                .collect(),
        ),
    );
    Value::Object(payload)
}

fn local_agent_variable_payload(variable: &LocalAgentVariable) -> Value {
    let mut payload = Map::new();
    insert_text(&mut payload, PAYLOAD_FIELD_NAME, &variable.name);
    payload.insert(
        PAYLOAD_FIELD_SENSITIVE.to_string(),
        Value::Bool(variable.sensitive),
    );
    if variable.redacted {
        payload.insert(PAYLOAD_FIELD_REDACTED.to_string(), Value::Bool(true));
    } else {
        insert_text(&mut payload, PAYLOAD_FIELD_VALUE, &variable.value);
    }
    Value::Object(payload)
}

pub(crate) fn check_request_payload(input: &CheckRequestInput) -> Value {
    let mut payload = Map::new();
    if let Some(provider_id) = &input.provider_id {
        insert_text(&mut payload, PAYLOAD_FIELD_PROVIDER_ID, provider_id);
    }
    Value::Object(payload)
}

fn insert_text(payload: &mut Map<String, Value>, field: &str, text: &str) {
    payload.insert(field.to_string(), Value::String(text.to_string()));
}

fn parse_reply<T: DeserializeOwned>(value: Value, message: &'static str) -> Result<T, ClientError> {
    serde_json::from_value(value).map_err(|_| ClientError::protocol(message))
}
