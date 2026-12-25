use raktar_core::binding_rules::{BindingRule, BindingRuleError};
use raktar_core::{CoreError, ProjectError, Reply, RunError, RunReply, ThreadError};
use raktar_messages::{Event, MessageError};
use raktar_store::{StoreError, TargetKind};

use super::super::store_task::StoreTaskError;
use super::super::timestamp::ClockError;
use crate::follow_up_task::FollowUpTaskError;
use crate::thread_parts::ThreadProjection;
use crate::value_records::ValueRecordError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FirstMessageInput {
    pub message_id: Option<String>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandPayload {
    SaveServerSettings {
        display_name: Option<String>,
    },
    ResetServerSettings,
    SaveBindingRule {
        binding: BindingRule,
        replaced_binding: Option<BindingRule>,
    },
    ResetBindingRule {
        default_binding: BindingRule,
        replaced_binding: BindingRule,
    },
    CreateProject {
        title: String,
        workspace_root: String,
        create_folder: bool,
    },
    CreateThread {
        project_id: String,
        title: String,
        provider: String,
        model: String,
        permission_mode: String,
        work_style: String,
        first_message: Option<FirstMessageInput>,
    },
    RenameThread {
        title: String,
    },
    DeleteThread,
    RetireThread,
    SetThreadPermissionMode {
        permission_mode: String,
    },
    VisitThread {
        visit_time: String,
    },
    MarkThreadUnread,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreateThreadInput<'a> {
    pub command_id: &'a str,
    pub thread_id: Option<&'a str>,
    pub project_id: &'a str,
    pub title: &'a str,
    pub provider: &'a str,
    pub model: &'a str,
    pub permission_mode: &'a str,
    pub work_style: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandRequest {
    pub command_id: String,
    pub command_name: String,
    pub target_kind: TargetKind,
    pub target: String,
    pub payload: CommandPayload,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rejection {
    pub tag: String,
    pub message: String,
}

impl Rejection {
    pub(super) fn new(tag: &str, message: &str) -> Self {
        Self {
            tag: tag.to_string(),
            message: message.to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandOutcome {
    Accepted { reply: Box<Reply>, cursor: i64 },
    Rejected { rejection: Rejection, cursor: i64 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandReply {
    pub outcome: CommandOutcome,
    pub repeat: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ThreadCreateOutcome {
    Accepted {
        thread_id: String,
        projection: Box<ThreadProjection>,
        cursor: i64,
    },
    Rejected {
        rejection: Rejection,
        cursor: i64,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadCreateReply {
    pub outcome: ThreadCreateOutcome,
    pub repeat: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunCommandOutcome {
    Accepted { reply: RunReply, cursor: i64 },
    Rejected { rejection: Rejection, cursor: i64 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunCommandReply {
    pub outcome: RunCommandOutcome,
    pub repeat: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingsSaveOutcome {
    Saved(raktar_messages::LocalAgentSettings),
    Rejected(Rejection),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveEvent {
    pub sequence: i64,
    pub event: Event,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CatalogRowRef {
    Project(String),
    Thread(String),
}

pub(crate) type CatalogRowHintMap = std::collections::BTreeMap<i64, Vec<CatalogRowRef>>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FollowUpOutcome {
    Succeeded,
    Failed(String),
    Cancelled(String),
    Unreadable(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FollowUpResult {
    pub action_id: String,
    pub thread_id: String,
    pub kind: String,
    pub outcome: FollowUpOutcome,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderInputReply {
    Accepted,
    Refused,
    CommitFailed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandError {
    Conflict,
    Clock(ClockError),
    Encode(MessageError),
    Decode(MessageError),
    MissingStoredReply,
    UnknownStoredReply,
    Store(StoreTaskError),
    ValueRecord(ValueRecordError),
    WorkspaceReady(CoreError),
    NumberRange,
    TaskClosed,
}

impl CommandError {
    pub fn tag(&self) -> &'static str {
        match self {
            Self::Conflict => "conflict",
            Self::Clock(error) => error.tag(),
            Self::Encode(_) => "message-encode-failed",
            Self::Decode(_) => "message-decode-failed",
            Self::MissingStoredReply => "stored-reply-missing",
            Self::UnknownStoredReply => "unknown-stored-reply",
            Self::Store(error) => error.tag(),
            Self::ValueRecord(error) => error.tag(),
            Self::WorkspaceReady(error) => core_error_text(error).0,
            Self::NumberRange => "value-out-of-range",
            Self::TaskClosed => "command-task-closed",
        }
    }

    pub fn message(&self) -> &str {
        match self {
            Self::Conflict => "command id belongs to another target",
            Self::Clock(error) => error.message(),
            Self::Encode(_) => "could not encode a core message",
            Self::Decode(_) => "could not decode a stored core message",
            Self::MissingStoredReply => "stored command reply is missing",
            Self::UnknownStoredReply => "stored command reply is not a known variant",
            Self::Store(error) => error.message(),
            Self::ValueRecord(error) => error.message(),
            Self::WorkspaceReady(error) => core_error_text(error).1,
            Self::NumberRange => "a numeric value is out of range",
            Self::TaskClosed => "command task is closed",
        }
    }
}

fn core_error_text(error: &CoreError) -> (&'static str, &'static str) {
    match error {
        CoreError::DisplayNameTooLong { .. } => {
            ("display-name-too-long", "display name is too long")
        }
        CoreError::SettingsFileRejected(_) => (
            raktar_wire::SETTINGS_FILE_REJECTED,
            crate::settings_file::SETTINGS_FILE_REJECTED_MESSAGE,
        ),
        CoreError::SettingsFileNotRejected => (
            raktar_wire::SETTINGS_FILE_NOT_REJECTED,
            "the server holds no rejected settings file",
        ),
        CoreError::UnreadableProviderRecord => (
            "unreadable-provider-record",
            "the provider record could not be read",
        ),
        CoreError::InvalidLocalAgentSettings => (
            "invalid-local-agent-settings",
            "local agent settings are invalid",
        ),
        CoreError::InvalidProviderId => ("invalid-provider-id", "provider id is invalid"),
        CoreError::BindingRule(error) => binding_rule_error_text(error),
        CoreError::Project(error) => project_error_text(error),
        CoreError::Thread(error) => thread_error_text(error),
        CoreError::StreamPositionOverflow => {
            ("stream-position-overflow", "the stream position overflowed")
        }
        CoreError::UnknownEventType(_) => ("unknown-event-type", "the event type is not known"),
        CoreError::Message(_) => ("message-error", "the message could not be read or written"),
        CoreError::Run(error) => run_error_text(error),
    }
}

fn binding_rule_error_text(error: &BindingRuleError) -> (&'static str, &'static str) {
    match error {
        BindingRuleError::BindingListFull => (
            raktar_core::binding_rules::BINDING_LIST_FULL_REASON,
            "keyboard binding list is full",
        ),
        BindingRuleError::ChordOutOfRange { .. }
        | BindingRuleError::ConditionOutOfRange { .. }
        | BindingRuleError::UnknownAction { .. } => (
            "keyboard-binding-invalid",
            "keyboard binding fails a save check",
        ),
        _ => ("core-rejection", "command failed a core check"),
    }
}

fn project_error_text(error: &ProjectError) -> (&'static str, &'static str) {
    match error {
        ProjectError::InvalidId
        | ProjectError::InvalidTitle { .. }
        | ProjectError::InvalidWorkspaceRoot => {
            ("invalid-request", "project input is outside its limit")
        }
        ProjectError::ProjectExists => ("project-exists", "the project id already exists"),
        ProjectError::WorkspaceRootTaken => (
            "project-workspace-root-taken",
            "another active project uses this workspace root",
        ),
        ProjectError::MalformedEventPayload | ProjectError::Message(_) => {
            ("core-rejection", "command failed a core check")
        }
    }
}

fn thread_error_text(error: &ThreadError) -> (&'static str, &'static str) {
    match error {
        ThreadError::InvalidId
        | ThreadError::InvalidTitle { .. }
        | ThreadError::InvalidModel { .. }
        | ThreadError::InvalidProvider
        | ThreadError::InvalidPermissionMode
        | ThreadError::InvalidWorkStyle => ("invalid-request", "thread input is outside its limit"),
        ThreadError::ProjectNotFound => ("unknown-project", "the project was not found"),
        ThreadError::ThreadExists => ("thread-exists", "the thread id already exists"),
        ThreadError::ThreadNotFound => ("unknown-thread", "the thread was not found"),
        ThreadError::ProviderUnknown => {
            ("unknown-provider", "the configured provider is not known")
        }
        ThreadError::ProviderDisabled => {
            ("provider-disabled", "the configured provider is disabled")
        }
        ThreadError::InvalidVisitTime => ("invalid-request", "the visit time is not valid"),
        ThreadError::MarkUnreadUnavailable => {
            ("invalid-request", "the thread cannot be marked unread")
        }
        ThreadError::MalformedEventPayload | ThreadError::Message(_) => {
            ("core-rejection", "command failed a core check")
        }
    }
}

fn run_error_text(error: &RunError) -> (&'static str, &'static str) {
    match error {
        RunError::MessageTooLong { .. } => ("invalid-request", "the message input is not valid"),
        RunError::BlankEditText => ("invalid-request", "the edited message text cannot be blank"),
        RunError::InvalidRunState { .. } => ("run-not-queued", "the run is not queued"),
        RunError::MessageIdExists => ("conflict", "the message id already exists"),
        RunError::SteerStopReached => ("conflict", "the run is stopping and cannot be steered"),
        RunError::SteerUnavailable => ("conflict", "the provider cannot steer this run"),
        RunError::RequestNotFound => ("unknown-request", "the approval request was not found"),
        RunError::RequestEnded => ("request-ended", "the approval request has ended"),
        RunError::RequestUnavailable => (
            "request-unavailable",
            "the approval request has no live answer path",
        ),
        RunError::Superseded => ("superseded", "the run is not the current target"),
        RunError::RunNotFound | RunError::AttemptNotFound | RunError::MessageNotFound => {
            ("not-found", "the run was not found")
        }
        _ => ("core-rejection", "command failed a core check"),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandSystemError {
    Store(StoreError),
    Replay(CoreError),
    Recovery(CoreError),
    Clock(ClockError),
    FollowUp(FollowUpTaskError),
    Command(CommandError),
}

impl CommandSystemError {
    pub fn tag(&self) -> &'static str {
        match self {
            Self::Store(_) => "database-read-failed",
            Self::Replay(_) => "state-replay-failed",
            Self::Recovery(_) => "startup-recovery-failed",
            Self::Clock(error) => error.tag(),
            Self::FollowUp(error) => error.tag(),
            Self::Command(error) => error.tag(),
        }
    }

    pub fn message(&self) -> &str {
        match self {
            Self::Store(_) => "could not read stored events",
            Self::Replay(_) => "stored events could not be replayed",
            Self::Recovery(_) => "the runs in flight could not be recovered",
            Self::Clock(error) => error.message(),
            Self::FollowUp(error) => error.message(),
            Self::Command(error) => error.message(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandTaskError {
    StateApply {
        command_id: String,
        error: CoreError,
    },
}

impl CommandTaskError {
    pub fn tag(&self) -> &'static str {
        "state-apply-failed"
    }

    pub fn message(&self) -> &'static str {
        "committed event could not be applied to decision state"
    }

    pub fn command_id(&self) -> &str {
        match self {
            Self::StateApply { command_id, .. } => command_id,
        }
    }

    pub fn core_error_kind(&self) -> &'static str {
        match self {
            Self::StateApply { error, .. } => match error {
                CoreError::DisplayNameTooLong { .. } => "display-name-too-long",
                CoreError::SettingsFileRejected(_) => raktar_wire::SETTINGS_FILE_REJECTED,
                CoreError::SettingsFileNotRejected => raktar_wire::SETTINGS_FILE_NOT_REJECTED,
                CoreError::UnreadableProviderRecord => "unreadable-provider-record",
                CoreError::InvalidLocalAgentSettings => "invalid-local-agent-settings",
                CoreError::InvalidProviderId => "invalid-provider-id",
                CoreError::BindingRule(error) => binding_rule_error_kind(error),
                CoreError::Project(_) => "project-error",
                CoreError::Thread(_) => "thread-error",
                CoreError::StreamPositionOverflow => "stream-position-overflow",
                CoreError::UnknownEventType(_) => "unknown-event-type",
                CoreError::Message(_) => "message-error",
                CoreError::Run(_) => "run-error",
            },
        }
    }
}

fn binding_rule_error_kind(error: &BindingRuleError) -> &'static str {
    match error {
        BindingRuleError::ChordOutOfRange { .. } => "binding-rule-chord-out-of-range",
        BindingRuleError::ConditionOutOfRange { .. } => "binding-rule-condition-out-of-range",
        BindingRuleError::UnknownAction { .. } => "binding-rule-unknown-action",
        BindingRuleError::BindingListFull => "binding-rule-list-full",
        BindingRuleError::UnknownEventType(_) => "binding-rule-unknown-event-type",
        BindingRuleError::MalformedEventPayload => "binding-rule-malformed-event-payload",
        BindingRuleError::Message(_) => "message-error",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_ready_error_uses_inner_core_error_tag_and_message() {
        let error = CommandError::WorkspaceReady(CoreError::Run(RunError::RunNotFound));
        assert_eq!(error.tag(), "not-found");
        assert_eq!(error.message(), "the run was not found");
        let error = CommandError::WorkspaceReady(CoreError::Thread(ThreadError::InvalidId));
        assert_eq!(error.tag(), "invalid-request");
        assert_eq!(error.message(), "thread input is outside its limit");
    }
}
