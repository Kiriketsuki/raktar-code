use raktar_core::binding_rules::BindingRuleError;
use raktar_core::{
    CoreError, ProjectError, RetireBlocker, RunError, SettingsFileRejected, ThreadError,
};
use raktar_messages::MessageError;

use super::core_error::{
    binding_rule_error_text, core_error_text, project_error_text, rejection_for_command_core,
    rejection_for_provider_core, run_error_text, thread_error_text,
};
use super::types::CommandError;

const CORE_TAG: &str = "core-rejection";
const CORE_MSG: &str = "command failed a core check";
const INVALID_REQ: &str = "invalid-request";
const PROJECT_LIMIT_MSG: &str = "project input is outside its limit";
const THREAD_LIMIT_MSG: &str = "thread input is outside its limit";

fn sample_message_error() -> MessageError {
    MessageError::UnsupportedValueVersion {
        found: 1,
        expected: 2,
    }
}

#[test]
fn core_error_settings_and_provider_variants_keep_exact_text() {
    let cases = [
        (
            CoreError::DisplayNameTooLong {
                units: 10,
                limit: 5,
            },
            "display-name-too-long",
            "display name is too long",
        ),
        (
            CoreError::SettingsFileRejected(SettingsFileRejected),
            raktar_wire::SETTINGS_FILE_REJECTED,
            crate::settings_file::SETTINGS_FILE_REJECTED_MESSAGE,
        ),
        (
            CoreError::SettingsFileNotRejected,
            raktar_wire::SETTINGS_FILE_NOT_REJECTED,
            "the server holds no rejected settings file",
        ),
        (
            CoreError::UnreadableProviderRecord,
            "unreadable-provider-record",
            "the provider record could not be read",
        ),
        (
            CoreError::InvalidLocalAgentSettings,
            "invalid-local-agent-settings",
            "local agent settings are invalid",
        ),
        (
            CoreError::InvalidProviderId,
            "invalid-provider-id",
            "provider id is invalid",
        ),
    ];
    for (error, tag, message) in cases {
        assert_eq!(core_error_text(&error), (tag, message));
    }
}

#[test]
fn core_error_stream_and_message_variants_keep_exact_text() {
    let cases = [
        (
            CoreError::StreamPositionOverflow,
            "stream-position-overflow",
            "the stream position overflowed",
        ),
        (
            CoreError::UnknownEventType("bad".to_string()),
            "unknown-event-type",
            "the event type is not known",
        ),
        (
            CoreError::Message(sample_message_error()),
            "message-error",
            "the message could not be read or written",
        ),
    ];
    for (error, tag, message) in cases {
        assert_eq!(core_error_text(&error), (tag, message));
    }
}

#[test]
fn binding_rule_error_variants_keep_exact_tag_and_message() {
    let invalid = (
        "keyboard-binding-invalid",
        "keyboard binding fails a save check",
    );
    let cases = [
        (
            BindingRuleError::BindingListFull,
            raktar_core::binding_rules::BINDING_LIST_FULL_REASON,
            "keyboard binding list is full",
        ),
        (
            BindingRuleError::ChordOutOfRange { units: 2, limit: 1 },
            invalid.0,
            invalid.1,
        ),
        (
            BindingRuleError::ConditionOutOfRange { units: 2, limit: 1 },
            invalid.0,
            invalid.1,
        ),
        (
            BindingRuleError::UnknownAction {
                action: "x".to_string(),
            },
            invalid.0,
            invalid.1,
        ),
        (
            BindingRuleError::UnknownEventType("x".to_string()),
            CORE_TAG,
            CORE_MSG,
        ),
        (BindingRuleError::MalformedEventPayload, CORE_TAG, CORE_MSG),
        (
            BindingRuleError::Message(sample_message_error()),
            CORE_TAG,
            CORE_MSG,
        ),
    ];
    for (error, tag, message) in cases {
        assert_eq!(binding_rule_error_text(&error), (tag, message));
        assert_eq!(
            core_error_text(&CoreError::BindingRule(error)),
            (tag, message)
        );
    }
}

#[test]
fn project_error_variants_keep_exact_tag_and_message() {
    let cases = [
        (ProjectError::InvalidId, INVALID_REQ, PROJECT_LIMIT_MSG),
        (
            ProjectError::InvalidTitle { units: 2, limit: 1 },
            INVALID_REQ,
            PROJECT_LIMIT_MSG,
        ),
        (
            ProjectError::InvalidWorkspaceRoot,
            INVALID_REQ,
            PROJECT_LIMIT_MSG,
        ),
        (
            ProjectError::ProjectExists,
            "project-exists",
            "the project id already exists",
        ),
        (
            ProjectError::WorkspaceRootTaken,
            "project-workspace-root-taken",
            "another active project uses this workspace root",
        ),
        (ProjectError::MalformedEventPayload, CORE_TAG, CORE_MSG),
        (
            ProjectError::Message(sample_message_error()),
            CORE_TAG,
            CORE_MSG,
        ),
    ];
    for (error, tag, message) in cases {
        assert_eq!(project_error_text(&error), (tag, message));
        assert_eq!(core_error_text(&CoreError::Project(error)), (tag, message));
    }
}

#[test]
fn thread_error_input_and_lookup_variants_keep_exact_text() {
    let cases = [
        (ThreadError::InvalidId, INVALID_REQ, THREAD_LIMIT_MSG),
        (
            ThreadError::InvalidTitle { units: 2, limit: 1 },
            INVALID_REQ,
            THREAD_LIMIT_MSG,
        ),
        (
            ThreadError::InvalidModel { units: 2, limit: 1 },
            INVALID_REQ,
            THREAD_LIMIT_MSG,
        ),
        (ThreadError::InvalidProvider, INVALID_REQ, THREAD_LIMIT_MSG),
        (
            ThreadError::InvalidPermissionMode,
            INVALID_REQ,
            THREAD_LIMIT_MSG,
        ),
        (ThreadError::InvalidWorkStyle, INVALID_REQ, THREAD_LIMIT_MSG),
        (
            ThreadError::ProjectNotFound,
            "unknown-project",
            "the project was not found",
        ),
        (
            ThreadError::ThreadExists,
            "thread-exists",
            "the thread id already exists",
        ),
    ];
    for (error, tag, message) in cases {
        assert_eq!(thread_error_text(&error), (tag, message));
        assert_eq!(core_error_text(&CoreError::Thread(error)), (tag, message));
    }
}

#[test]
fn thread_error_state_and_decode_variants_keep_exact_text() {
    let cases = [
        (
            ThreadError::ThreadNotFound,
            "unknown-thread",
            "the thread was not found",
        ),
        (
            ThreadError::ProviderUnknown,
            "unknown-provider",
            "the configured provider is not known",
        ),
        (
            ThreadError::ProviderDisabled,
            "provider-disabled",
            "the configured provider is disabled",
        ),
        (
            ThreadError::InvalidVisitTime,
            INVALID_REQ,
            "the visit time is not valid",
        ),
        (
            ThreadError::MarkUnreadUnavailable,
            INVALID_REQ,
            "the thread cannot be marked unread",
        ),
        (ThreadError::MalformedEventPayload, CORE_TAG, CORE_MSG),
        (
            ThreadError::Message(sample_message_error()),
            CORE_TAG,
            CORE_MSG,
        ),
    ];
    for (error, tag, message) in cases {
        assert_eq!(thread_error_text(&error), (tag, message));
        assert_eq!(core_error_text(&CoreError::Thread(error)), (tag, message));
    }
}

#[test]
fn run_error_input_and_conflict_variants_keep_exact_text() {
    let cases = [
        (
            RunError::MessageTooLong { units: 2, limit: 1 },
            INVALID_REQ,
            "the message input is not valid",
        ),
        (
            RunError::BlankEditText,
            INVALID_REQ,
            "the edited message text cannot be blank",
        ),
        (
            RunError::InvalidRunState {
                status: "running".to_string(),
            },
            "run-not-queued",
            "the run is not queued",
        ),
        (
            RunError::MessageIdExists,
            "conflict",
            "the message id already exists",
        ),
        (
            RunError::SteerStopReached,
            "conflict",
            "the run is stopping and cannot be steered",
        ),
        (
            RunError::SteerUnavailable,
            "conflict",
            "the provider cannot steer this run",
        ),
    ];
    for (error, tag, message) in cases {
        assert_eq!(run_error_text(&error), (tag, message));
        assert_eq!(core_error_text(&CoreError::Run(error)), (tag, message));
    }
}

#[test]
fn run_error_request_variants_keep_exact_text() {
    let cases = [
        (
            RunError::RequestNotFound,
            "unknown-request",
            "the approval request was not found",
        ),
        (
            RunError::RequestEnded,
            "request-ended",
            "the approval request has ended",
        ),
        (
            RunError::RequestUnavailable,
            "request-unavailable",
            "the approval request has no live answer path",
        ),
    ];
    for (error, tag, message) in cases {
        assert_eq!(run_error_text(&error), (tag, message));
        assert_eq!(core_error_text(&CoreError::Run(error)), (tag, message));
    }
}

#[test]
fn run_error_target_and_internal_variants_keep_exact_text() {
    let cases = [
        (
            RunError::Superseded,
            "superseded",
            "the run is not the current target",
        ),
        (RunError::RunNotFound, "not-found", "the run was not found"),
        (
            RunError::AttemptNotFound,
            "not-found",
            "the run was not found",
        ),
        (
            RunError::MessageNotFound,
            "not-found",
            "the run was not found",
        ),
        (RunError::AttemptNotActive, CORE_TAG, CORE_MSG),
        (RunError::OrdinalOverflow, CORE_TAG, CORE_MSG),
        (RunError::MalformedStartAction, CORE_TAG, CORE_MSG),
        (RunError::ThreadDeleted, CORE_TAG, CORE_MSG),
    ];
    for (error, tag, message) in cases {
        assert_eq!(run_error_text(&error), (tag, message));
        assert_eq!(core_error_text(&CoreError::Run(error)), (tag, message));
    }
}

#[test]
fn retire_blocked_variants_keep_exact_tag_and_message() {
    let cases = [
        (
            RetireBlocker::InFlightRun,
            raktar_wire::RETIRE_BLOCKED,
            "the thread cannot retire while a run is active",
        ),
        (
            RetireBlocker::QueuedMessage,
            raktar_wire::RETIRE_BLOCKED,
            "the thread cannot retire while a message is queued",
        ),
        (
            RetireBlocker::PendingApprovalRequest,
            raktar_wire::RETIRE_BLOCKED,
            "the thread cannot retire while an approval request is pending",
        ),
    ];
    for (blocker, tag, message) in cases {
        let error = CoreError::Run(RunError::RetireBlocked { blocker });
        assert_eq!(core_error_text(&error), (CORE_TAG, CORE_MSG));
        let command_error = CommandError::WorkspaceReady(error.clone());
        assert_eq!(command_error.tag(), CORE_TAG);
        assert_eq!(command_error.message(), CORE_MSG);
        let rejection = rejection_for_command_core(&error);
        assert_eq!(rejection.tag, tag);
        assert_eq!(rejection.message, message);
    }
}

#[test]
fn command_and_provider_helpers_keep_existing_fallbacks() {
    let cmd_rejection = rejection_for_command_core(&CoreError::StreamPositionOverflow);
    assert_eq!(
        (cmd_rejection.tag.as_str(), cmd_rejection.message.as_str()),
        (CORE_TAG, CORE_MSG)
    );
    let other = CoreError::DisplayNameTooLong { units: 2, limit: 1 };
    let provider_other = rejection_for_provider_core(&other);
    assert_eq!(
        (provider_other.tag.as_str(), provider_other.message.as_str()),
        (CORE_TAG, CORE_MSG)
    );
    let provider_invalid = rejection_for_provider_core(&CoreError::InvalidProviderId);
    assert_eq!(provider_invalid.tag, "invalid-provider-id");
    assert_eq!(provider_invalid.message, "provider id is invalid");
}
