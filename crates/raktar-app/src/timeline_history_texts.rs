//! Text labels and element identifiers for older timeline history controls.

pub const HISTORY_LOAD_CONTROL_ID: &str = "timeline-history-load";
pub const HISTORY_LOADING_ID: &str = "timeline-history-loading";
pub const HISTORY_NOTICE_ID: &str = "timeline-history-notice";
pub const HISTORY_RETRY_CONTROL_ID: &str = "timeline-history-retry";

pub const HISTORY_LOAD_LABEL: &str = "Load older history";
pub const HISTORY_LOAD_ARIA_LABEL: &str = "Load older history";
pub const HISTORY_LOADING_LABEL: &str = "Loading older history";
pub const HISTORY_RETRY_LABEL: &str = "Retry";
pub const HISTORY_RETRY_ARIA_LABEL: &str = "Retry loading older history";
pub const HISTORY_FAILED_NOTE: &str = "Older history did not load.";
pub const HISTORY_UNKNOWN_THREAD_REASON: &str = "the thread was not found";
pub const HISTORY_INVALID_CURSOR_REASON: &str = "the older history token is not valid";
pub const HISTORY_UNAVAILABLE_REASON: &str = "the connection client is not running";

pub fn history_failed_notice(reason: &str) -> String {
    let trimmed = reason.trim();
    if trimmed.is_empty() {
        HISTORY_FAILED_NOTE.to_string()
    } else {
        format!("Older history did not load: {trimmed}")
    }
}
