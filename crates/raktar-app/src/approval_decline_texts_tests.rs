//! Unit tests for approval decline user-facing texts of spec 12.

use super::*;

const MAX_SENTENCE_WORDS: usize = 25;

const ALL_TEXT_CONSTANTS: &[&str] = &[
    COMPOSER_APPROVAL_NOTE_ONE,
    COMPOSER_APPROVAL_NOTE_MANY,
    DECLINE_REQUEST_ENDED_TEXT,
    DECLINE_RUN_STOPPED_TEXT,
    DECLINE_MODE_CHANGED_TEXT,
    DECLINE_UNAVAILABLE_TEXT,
    DECLINE_UNKNOWN_REQUEST_TEXT,
    DECLINE_TIME_LIMIT_TEXT,
    DECLINE_OTHER_ANSWER_TEXT,
    DECLINE_NEW_REQUEST_TEXT,
    DECLINE_TEXT_CHANGED_TEXT,
    DECLINE_FAILED_FALLBACK_TEXT,
    DECLINE_CONNECTION_LOST_FALLBACK_TEXT,
];

fn assert_plain_style(text: &str) {
    assert!(!text.contains('\u{2014}'), "em dash in: {text}");
    assert!(!text.contains(';'), "semicolon in: {text}");
    assert!(!text.contains('\''), "apostrophe in: {text}");
    for sentence in text.split(['.', '!', '?']) {
        let words = sentence.split_whitespace().count();
        assert!(
            words <= MAX_SENTENCE_WORDS,
            "too many words ({words}) in: {sentence}"
        );
    }
}

#[test]
fn composer_approval_note_matches_visible_live_count() {
    assert_eq!(composer_approval_note(0), None);
    assert_eq!(composer_approval_note(1), Some(COMPOSER_APPROVAL_NOTE_ONE));
    assert_eq!(composer_approval_note(2), Some(COMPOSER_APPROVAL_NOTE_MANY));
    assert_eq!(composer_approval_note(5), Some(COMPOSER_APPROVAL_NOTE_MANY));
}

#[test]
fn decline_failed_notice_handles_empty_whitespace_and_reason() {
    assert_eq!(decline_failed_notice(""), DECLINE_FAILED_FALLBACK_TEXT);
    assert_eq!(
        decline_failed_notice("   \t\n  "),
        DECLINE_FAILED_FALLBACK_TEXT
    );
    assert_eq!(
        decline_failed_notice("worker refused"),
        "The message was not sent because a waiting request could not be declined: worker refused"
    );
    assert_eq!(
        decline_failed_notice("  worker refused  "),
        "The message was not sent because a waiting request could not be declined: worker refused"
    );
}

#[test]
fn decline_connection_lost_notice_handles_empty_whitespace_and_reason() {
    assert_eq!(
        decline_connection_lost_notice(""),
        DECLINE_CONNECTION_LOST_FALLBACK_TEXT
    );
    assert_eq!(
        decline_connection_lost_notice("   \t\n  "),
        DECLINE_CONNECTION_LOST_FALLBACK_TEXT
    );
    assert_eq!(
        decline_connection_lost_notice("socket closed"),
        "The message was not sent because the connection was lost: socket closed"
    );
    assert_eq!(
        decline_connection_lost_notice("  socket closed  "),
        "The message was not sent because the connection was lost: socket closed"
    );
}

#[test]
fn all_text_constants_follow_plain_style() {
    assert_eq!(
        DECLINE_REQUEST_ENDED_TEXT,
        "The message was not sent because a waiting request already ended."
    );
    assert_eq!(
        DECLINE_RUN_STOPPED_TEXT,
        "The message was not sent because the run was stopped."
    );
    for text in ALL_TEXT_CONSTANTS {
        assert!(!text.trim().is_empty(), "empty constant text");
        assert_plain_style(text);
    }
}
