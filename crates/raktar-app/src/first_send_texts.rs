//! Texts of the first send of a draft. Spec 10 B10, B28 to B32.

use crate::draft_send_choice::DraftSendBlocker;

pub const DRAFT_SEND_NO_PROVIDER_LINE: &str = crate::composer_texts::SEND_DISABLED_PROVIDER;
pub const DRAFT_PROJECT_UNAVAILABLE_TEXT: &str =
    "The message was not sent because the project is not available.";
pub const FIRST_SEND_UNKNOWN_THREAD_REASON: &str = "the server does not know the thread";

pub fn draft_send_disabled_line(blocker: DraftSendBlocker) -> String {
    match blocker {
        DraftSendBlocker::NoProvider => DRAFT_SEND_NO_PROVIDER_LINE.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn b10_e4_no_enabled_provider_has_a_reason_line() {
        let line = draft_send_disabled_line(DraftSendBlocker::NoProvider);
        assert_eq!(line, DRAFT_SEND_NO_PROVIDER_LINE);
        assert!(!line.is_empty());
    }
}
