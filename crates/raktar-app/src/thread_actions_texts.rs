//! Plain texts and error wording for thread rename, delete and row menu actions.

use raktar_client::{ClientError, ClientErrorKind};
use raktar_wire::{ErrorReason, ErrorTag};

pub const MENU_RENAME_LABEL: &str = "Rename";
pub const MENU_DELETE_LABEL: &str = "Delete";
pub const NO_OPERATE_SCOPE_REASON: &str = "This connection cannot change or delete threads.";

pub const RENAME_FIELD_ARIA_LABEL: &str = "Thread title";
pub const RENAME_BLANK_NOTICE_ID: &str = "thread-rename-blank";
pub const RENAME_BLANK_NOTICE_TEXT: &str = "Enter a thread title before saving.";
pub const RENAME_IN_FLIGHT_NOTICE_ID: &str = "thread-rename-in-flight";
pub const RENAME_IN_FLIGHT_NOTICE_TEXT: &str = "A rename is already running for this thread.";
pub const RENAME_DISCONNECTED_NOTICE_ID: &str = "thread-rename-disconnected";
pub const RENAME_DISCONNECTED_NOTICE_TEXT: &str =
    "The thread was not renamed because the connection is not ready.";
pub const RENAME_FAILED_NOTICE_PREFIX: &str = "thread-rename-failed-";

pub const DELETE_DIALOG_TITLE: &str = "Delete thread";
pub const DELETE_DIALOG_CONFIRM_LABEL: &str = "Delete";
pub const DELETE_DISCONNECTED_NOTICE_ID: &str = "thread-delete-disconnected";
pub const DELETE_DISCONNECTED_NOTICE_TEXT: &str =
    "The thread was not deleted because the connection is not ready.";
pub const DELETE_OUTCOME_UNKNOWN_NOTICE_PREFIX: &str = "thread-delete-unknown-";
pub const DELETE_OUTCOME_UNKNOWN_NOTICE_TEXT: &str = "The app got no answer about the delete of this thread. If the thread is still in the list, delete it again.";
pub const DELETE_FAILED_NOTICE_PREFIX: &str = "thread-delete-failed-";
pub const DELETE_NAVIGATION_FAILED_NOTICE_ID: &str = "thread-delete-navigation-failed";

pub const FALLBACK_THREAD_TITLE: &str = "this thread";

const REASON_CONNECTION_LOST: &str = "the connection was lost";
const REASON_CLIENT_STOPPED: &str = "the connection client is not running";
const REASON_BAD_REPLY: &str = "the server reply could not be read";
const REASON_INVALID_TITLE: &str = "the thread title is not valid";
const REASON_INVALID_REQUEST: &str = "the request is not valid";
const REASON_UNKNOWN_THREAD: &str = "the thread no longer exists";
const REASON_CONFLICT: &str = "the thread state changed on the server";
const REASON_UNAUTHENTICATED: &str = "the session is not signed in";
const REASON_UNAVAILABLE: &str = "the server is not available";
const REASON_INTERNAL: &str = "the server had an error";
const REASON_TOO_LARGE: &str = "the request is too long";
const REASON_VERSION: &str = "the app and the server versions do not fit";

/// Confirmation dialog body for spec 09 B25.
pub fn delete_dialog_text(title: &str) -> String {
    let shown = if title.trim().is_empty() {
        FALLBACK_THREAD_TITLE
    } else {
        title.trim()
    };
    format!("Delete \"{shown}\"? This clears its conversation history permanently.")
}

/// Error notice text when a rename command fails under spec 09 B23 and 11 B6.
pub fn rename_failed_notice(reason: &str) -> String {
    format!("Could not rename the thread: {reason}")
}

/// Error notice text when a delete command fails under spec 09 B28.
pub fn delete_failed_notice(reason: &str) -> String {
    format!("Could not delete the thread: {reason}")
}

/// Error notice text when post-delete navigation fails under spec 09 B27 and E12.
pub fn delete_navigation_failed_notice(reason: &str) -> String {
    format!("The thread was deleted, but the next view could not open: {reason}")
}

/// Map a client error from rename or delete into a plain reason string.
pub fn thread_action_error_reason(error: &ClientError, is_rename: bool) -> String {
    if let Some(refusal) = error.refusal() {
        if refusal.tag == ErrorTag::ScopeDenied {
            return NO_OPERATE_SCOPE_REASON.to_string();
        }
        if let Some(reason) = refusal.reason.as_ref()
            && let Some(words) = refusal_reason_words(reason, is_rename)
        {
            return words.to_string();
        }
        return refusal_tag_words(refusal.tag, is_rename).to_string();
    }
    client_kind_words(error.kind(), is_rename).to_string()
}

fn refusal_reason_words(reason: &ErrorReason, is_rename: bool) -> Option<&'static str> {
    match reason {
        ErrorReason::UnknownThread | ErrorReason::NotFound => Some(REASON_UNKNOWN_THREAD),
        ErrorReason::InvalidRequest => Some(if is_rename {
            REASON_INVALID_TITLE
        } else {
            REASON_INVALID_REQUEST
        }),
        ErrorReason::Conflict => Some(REASON_CONFLICT),
        _ => None,
    }
}

fn refusal_tag_words(tag: ErrorTag, is_rename: bool) -> &'static str {
    match tag {
        ErrorTag::ScopeDenied => NO_OPERATE_SCOPE_REASON,
        ErrorTag::NotFound => REASON_UNKNOWN_THREAD,
        ErrorTag::InvalidRequest => {
            if is_rename {
                REASON_INVALID_TITLE
            } else {
                REASON_INVALID_REQUEST
            }
        }
        ErrorTag::Conflict => REASON_CONFLICT,
        ErrorTag::Unauthenticated => REASON_UNAUTHENTICATED,
        ErrorTag::Unavailable => REASON_UNAVAILABLE,
        ErrorTag::InternalError => REASON_INTERNAL,
        ErrorTag::PayloadTooLarge => REASON_TOO_LARGE,
        ErrorTag::VersionUnsupported => REASON_VERSION,
    }
}

fn client_kind_words(kind: &ClientErrorKind, is_rename: bool) -> &'static str {
    match kind {
        ClientErrorKind::Transport => REASON_CONNECTION_LOST,
        ClientErrorKind::Runtime => REASON_CLIENT_STOPPED,
        ClientErrorKind::Protocol => REASON_BAD_REPLY,
        ClientErrorKind::Input => {
            if is_rename {
                REASON_INVALID_TITLE
            } else {
                REASON_INVALID_REQUEST
            }
        }
        ClientErrorKind::Server(_) => REASON_INTERNAL,
    }
}
