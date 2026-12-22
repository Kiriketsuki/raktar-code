mod commit;
mod live;
mod system;
mod task_loop;
mod types;

pub use system::{CommandHandle, CommandSystem};
pub use types::{
    CommandError, CommandOutcome, CommandPayload, CommandReply, CommandRequest, CommandSystemError,
    CommandTaskError, FollowUpOutcome, FollowUpResult, LiveEvent, Rejection,
};

pub const COMMAND_INBOX_CAPACITY: usize = 64;
pub const LIVE_SUBSCRIBER_CAPACITY: usize = 256;

const ENVIRONMENT_TARGET_KIND: raktar_store::TargetKind = raktar_store::TargetKind::Project;
pub(crate) const ENVIRONMENT_STREAM_PREFIX: &str = "environment:";
const DISPLAY_NAME_FIELD: &str = "display_name";
const SERVER_SETTINGS_SAVED_REPLY_TAG: &str = "server_settings_saved";
const KEYBOARD_BINDING_SAVED_REPLY_TAG: &str = "keyboard_binding_saved";
const KEYBOARD_BINDING_RESET_REPLY_TAG: &str = "keyboard_binding_reset";
const KEYBOARD_BINDING_FIELD_ACTION: &str = "action";
const KEYBOARD_BINDING_FIELD_CHORD: &str = "chord";
const KEYBOARD_BINDING_FIELD_CONDITION: &str = "condition";
const DISPLAY_NAME_TOO_LONG_TAG: &str = "display-name-too-long";
const DISPLAY_NAME_TOO_LONG_MESSAGE: &str = "display name is too long";
const KEYBOARD_BINDING_INVALID_TAG: &str = "keyboard-binding-invalid";
const KEYBOARD_BINDING_INVALID_MESSAGE: &str =
    "keyboard binding needs a non-empty action and chord";
const CORE_REJECTION_TAG: &str = "core-rejection";
const DEFAULT_REJECTION_TAG: &str = "command-rejected";
const DEFAULT_REJECTION_MESSAGE: &str = "command failed a core check";
#[cfg(feature = "test-support")]
const TEST_QUEUE_ACTIONS_COMMAND_NAME: &str = "test.queue_actions";
const FOLLOW_UP_FAILED_TAG: &str = "follow-up-action-failed";
const FOLLOW_UP_UNREADABLE_TAG: &str = "unknown-action-kind";
