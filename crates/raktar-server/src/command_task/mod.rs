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
const ENVIRONMENT_STREAM_PREFIX: &str = "environment:";
pub(crate) const SET_DISPLAY_NAME_COMMAND_NAME: &str = "environment.set_display_name";
const DISPLAY_NAME_FIELD: &str = "display_name";
const DISPLAY_NAME_SET_REPLY_TAG: &str = "display_name_set";
const DISPLAY_NAME_TOO_LONG_TAG: &str = "display-name-too-long";
const DISPLAY_NAME_TOO_LONG_MESSAGE: &str = "display name is too long";
const CORE_REJECTION_TAG: &str = "core-rejection";
const DEFAULT_REJECTION_TAG: &str = "command-rejected";
const DEFAULT_REJECTION_MESSAGE: &str = "command failed a core check";
#[cfg(feature = "test-support")]
const TEST_QUEUE_ACTIONS_COMMAND_NAME: &str = "test.queue_actions";
const FOLLOW_UP_FAILED_TAG: &str = "follow-up-action-failed";
const FOLLOW_UP_UNREADABLE_TAG: &str = "unknown-action-kind";
