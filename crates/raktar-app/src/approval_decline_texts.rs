//! User-facing texts for approval declines and composer notes of spec 12 B23, B26, E12 and B36.

pub const COMPOSER_APPROVAL_NOTE_ID: &str = "composer-approval-note";
pub const COMPOSER_APPROVAL_NOTE_ONE: &str =
    "Sending a message declines the waiting request and gives the agent a new direction.";
pub const COMPOSER_APPROVAL_NOTE_MANY: &str =
    "Sending a message declines the waiting requests and gives the agent a new direction.";
pub const DECLINE_STOPPED_NOTICE_ID: &str = "approval-decline-stopped";
pub const DECLINE_REQUEST_ENDED_TEXT: &str =
    "The message was not sent because a waiting request already ended.";
pub const DECLINE_RUN_STOPPED_TEXT: &str = "The message was not sent because the run was stopped.";
pub const DECLINE_MODE_CHANGED_TEXT: &str =
    "The message was not sent because the permission mode changed.";
pub const DECLINE_UNAVAILABLE_TEXT: &str =
    "The message was not sent because a waiting request has no live answer path.";
pub const DECLINE_UNKNOWN_REQUEST_TEXT: &str =
    "The message was not sent because the server does not know a waiting request.";
pub const DECLINE_TIME_LIMIT_TEXT: &str =
    "The message was not sent because the server did not confirm a decline in time.";
pub const DECLINE_OTHER_ANSWER_TEXT: &str =
    "The message was not sent because another answer to a waiting request is on its way.";
pub const DECLINE_NEW_REQUEST_TEXT: &str =
    "The message was not sent because a new approval request arrived.";
pub const DECLINE_TEXT_CHANGED_TEXT: &str = "The message was not sent because the text changed.";
pub const DECLINE_FAILED_FALLBACK_TEXT: &str =
    "The message was not sent because a waiting request could not be declined.";
pub const DECLINE_CONNECTION_LOST_FALLBACK_TEXT: &str =
    "The message was not sent because the connection was lost.";

pub fn composer_approval_note(visible_live_count: usize) -> Option<&'static str> {
    match visible_live_count {
        0 => None,
        1 => Some(COMPOSER_APPROVAL_NOTE_ONE),
        _ => Some(COMPOSER_APPROVAL_NOTE_MANY),
    }
}

pub fn decline_failed_notice(reason: &str) -> String {
    let trimmed = reason.trim();
    if trimmed.is_empty() {
        DECLINE_FAILED_FALLBACK_TEXT.to_string()
    } else {
        format!(
            "The message was not sent because a waiting request could not be declined: {trimmed}"
        )
    }
}

pub fn decline_connection_lost_notice(reason: &str) -> String {
    let trimmed = reason.trim();
    if trimmed.is_empty() {
        DECLINE_CONNECTION_LOST_FALLBACK_TEXT.to_string()
    } else {
        format!("The message was not sent because the connection was lost: {trimmed}")
    }
}

#[cfg(test)]
#[path = "approval_decline_texts_tests.rs"]
mod tests;
