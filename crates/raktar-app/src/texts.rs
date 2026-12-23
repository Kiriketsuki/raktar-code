//! Texts of the main window, the boot screen, the connection view and the error dialog.

use std::time::Duration;

use raktar_client::{ConnectionState, FailureReason};

pub const APP_DISPLAY_NAME: &str = "Raktar Code";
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
pub const QUIT_LABEL: &str = "Quit";
pub const QUIT_ARIA_LABEL: &str = "Quit Raktar Code";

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
}
