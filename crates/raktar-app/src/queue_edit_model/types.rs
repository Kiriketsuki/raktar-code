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
    pub reason: Option<String>,
    pub text: String,
    pub display: String,
}

impl fmt::Debug for QueueEditNotice {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("QueueEditNotice")
            .field("thread_id", &self.thread_id)
            .field("run_id", &self.run_id)
            .field("has_reason", &self.reason.is_some())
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
    ThreadDeleted,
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
    if error_means_unknown_thread(error) {
        return QueueEditOutcome::ThreadDeleted;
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
        key: ThreadTextKey,
    },
    SendEdit {
        command_id: String,
        attempt_id: u64,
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
        reason: Option<String>,
    },
    MoveFocusAfterRemove {
        run_id: String,
        plan: RemoveFocusPlan,
    },
}

impl fmt::Debug for QueueEditAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SetComposerText {
                key,
                persist_unsent,
                focus,
                ..
            } => fmt_set_composer(f, key, *persist_unsent, *focus),
            Self::RestoreSavedUnsent { key, focus } => f
                .debug_struct("RestoreSavedUnsent")
                .field("key", key)
                .field("focus", focus)
                .finish(),
            Self::ClearComposer { key } => {
                f.debug_struct("ClearComposer").field("key", key).finish()
            }
            Self::SendEdit {
                command_id,
                attempt_id,
                thread_id,
                run_id,
                ..
            } => fmt_send_edit(f, command_id, *attempt_id, thread_id, run_id),
            Self::SendRemove {
                command_id,
                thread_id,
                run_id,
            } => fmt_send_remove(f, command_id, thread_id, run_id),
            Self::PushTimedNotice {
                id, kind, reason, ..
            } => f
                .debug_struct("PushTimedNotice")
                .field("id", id)
                .field("kind", kind)
                .field("has_reason", &reason.is_some())
                .finish(),
            Self::MoveFocusAfterRemove { run_id, plan } => f
                .debug_struct("MoveFocusAfterRemove")
                .field("run_id", run_id)
                .field("plan", plan)
                .finish(),
        }
    }
}

fn fmt_set_composer(
    f: &mut fmt::Formatter<'_>,
    key: &ThreadTextKey,
    persist_unsent: bool,
    focus: bool,
) -> fmt::Result {
    f.debug_struct("SetComposerText")
        .field("key", key)
        .field("text", &REDACTED_DEBUG)
        .field("persist_unsent", &persist_unsent)
        .field("focus", &focus)
        .finish()
}

fn fmt_send_edit(
    f: &mut fmt::Formatter<'_>,
    command_id: &str,
    attempt_id: u64,
    thread_id: &str,
    run_id: &str,
) -> fmt::Result {
    f.debug_struct("SendEdit")
        .field("command_id", &command_id)
        .field("attempt_id", &attempt_id)
        .field("thread_id", &thread_id)
        .field("run_id", &run_id)
        .field("text", &REDACTED_DEBUG)
        .finish()
}

fn fmt_send_remove(
    f: &mut fmt::Formatter<'_>,
    command_id: &str,
    thread_id: &str,
    run_id: &str,
) -> fmt::Result {
    f.debug_struct("SendRemove")
        .field("command_id", &command_id)
        .field("thread_id", &thread_id)
        .field("run_id", &run_id)
        .finish()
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

fn error_means_unknown_thread(error: &ClientError) -> bool {
    error
        .refusal()
        .is_some_and(|refusal| refusal.reason == Some(ErrorReason::UnknownThread))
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

#[cfg(test)]
mod tests {
    use raktar_wire::ErrorPayload;
    use serde_json::{Map, json};

    use super::*;
    use crate::queue_edit_model::QueueEditModel;
    use crate::queue_model::QueuedMessageRow;

    #[test]
    fn k7_unknown_thread_edit_reply_ends_edit_without_b50_or_saved_text() {
        let mut details = Map::new();
        details.insert("reason".to_string(), json!("unknown-thread"));
        let unknown_thread = ClientError::server(
            ErrorPayload::new(ErrorTag::NotFound, "thread missing").with_details(details),
        );
        assert_eq!(
            map_edit_reply_error(&unknown_thread, true),
            QueueEditOutcome::ThreadDeleted
        );

        let mut run_details = Map::new();
        run_details.insert("reason".to_string(), json!("unknown-run"));
        let unknown_run = ClientError::server(
            ErrorPayload::new(ErrorTag::NotFound, "run missing").with_details(run_details),
        );
        assert_eq!(
            map_edit_reply_error(&unknown_run, true),
            QueueEditOutcome::Refused {
                reason: "run missing".to_string(),
                left_queue: true,
            }
        );

        let mut model = QueueEditModel::new();
        let key = ThreadTextKey::new("env-1", "t1");
        let row = QueuedMessageRow {
            run_id: "r1".to_string(),
            ordinal: 1,
            message_id: "m1".to_string(),
            maker: "user".to_string(),
            text: "Original".to_string(),
            created_at: None,
            on_hold: false,
        };
        let _ = model.start_edit(key.clone(), &row);
        model.on_text_changed("Typed while deleted");
        let _ = model.submit_edit(true, true, || Ok("cmd-1".to_string()));
        let actions = model.on_edit_reply("cmd-1", 1, QueueEditOutcome::ThreadDeleted, "");
        assert!(!model.is_editing());
        assert!(model.standing_notice("t1").is_none());
        assert_eq!(actions, vec![QueueEditAction::ClearComposer { key }]);
    }
}
