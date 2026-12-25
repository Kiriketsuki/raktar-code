//! Mapping from core error enums to wire rejection tags and messages.

use raktar_core::binding_rules::BindingRuleError;
use raktar_core::{CoreError, ProjectError, RetireBlocker, RunError, ThreadError};

use super::types::Rejection;
use super::{
    BINDING_LIST_FULL_MESSAGE, BINDING_LIST_FULL_TAG, BINDING_RULE_INVALID_MESSAGE,
    BINDING_RULE_INVALID_TAG, CORE_REJECTION_TAG, DEFAULT_REJECTION_MESSAGE,
    DISPLAY_NAME_TOO_LONG_MESSAGE, DISPLAY_NAME_TOO_LONG_TAG, RETIRE_BLOCKED_APPROVAL_MESSAGE,
    RETIRE_BLOCKED_IN_FLIGHT_MESSAGE, RETIRE_BLOCKED_QUEUED_MESSAGE, RETIRE_BLOCKED_TAG,
    SETTINGS_FILE_NOT_REJECTED_MESSAGE, SETTINGS_FILE_NOT_REJECTED_TAG,
    SETTINGS_FILE_REJECTED_MESSAGE, SETTINGS_FILE_REJECTED_TAG,
};

pub(super) const INVALID_REQUEST_TAG: &str = "invalid-request";
pub(super) const PROJECT_INVALID_REQUEST_MESSAGE: &str = "project input is outside its limit";
pub(super) const PROJECT_EXISTS_TAG: &str = "project-exists";
pub(super) const PROJECT_EXISTS_MESSAGE: &str = "the project id already exists";
pub(super) const WORKSPACE_ROOT_TAKEN_TAG: &str = "project-workspace-root-taken";
pub(super) const WORKSPACE_ROOT_TAKEN_MESSAGE: &str =
    "another active project uses this workspace root";

pub(super) const THREAD_INVALID_REQUEST_MESSAGE: &str = "thread input is outside its limit";
pub(super) const UNKNOWN_PROJECT_TAG: &str = "unknown-project";
pub(super) const UNKNOWN_PROJECT_MESSAGE: &str = "the project was not found";
pub(super) const THREAD_EXISTS_TAG: &str = "thread-exists";
pub(super) const THREAD_EXISTS_MESSAGE: &str = "the thread id already exists";
pub(super) const UNKNOWN_THREAD_TAG: &str = "unknown-thread";
pub(super) const UNKNOWN_THREAD_MESSAGE: &str = "the thread was not found";
pub(super) const UNKNOWN_PROVIDER_TAG: &str = "unknown-provider";
pub(super) const UNKNOWN_PROVIDER_MESSAGE: &str = "the configured provider is not known";
pub(super) const PROVIDER_DISABLED_TAG: &str = "provider-disabled";
pub(super) const PROVIDER_DISABLED_MESSAGE: &str = "the configured provider is disabled";

const UNREADABLE_PROVIDER_RECORD_TAG: &str = "unreadable-provider-record";
const UNREADABLE_PROVIDER_RECORD_MESSAGE: &str = "the provider record could not be read";
const INVALID_LOCAL_AGENT_SETTINGS_TAG: &str = "invalid-local-agent-settings";
const INVALID_LOCAL_AGENT_SETTINGS_MESSAGE: &str = "local agent settings are invalid";
const INVALID_PROVIDER_ID_TAG: &str = "invalid-provider-id";
const INVALID_PROVIDER_ID_MESSAGE: &str = "provider id is invalid";
const STREAM_POSITION_OVERFLOW_TAG: &str = "stream-position-overflow";
const STREAM_POSITION_OVERFLOW_MESSAGE: &str = "the stream position overflowed";
const UNKNOWN_EVENT_TYPE_TAG: &str = "unknown-event-type";
const UNKNOWN_EVENT_TYPE_MESSAGE: &str = "the event type is not known";
const MESSAGE_ERROR_TAG: &str = "message-error";
const MESSAGE_ERROR_MESSAGE: &str = "the message could not be read or written";

const VISIT_TIME_INVALID_MESSAGE: &str = "the visit time is not valid";
const MARK_UNREAD_UNAVAILABLE_MESSAGE: &str = "the thread cannot be marked unread";
const MESSAGE_INPUT_INVALID_MESSAGE: &str = "the message input is not valid";
const BLANK_EDIT_TEXT_MESSAGE: &str = "the edited message text cannot be blank";
const RUN_NOT_QUEUED_TAG: &str = "run-not-queued";
const RUN_NOT_QUEUED_MESSAGE: &str = "the run is not queued";
const CONFLICT_TAG: &str = "conflict";
const MESSAGE_ID_EXISTS_MESSAGE: &str = "the message id already exists";
const STEER_STOP_REACHED_MESSAGE: &str = "the run is stopping and cannot be steered";
const STEER_UNAVAILABLE_MESSAGE: &str = "the provider cannot steer this run";
const UNKNOWN_REQUEST_TAG: &str = "unknown-request";
const UNKNOWN_REQUEST_MESSAGE: &str = "the approval request was not found";
const REQUEST_ENDED_TAG: &str = "request-ended";
const REQUEST_ENDED_MESSAGE: &str = "the approval request has ended";
const REQUEST_UNAVAILABLE_TAG: &str = "request-unavailable";
const REQUEST_UNAVAILABLE_MESSAGE: &str = "the approval request has no live answer path";
const SUPERSEDED_TAG: &str = "superseded";
const SUPERSEDED_MESSAGE: &str = "the run is not the current target";
const NOT_FOUND_TAG: &str = "not-found";
const RUN_NOT_FOUND_MESSAGE: &str = "the run was not found";

/// Map any core error to its canonical tag and message.
pub(super) fn core_error_text(error: &CoreError) -> (&'static str, &'static str) {
    match error {
        CoreError::DisplayNameTooLong { .. } => {
            (DISPLAY_NAME_TOO_LONG_TAG, DISPLAY_NAME_TOO_LONG_MESSAGE)
        }
        CoreError::SettingsFileRejected(_) => {
            (SETTINGS_FILE_REJECTED_TAG, SETTINGS_FILE_REJECTED_MESSAGE)
        }
        CoreError::SettingsFileNotRejected => (
            SETTINGS_FILE_NOT_REJECTED_TAG,
            SETTINGS_FILE_NOT_REJECTED_MESSAGE,
        ),
        CoreError::UnreadableProviderRecord => (
            UNREADABLE_PROVIDER_RECORD_TAG,
            UNREADABLE_PROVIDER_RECORD_MESSAGE,
        ),
        CoreError::InvalidLocalAgentSettings => (
            INVALID_LOCAL_AGENT_SETTINGS_TAG,
            INVALID_LOCAL_AGENT_SETTINGS_MESSAGE,
        ),
        CoreError::InvalidProviderId => (INVALID_PROVIDER_ID_TAG, INVALID_PROVIDER_ID_MESSAGE),
        CoreError::BindingRule(error) => binding_rule_error_text(error),
        CoreError::Project(error) => project_error_text(error),
        CoreError::Thread(error) => thread_error_text(error),
        CoreError::StreamPositionOverflow => (
            STREAM_POSITION_OVERFLOW_TAG,
            STREAM_POSITION_OVERFLOW_MESSAGE,
        ),
        CoreError::UnknownEventType(_) => (UNKNOWN_EVENT_TYPE_TAG, UNKNOWN_EVENT_TYPE_MESSAGE),
        CoreError::Message(_) => (MESSAGE_ERROR_TAG, MESSAGE_ERROR_MESSAGE),
        CoreError::Run(error) => run_error_text(error),
    }
}

/// Map a binding rule error to its canonical tag and message.
pub(super) fn binding_rule_error_text(error: &BindingRuleError) -> (&'static str, &'static str) {
    match error {
        BindingRuleError::BindingListFull => (BINDING_LIST_FULL_TAG, BINDING_LIST_FULL_MESSAGE),
        BindingRuleError::ChordOutOfRange { .. }
        | BindingRuleError::ConditionOutOfRange { .. }
        | BindingRuleError::UnknownAction { .. } => {
            (BINDING_RULE_INVALID_TAG, BINDING_RULE_INVALID_MESSAGE)
        }
        BindingRuleError::UnknownEventType(_)
        | BindingRuleError::MalformedEventPayload
        | BindingRuleError::Message(_) => (CORE_REJECTION_TAG, DEFAULT_REJECTION_MESSAGE),
    }
}

/// Map a project error to its canonical tag and message.
pub(super) fn project_error_text(error: &ProjectError) -> (&'static str, &'static str) {
    match error {
        ProjectError::InvalidId
        | ProjectError::InvalidTitle { .. }
        | ProjectError::InvalidWorkspaceRoot => {
            (INVALID_REQUEST_TAG, PROJECT_INVALID_REQUEST_MESSAGE)
        }
        ProjectError::ProjectExists => (PROJECT_EXISTS_TAG, PROJECT_EXISTS_MESSAGE),
        ProjectError::WorkspaceRootTaken => {
            (WORKSPACE_ROOT_TAKEN_TAG, WORKSPACE_ROOT_TAKEN_MESSAGE)
        }
        ProjectError::MalformedEventPayload | ProjectError::Message(_) => {
            (CORE_REJECTION_TAG, DEFAULT_REJECTION_MESSAGE)
        }
    }
}

/// Map a thread error to its canonical tag and message.
pub(super) fn thread_error_text(error: &ThreadError) -> (&'static str, &'static str) {
    match error {
        ThreadError::InvalidId
        | ThreadError::InvalidTitle { .. }
        | ThreadError::InvalidModel { .. }
        | ThreadError::InvalidProvider
        | ThreadError::InvalidPermissionMode
        | ThreadError::InvalidWorkStyle => (INVALID_REQUEST_TAG, THREAD_INVALID_REQUEST_MESSAGE),
        ThreadError::ProjectNotFound => (UNKNOWN_PROJECT_TAG, UNKNOWN_PROJECT_MESSAGE),
        ThreadError::ThreadExists => (THREAD_EXISTS_TAG, THREAD_EXISTS_MESSAGE),
        ThreadError::ThreadNotFound => (UNKNOWN_THREAD_TAG, UNKNOWN_THREAD_MESSAGE),
        ThreadError::ProviderUnknown => (UNKNOWN_PROVIDER_TAG, UNKNOWN_PROVIDER_MESSAGE),
        ThreadError::ProviderDisabled => (PROVIDER_DISABLED_TAG, PROVIDER_DISABLED_MESSAGE),
        ThreadError::InvalidVisitTime => (INVALID_REQUEST_TAG, VISIT_TIME_INVALID_MESSAGE),
        ThreadError::MarkUnreadUnavailable => {
            (INVALID_REQUEST_TAG, MARK_UNREAD_UNAVAILABLE_MESSAGE)
        }
        ThreadError::MalformedEventPayload | ThreadError::Message(_) => {
            (CORE_REJECTION_TAG, DEFAULT_REJECTION_MESSAGE)
        }
    }
}

/// Map a run error to its canonical tag and message.
pub(super) fn run_error_text(error: &RunError) -> (&'static str, &'static str) {
    match error {
        RunError::MessageTooLong { .. } => (INVALID_REQUEST_TAG, MESSAGE_INPUT_INVALID_MESSAGE),
        RunError::BlankEditText => (INVALID_REQUEST_TAG, BLANK_EDIT_TEXT_MESSAGE),
        RunError::InvalidRunState { .. } => (RUN_NOT_QUEUED_TAG, RUN_NOT_QUEUED_MESSAGE),
        RunError::MessageIdExists => (CONFLICT_TAG, MESSAGE_ID_EXISTS_MESSAGE),
        RunError::SteerStopReached => (CONFLICT_TAG, STEER_STOP_REACHED_MESSAGE),
        RunError::SteerUnavailable => (CONFLICT_TAG, STEER_UNAVAILABLE_MESSAGE),
        RunError::RequestNotFound => (UNKNOWN_REQUEST_TAG, UNKNOWN_REQUEST_MESSAGE),
        RunError::RequestEnded => (REQUEST_ENDED_TAG, REQUEST_ENDED_MESSAGE),
        RunError::RequestUnavailable => (REQUEST_UNAVAILABLE_TAG, REQUEST_UNAVAILABLE_MESSAGE),
        RunError::Superseded => (SUPERSEDED_TAG, SUPERSEDED_MESSAGE),
        RunError::RunNotFound | RunError::AttemptNotFound | RunError::MessageNotFound => {
            (NOT_FOUND_TAG, RUN_NOT_FOUND_MESSAGE)
        }
        RunError::RetireBlocked { blocker } => retire_blocked_text(*blocker),
        RunError::AttemptNotActive
        | RunError::OrdinalOverflow
        | RunError::MalformedStartAction
        | RunError::ThreadDeleted => (CORE_REJECTION_TAG, DEFAULT_REJECTION_MESSAGE),
    }
}

fn retire_blocked_text(blocker: RetireBlocker) -> (&'static str, &'static str) {
    let message = match blocker {
        RetireBlocker::InFlightRun => RETIRE_BLOCKED_IN_FLIGHT_MESSAGE,
        RetireBlocker::QueuedMessage => RETIRE_BLOCKED_QUEUED_MESSAGE,
        RetireBlocker::PendingApprovalRequest => RETIRE_BLOCKED_APPROVAL_MESSAGE,
    };
    (RETIRE_BLOCKED_TAG, message)
}

/// Build the command commit rejection for a core error.
pub(super) fn rejection_for_command_core(error: &CoreError) -> Rejection {
    let (tag, message) = match error {
        CoreError::DisplayNameTooLong { .. }
        | CoreError::SettingsFileRejected(_)
        | CoreError::SettingsFileNotRejected
        | CoreError::BindingRule(_)
        | CoreError::Project(_)
        | CoreError::Thread(_)
        | CoreError::Run(RunError::RetireBlocked { .. }) => core_error_text(error),
        CoreError::UnreadableProviderRecord
        | CoreError::InvalidLocalAgentSettings
        | CoreError::InvalidProviderId
        | CoreError::StreamPositionOverflow
        | CoreError::UnknownEventType(_)
        | CoreError::Message(_)
        | CoreError::Run(_) => (CORE_REJECTION_TAG, DEFAULT_REJECTION_MESSAGE),
    };
    Rejection::new(tag, message)
}

/// Build the provider settings rejection for a core error.
pub(super) fn rejection_for_provider_core(error: &CoreError) -> Rejection {
    let (tag, message) = match error {
        CoreError::SettingsFileRejected(_)
        | CoreError::InvalidLocalAgentSettings
        | CoreError::InvalidProviderId => core_error_text(error),
        CoreError::DisplayNameTooLong { .. }
        | CoreError::SettingsFileNotRejected
        | CoreError::UnreadableProviderRecord
        | CoreError::BindingRule(_)
        | CoreError::Project(_)
        | CoreError::Thread(_)
        | CoreError::StreamPositionOverflow
        | CoreError::UnknownEventType(_)
        | CoreError::Message(_)
        | CoreError::Run(_) => (CORE_REJECTION_TAG, DEFAULT_REJECTION_MESSAGE),
    };
    Rejection::new(tag, message)
}
