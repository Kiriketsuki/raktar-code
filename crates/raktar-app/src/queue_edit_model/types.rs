//! Plain types, B50 table and client error mapping for queued message edits.

use std::fmt;

use raktar_client::{ClientError, ClientErrorKind, FailureReason};
use raktar_wire::{ErrorReason, ErrorTag};

use crate::composer_model::trim_white_space;
use crate::local_state::ThreadTextKey;
use crate::notices::NoticeKind;
use crate::queue_model::RemoveFocusPlan;

const RUN_NOT_QUEUED_REASON: &str = "run-not-queued";
const REDACTED_DEBUG: &str = "[redacted]";

/// The four outcomes of spec 13 B50 when an edited message leaves the queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum B50Outcome {
    UpdateSucceeded,
    TextUnchanged,
    MovedToComposer,
    Dropped,
}

/// Pure decision table of spec 13 B50.
pub fn resolve_b50(
    update_succeeded: bool,
    original_text: &str,
    draft_text: &str,
    saved_composer_text: &str,
) -> B50Outcome {
    if update_succeeded {
        return B50Outcome::UpdateSucceeded;
    }
    if draft_text == original_text {
        return B50Outcome::TextUnchanged;
    }
    let draft_blank = trim_white_space(draft_text).is_empty();
    let prior_empty = trim_white_space(saved_composer_text).is_empty();
    if !draft_blank && prior_empty {
        B50Outcome::MovedToComposer
    } else {
        B50Outcome::Dropped
    }
}

/// Standing notice under the top bar for a refused queue update. Spec 13 E19.
#[derive(Clone, PartialEq, Eq)]
pub struct QueueEditNotice {
    pub thread_id: String,
    pub run_id: String,
    pub text: String,
    pub display: String,
}

impl fmt::Debug for QueueEditNotice {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("QueueEditNotice")
            .field("thread_id", &self.thread_id)
            .field("run_id", &self.run_id)
            .field("text_len", &self.text.len())
            .finish()
    }
}

/// Pure view model of the composer main button while editing a queued message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueueEditButtonState {
    pub label: &'static str,
    pub aria_label: &'static str,
    pub enabled: bool,
    pub disabled_reason: Option<String>,
    pub updating: bool,
}

/// Mapped result of an Edit queued message call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueueEditOutcome {
    Accepted,
    Refused { reason: String, left_queue: bool },
    LostAnswer { reason: String },
}

/// Mapped result of a Remove queued message call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueueRemoveOutcome {
    Accepted,
    ScopeDenied,
    LeftQueue,
    Refused { reason: String },
    LostAnswer { reason: String },
}

/// Map a client error of Edit queued message into a pure outcome.
pub fn map_edit_reply_error(error: &ClientError, connected: bool) -> QueueEditOutcome {
    if is_lost_answer(error, connected) {
        return QueueEditOutcome::LostAnswer {
            reason: error_reason_text(error),
        };
    }
    QueueEditOutcome::Refused {
        reason: error_reason_text(error),
        left_queue: error_means_left_queue(error),
    }
}

/// Map a client error of Remove queued message into a pure outcome.
pub fn map_remove_reply_error(error: &ClientError, connected: bool) -> QueueRemoveOutcome {
    if error
        .refusal()
        .is_some_and(|refusal| refusal.tag == ErrorTag::ScopeDenied)
    {
        return QueueRemoveOutcome::ScopeDenied;
    }
    if is_lost_answer(error, connected) {
        return QueueRemoveOutcome::LostAnswer {
            reason: error_reason_text(error),
        };
    }
    if error_means_left_queue(error) {
        return QueueRemoveOutcome::LeftQueue;
    }
    QueueRemoveOutcome::Refused {
        reason: error_reason_text(error),
    }
}

/// Effects produced by the pure queue edit state machine.
#[derive(Clone, PartialEq, Eq)]
pub enum QueueEditAction {
    SetComposerText {
        key: ThreadTextKey,
        text: String,
        persist_unsent: bool,
        focus: bool,
    },
    RestoreSavedUnsent {
        key: ThreadTextKey,
        focus: bool,
    },
    ClearComposer {
        thread_id: String,
    },
    SendEdit {
        command_id: String,
        thread_id: String,
        run_id: String,
        text: String,
    },
    SendRemove {
        command_id: String,
        thread_id: String,
        run_id: String,
    },
    PushTimedNotice {
        id: String,
        kind: NoticeKind,
        text: String,
    },
    MoveFocusAfterRemove(RemoveFocusPlan),
}

impl fmt::Debug for QueueEditAction {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SetComposerText {
                key,
                persist_unsent,
                focus,
                ..
            } => formatter
                .debug_struct("SetComposerText")
                .field("key", key)
                .field("text", &REDACTED_DEBUG)
                .field("persist_unsent", persist_unsent)
                .field("focus", focus)
                .finish(),
            Self::RestoreSavedUnsent { key, focus } => formatter
                .debug_struct("RestoreSavedUnsent")
                .field("key", key)
                .field("focus", focus)
                .finish(),
            Self::ClearComposer { thread_id } => formatter
                .debug_struct("ClearComposer")
                .field("thread_id", thread_id)
                .finish(),
            Self::SendEdit {
                command_id,
                thread_id,
                run_id,
                ..
            } => formatter
                .debug_struct("SendEdit")
                .field("command_id", command_id)
                .field("thread_id", thread_id)
                .field("run_id", run_id)
                .field("text", &REDACTED_DEBUG)
                .finish(),
            Self::SendRemove {
                command_id,
                thread_id,
                run_id,
            } => formatter
                .debug_struct("SendRemove")
                .field("command_id", command_id)
                .field("thread_id", thread_id)
                .field("run_id", run_id)
                .finish(),
            Self::PushTimedNotice { id, kind, .. } => formatter
                .debug_struct("PushTimedNotice")
                .field("id", id)
                .field("kind", kind)
                .finish(),
            Self::MoveFocusAfterRemove(plan) => formatter
                .debug_tuple("MoveFocusAfterRemove")
                .field(plan)
                .finish(),
        }
    }
}

fn is_lost_answer(error: &ClientError, connected: bool) -> bool {
    if !connected {
        return true;
    }
    matches!(error.kind(), ClientErrorKind::Transport)
        || matches!(
            error.reason(),
            Some(
                FailureReason::NetworkFailure
                    | FailureReason::TimeLimit
                    | FailureReason::ConnectionBreak
                    | FailureReason::NoAnswer
            )
        )
}

fn error_means_left_queue(error: &ClientError) -> bool {
    let Some(refusal) = error.refusal() else {
        return false;
    };
    if refusal.tag == ErrorTag::NotFound {
        return true;
    }
    refusal.reason.is_some_and(
        |reason| matches!(reason, ErrorReason::Other(text) if text == RUN_NOT_QUEUED_REASON),
    )
}

fn error_reason_text(error: &ClientError) -> String {
    let message = error.message().trim();
    if message.is_empty() {
        error.tag().to_string()
    } else {
        message.to_string()
    }
}
