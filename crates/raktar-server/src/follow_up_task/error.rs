use raktar_core::ActionQueueError;
use raktar_messages::MessageError;

use crate::command_task::CommandError;
use crate::store_task::StoreTaskError;
use crate::timestamp::ClockError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FollowUpTaskError {
    Clock(ClockError),
    Store(StoreTaskError),
    Command(CommandError),
    Message(MessageError),
    Queue(ActionQueueError),
    CorruptRow,
    Closed,
}

impl FollowUpTaskError {
    pub fn tag(&self) -> &'static str {
        match self {
            Self::Clock(error) => error.tag(),
            Self::Store(error) => error.tag(),
            Self::Command(error) => error.tag(),
            Self::Message(MessageError::Write(_)) => "message-encode-failed",
            Self::Message(MessageError::Read(_)) => "message-decode-failed",
            Self::Message(_) => "message-decode-failed",
            Self::Queue(error) => queue_error_tag(error),
            Self::CorruptRow => "action-row-invalid",
            Self::Closed => "follow-up-task-closed",
        }
    }

    pub fn message(&self) -> &str {
        match self {
            Self::Clock(error) => error.message(),
            Self::Store(error) => error.message(),
            Self::Command(error) => error.message(),
            Self::Message(_) => "action codec failed",
            Self::Queue(_) => "action queue rule refused the change",
            Self::CorruptRow => "stored follow-up action row is invalid",
            Self::Closed => "follow-up task is closed",
        }
    }
}

pub(super) fn queue_error_tag(error: &ActionQueueError) -> &'static str {
    match error {
        ActionQueueError::ActionNotFound { .. } => "action-not-found",
        ActionQueueError::NotOwner { .. } => "action-owner-mismatch",
        ActionQueueError::InvalidStatus { .. } => "action-status-invalid",
        ActionQueueError::ThreadBusy { .. } => "action-thread-busy",
        ActionQueueError::NotYetAvailable { .. } => "action-not-available",
        ActionQueueError::Overflow => "action-value-overflow",
    }
}
