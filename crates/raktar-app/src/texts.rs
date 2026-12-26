//! Texts of the main window, the boot screen, the connection view, the route
//! screens, the top bar and the error dialog.

use std::time::Duration;

use raktar_client::{ConnectionState, FailureReason};

use crate::error_notice::ErrorOrigin;

pub const APP_DISPLAY_NAME: &str = "Raktar Code";
pub const APP_ID: &str = "raktar-code";
pub const APP_ICON_MARK: &str = "R";
pub const APP_ICON_LABEL: &str = "Raktar Code icon";
pub const WINDOW_MINIMIZE_SYMBOL: &str = "−";
pub const WINDOW_MAXIMIZE_SYMBOL: &str = "□";
pub const WINDOW_CLOSE_SYMBOL: &str = "×";
pub const WINDOW_MINIMIZE_LABEL: &str = "Minimize window";
pub const WINDOW_MAXIMIZE_LABEL: &str = "Maximize window";
pub const WINDOW_CLOSE_LABEL: &str = "Close window";
pub const BOOT_STARTING_TEXT: &str = "Starting the local server";
pub const MIGRATION_STARTED_TEXT: &str = "Preparing the database";
pub const CONNECTION_HEADING: &str = "Local connection";
pub const RETRY_LABEL: &str = "Retry";
pub const RETRY_ARIA_LABEL: &str = "Retry local connection";
pub const ERROR_HEADING: &str = "The app could not start";
pub const ERROR_HEADING_RUNNING: &str = "The app stopped because of an error";
pub const QUIT_LABEL: &str = "Quit";
pub const QUIT_ARIA_LABEL: &str = "Quit Raktar Code";
pub const ROUTE_LOADING_TEXT: &str = "Loading";
pub const THREAD_PLACEHOLDER_TEXT: &str = "Thread";
pub const THREAD_LOAD_FAILED_HEADING: &str = "The thread could not load";
pub const PAGE_NOT_FOUND_HEADING: &str = "Page not found";
pub const PAGE_NOT_FOUND_TEXT: &str = "This page does not exist.";
pub const HOME_LABEL: &str = "Home";
pub const HOME_ARIA_LABEL: &str = "Go to home";
pub const HOME_EMPTY_HEADING: &str = "Add a project";
pub const HOME_EMPTY_TEXT: &str = "Choose a folder to start your first project.";
pub const ADD_PROJECT_LABEL: &str = "Add project";
pub const ADD_PROJECT_COMES_TEXT: &str = "The add project step comes in a later update.";
pub const HOME_DRAFT_ERROR_HEADING: &str = "The draft could not open";
pub const HOME_DRAFT_ERROR_TEXT: &str = "The project is still there.";
pub const HOME_DRAFT_RETRY_ARIA_LABEL: &str = "Retry opening the draft";
pub const DRAFT_NEW_THREAD_TEXT: &str = "New thread";
pub const DRAFT_PROJECT_UNAVAILABLE_TEXT: &str = "Project not available";
pub const COMPOSER_LABEL: &str = "Message";
pub const NEW_THREAD_OPEN_ERROR_TEXT: &str = "The new thread could not open: ";
pub const TOP_BAR_SEPARATOR: &str = "/";
pub const LETTER_TILE_FALLBACK: &str = "RC";
pub const TIMELINE_EMPTY_NOTE: &str = "Send a message to start the conversation.";
pub const TIMELINE_USER_HEADING: &str = "You";
pub const TIMELINE_EMPTY_RESPONSE_NOTE: &str = "The agent sent no text.";
pub const TIMELINE_COPY_LABEL: &str = "Copy";
pub const TIMELINE_COPY_ARIA_LABEL: &str = "Copy message";
pub const TIMELINE_COPIED_LABEL: &str = "Copied";
pub const TIMELINE_STATUS_FAILED: &str = "Failed";
pub const TIMELINE_STATUS_INTERRUPTED: &str = "Interrupted";
pub const TIMELINE_STATUS_CANCELLED: &str = "Cancelled";
pub const TIMELINE_SHOW_ALL_TEXT: &str = "Show full message";
pub const TIMELINE_FOLD_TEXT: &str = "Fold message";
pub const TIMELINE_SCROLL_TO_END: &str = "Scroll to end";
pub const TIMELINE_LOADING_NOTE: &str = "Loading messages";
pub const TIMELINE_SYNCING_NOTE: &str = "Catching up";
pub const TIMELINE_FAILED_NOTE: &str = "Could not catch up";
pub const TIMELINE_COPY_REFUSED_REASON: &str = "the system refused the copy";
pub const TIMELINE_TODAY: &str = "Today";
pub const TIMELINE_YESTERDAY: &str = "Yesterday";

pub fn timeline_copy_error(reason: &str) -> String {
    format!("Could not copy the message: {reason}")
}

pub fn timeline_url_open_error(reason: &str) -> String {
    format!("Could not open the link: {reason}")
}

pub fn timeline_time_hint(day: &str, clock: &str) -> String {
    format!("{day} at {clock}")
}

pub const SIDEBAR_SHOW_LABEL: &str = "Show sidebar";
pub const SIDEBAR_HIDE_LABEL: &str = "Hide sidebar";
pub const SIDEBAR_TOGGLE_SYMBOL: &str = "☰";
pub const SIDEBAR_ARIA_LABEL: &str = "Sidebar";
pub const SIDEBAR_LIST_ARIA_LABEL: &str = "Threads";
pub const SIDEBAR_LIST_PLACEHOLDER: &str = "No threads";
pub const SIDEBAR_NEW_THREAD_LABEL: &str = "New thread";
pub const THREAD_ROW_LABEL_SETTING_UP: &str = "Setting up";
pub const THREAD_ROW_LABEL_WORKING: &str = "Working";
pub const THREAD_ROW_LABEL_FAILED: &str = "Failed";
pub const THREAD_ROW_LABEL_DONE: &str = "Done";
pub const THREAD_ROW_CONNECTING: &str = "Connecting";
pub const THREAD_ROW_RECONNECTING: &str = "Reconnecting";
pub const THREAD_ROW_OFFLINE: &str = "Offline";
pub const THREAD_ROW_PENDING_REQUEST: &str = "Pending approval";
pub const THREAD_ROW_OPEN_MARK: &str = "Open";
pub const THREAD_TIME_NOW: &str = "now";
pub const SIDEBAR_SETTINGS_LABEL: &str = "Settings";

pub fn sidebar_tooltip_text(label: &str, shortcut: &str) -> String {
    format!("{label} ({shortcut})")
}

pub const fn thread_row_connection_label(state: ConnectionState) -> &'static str {
    match state {
        ConnectionState::Connecting => THREAD_ROW_CONNECTING,
        ConnectionState::Reconnecting => THREAD_ROW_RECONNECTING,
        ConnectionState::Connected => "",
        ConnectionState::Failed => THREAD_ROW_OFFLINE,
    }
}

pub const fn error_heading(origin: ErrorOrigin) -> &'static str {
    match origin {
        ErrorOrigin::Startup => ERROR_HEADING,
        ErrorOrigin::Running => ERROR_HEADING_RUNNING,
    }
}

pub fn migration_step_text(step_number: u32, step_count: u32) -> String {
    format!("Step {step_number} of {step_count}")
}

pub fn migration_elapsed_text(elapsed: Duration) -> String {
    let seconds = elapsed.as_secs();
    if seconds == 1 {
        "Elapsed time: 1 second".to_string()
    } else {
        format!("Elapsed time: {seconds} seconds")
    }
}

pub const fn connection_state_text(state: ConnectionState) -> &'static str {
    match state {
        ConnectionState::Connecting => "Connecting",
        ConnectionState::Connected => "Connected",
        ConnectionState::Reconnecting => "Reconnecting",
        ConnectionState::Failed => "Failed",
    }
}

pub const fn failure_reason_text(reason: FailureReason) -> &'static str {
    match reason {
        FailureReason::NetworkFailure => "network failure",
        FailureReason::TimeLimit => "time limit",
        FailureReason::ConnectionBreak => "connection break",
        FailureReason::NoAnswer => "no answer",
        FailureReason::ServerError => "server error",
        FailureReason::ConnectionLimit => "connection limit",
        FailureReason::NoCredential => "no credential",
        FailureReason::ExpiredSession => "expired session",
        FailureReason::RevokedSession => "revoked session",
        FailureReason::RejectedCredential => "rejected credential",
        FailureReason::ClockDifference => "clock difference",
        FailureReason::MissingScope => "missing scope",
        FailureReason::EnvironmentMismatch => "environment mismatch",
        FailureReason::VersionsDoNotFit => "versions do not fit",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn b4_migration_texts_carry_the_step_count_and_elapsed_time() {
        assert_eq!(migration_step_text(2, 5), "Step 2 of 5");
        assert_eq!(
            migration_elapsed_text(Duration::from_secs(1)),
            "Elapsed time: 1 second"
        );
        assert_eq!(
            migration_elapsed_text(Duration::from_secs(12)),
            "Elapsed time: 12 seconds"
        );
    }

    #[test]
    fn b2_14_connection_state_and_reason_texts_follow_the_spec_names() {
        assert_eq!(
            connection_state_text(ConnectionState::Connecting),
            "Connecting"
        );
        assert_eq!(
            connection_state_text(ConnectionState::Connected),
            "Connected"
        );
        assert_eq!(
            connection_state_text(ConnectionState::Reconnecting),
            "Reconnecting"
        );
        assert_eq!(connection_state_text(ConnectionState::Failed), "Failed");
        let reasons = [
            (FailureReason::NetworkFailure, "network failure"),
            (FailureReason::TimeLimit, "time limit"),
            (FailureReason::ConnectionBreak, "connection break"),
            (FailureReason::NoAnswer, "no answer"),
            (FailureReason::ServerError, "server error"),
            (FailureReason::ConnectionLimit, "connection limit"),
            (FailureReason::NoCredential, "no credential"),
            (FailureReason::ExpiredSession, "expired session"),
            (FailureReason::RevokedSession, "revoked session"),
            (FailureReason::RejectedCredential, "rejected credential"),
            (FailureReason::ClockDifference, "clock difference"),
            (FailureReason::MissingScope, "missing scope"),
            (FailureReason::EnvironmentMismatch, "environment mismatch"),
            (FailureReason::VersionsDoNotFit, "versions do not fit"),
        ];
        for (reason, expected) in reasons {
            assert_eq!(failure_reason_text(reason), expected);
        }
    }

    #[test]
    fn b5_e3_r1_8_error_window_has_two_texts_by_origin() {
        let startup = error_heading(ErrorOrigin::Startup);
        let running = error_heading(ErrorOrigin::Running);
        assert_eq!(startup, "The app could not start");
        assert!(!running.is_empty());
        assert_ne!(startup, running);
    }

    #[test]
    fn b21_b34_a19_sidebar_tooltip_names_purpose_and_effective_shortcut() {
        let chord = crate::shortcuts::effective_sidebar_toggle_chord(None)
            .expect("default sidebar shortcut");
        let control = sidebar_tooltip_text(
            SIDEBAR_SHOW_LABEL,
            &crate::shortcuts::shortcut_label(&chord, crate::shortcuts::Platform::Other),
        );
        assert_eq!(control, "Show sidebar (Control+B)");
        let mac = sidebar_tooltip_text(
            SIDEBAR_HIDE_LABEL,
            &crate::shortcuts::shortcut_label(&chord, crate::shortcuts::Platform::MacOs),
        );
        assert_eq!(mac, "Hide sidebar (Command+B)");
    }
}
