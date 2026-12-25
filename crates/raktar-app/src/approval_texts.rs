//! User-facing text of the approval card of spec 12.

pub const APPROVAL_SCROLL_HINT: &str = "Scroll to read the full text.";
pub const APPROVAL_PATHS_UNKNOWN_NOTE: &str =
    "The server could not read one or more paths of this change.";
pub const APPROVAL_STALE_NOTICE: &str =
    "The connection to the agent is gone. Stop or restart the run before you answer.";
pub const APPROVAL_REASON_LABEL: &str = "Agent reason";
pub const APPROVAL_NO_TEXT: &str = "The agent gave no text for this call.";
pub const APPROVAL_MISSING_RIGHT_REASON: &str =
    "This session lacks the right to answer the request.";
pub const APPROVAL_SHELL_UNAVAILABLE_REASON: &str = "the local connection is not running";
pub const APPROVAL_UNKNOWN_REQUEST_REASON: &str = "the server does not know this request";
pub const APPROVAL_CONNECTION_NOT_READY_REASON: &str = "the connection to the server is not ready";
pub const APPROVAL_STATUS_COMPLETED: &str = "Completed";

pub fn hidden_units_text(count: usize) -> String {
    if count == 1 {
        "1 code unit hidden".to_string()
    } else {
        format!("{count} code units hidden")
    }
}

pub fn answer_error_text(reason: &str) -> String {
    format!("Could not answer the request: {reason}")
}

pub fn card_label(kind_word: &str) -> String {
    format!("{kind_word} approval request")
}

pub fn approve_action_label(kind_name: &str) -> String {
    format!("Approve {kind_name} request")
}

pub fn decline_action_label(kind_name: &str) -> String {
    format!("Decline {kind_name} request")
}
