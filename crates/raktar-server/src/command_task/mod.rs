mod action_records;
mod answer_approval;
mod command_build;
mod commit;
mod core_error;
#[cfg(test)]
mod core_error_tests;
mod live;
mod open_items;
mod project_create;
mod provider;
mod provider_activity;
mod provider_approvals;
mod provider_conversation;
mod provider_inputs;
mod reset;
mod run_commands;
mod sensitive_edits;
mod shutdown_approvals;
mod startup_clear;
mod startup_recovery;
mod startup_report;
mod system;
mod task_loop;
#[cfg(feature = "test-support")]
mod test_turn;
mod thread_commands;
mod thread_first_message;
mod types;
mod value_lifecycle;

pub use system::{CommandHandle, CommandSystem};
pub use types::{
    CatalogRowRef, CommandError, CommandOutcome, CommandPayload, CommandReply, CommandRequest,
    CommandSystemError, CommandTaskError, CreateThreadInput, FirstMessageInput, FollowUpOutcome,
    FollowUpResult, LiveEvent, ProviderInputReply, Rejection, RunCommandOutcome, RunCommandReply,
    SettingsSaveOutcome, ThreadCreateOutcome, ThreadCreateReply,
};

pub const COMMAND_INBOX_CAPACITY: usize = 64;
pub const LIVE_SUBSCRIBER_CAPACITY: usize = 256;

const ENVIRONMENT_TARGET_KIND: raktar_store::TargetKind = raktar_store::TargetKind::Project;
pub(crate) const ENVIRONMENT_STREAM_PREFIX: &str = "environment:";
pub(crate) const PROJECT_STREAM_PREFIX: &str = "project:";
pub(crate) const LOCAL_AGENT_SETTINGS_COMMAND_NAME: &str = raktar_wire::LOCAL_AGENT_SETTINGS_UPDATE;
pub(crate) const LOCAL_AGENT_SETTINGS_REPLY_TAG: &str = "local_agent_settings_saved";
const DISPLAY_NAME_FIELD: &str = "display_name";
const SERVER_SETTINGS_SAVED_REPLY_TAG: &str = "server_settings_saved";
const SETTINGS_FILE_NOT_REJECTED_TAG: &str = raktar_wire::SETTINGS_FILE_NOT_REJECTED;
const SETTINGS_FILE_NOT_REJECTED_MESSAGE: &str = "the server holds no rejected settings file";
const PROJECT_CREATED_REPLY_TAG: &str = "project_created";
const THREAD_CREATED_REPLY_TAG: &str = "thread_created";
const THREAD_RENAMED_REPLY_TAG: &str = "thread_renamed";
const THREAD_PERMISSION_MODE_SET_REPLY_TAG: &str = "thread_permission_mode_set";
const THREAD_VISITED_REPLY_TAG: &str = "thread_visited";
const THREAD_MARKED_UNREAD_REPLY_TAG: &str = "thread_marked_unread";
const THREAD_DELETED_REPLY_TAG: &str = "thread_deleted";
const THREAD_RETIRED_REPLY_TAG: &str = "thread_retired";
const BINDING_RULE_SAVED_REPLY_TAG: &str = "binding_rule_saved";
const BINDING_RULE_RESET_REPLY_TAG: &str = "binding_rule_reset";
const BINDING_RULE_FIELD_ACTION: &str = "action";
const BINDING_RULE_FIELD_CHORD: &str = "chord";
const BINDING_RULE_FIELD_CONDITION: &str = "condition";
const BINDING_RULE_EFFECTIVE_FIELD: &str = "effective";
const BINDING_RULE_PROBLEMS_FIELD: &str = "problems";
const BINDING_PROBLEM_FIELD_KIND: &str = "kind";
const BINDING_PROBLEM_FIELD_PLACE: &str = "place";
const BINDING_PROBLEM_FIELD_MESSAGE: &str = "message";
const DISPLAY_NAME_TOO_LONG_TAG: &str = "display-name-too-long";
const DISPLAY_NAME_TOO_LONG_MESSAGE: &str = "display name is too long";
const SETTINGS_FILE_REJECTED_TAG: &str = raktar_wire::SETTINGS_FILE_REJECTED;
const SETTINGS_FILE_REJECTED_MESSAGE: &str = crate::settings_file::SETTINGS_FILE_REJECTED_MESSAGE;
const BINDING_RULE_INVALID_TAG: &str = "keyboard-binding-invalid";
const BINDING_RULE_INVALID_MESSAGE: &str = "keyboard binding fails a save check";
const BINDING_LIST_FULL_TAG: &str = raktar_core::binding_rules::BINDING_LIST_FULL_REASON;
const BINDING_LIST_FULL_MESSAGE: &str = "keyboard binding list is full";
const RETIRE_BLOCKED_TAG: &str = raktar_wire::RETIRE_BLOCKED;
const RETIRE_BLOCKED_IN_FLIGHT_MESSAGE: &str = "the thread cannot retire while a run is active";
const RETIRE_BLOCKED_QUEUED_MESSAGE: &str = "the thread cannot retire while a message is queued";
const RETIRE_BLOCKED_APPROVAL_MESSAGE: &str =
    "the thread cannot retire while an approval request is pending";
const RETIRE_BLOCKED_DEFAULT_MESSAGE: &str = "the thread cannot retire while work is active";
const CORE_REJECTION_TAG: &str = "core-rejection";
const DEFAULT_REJECTION_TAG: &str = "command-rejected";
const DEFAULT_REJECTION_MESSAGE: &str = "command failed a core check";
#[cfg(feature = "test-support")]
const TEST_QUEUE_ACTIONS_COMMAND_NAME: &str = "test.queue_actions";
const FOLLOW_UP_FAILED_TAG: &str = "follow-up-action-failed";
const FOLLOW_UP_UNREADABLE_TAG: &str = "unknown-action-kind";
