//! User-facing texts of the stop line, stop notices, failure notice and status.

use raktar_client::EmergencyStopOutcome;

pub const STOP_LINE_ID: &str = "stop-line";
pub const STOP_LINE_EMERGENCY_ID: &str = "stop-line-emergency-stop";
pub const STOP_FAILED_NOTICE_ID: &str = "stop-failed";
pub const EMERGENCY_OUTCOME_NOTICE_ID: &str = "emergency-stop-outcome";
pub const EMERGENCY_FAILED_NOTICE_ID: &str = "emergency-stop-failed";

pub const STOP_LABEL: &str = "Stop";
pub const STOP_ARIA_LABEL: &str = "Stop the run";
pub const STOP_DISABLED_CONNECTION: &str = "The connection is not ready.";
pub const STOP_DISABLED_PENDING: &str = "The app is still stopping the run.";
pub const STOP_LINE_PENDING_ARIA: &str = "Stopping the run.";
pub const STOP_LINE_UNANSWERED_ARIA: &str =
    "The agent did not answer Stop. Emergency stop is available.";
pub const EMERGENCY_STOP_LABEL: &str = "Emergency stop";
pub const EMERGENCY_STOP_ARIA_LABEL: &str = "Emergency stop the run";
pub const EMERGENCY_STOP_BUSY_LABEL: &str = "Emergency stop in progress";
pub const EMERGENCY_RELEASED_TEXT: &str = "The run stopped.";
pub const EMERGENCY_RELEASING_TEXT: &str =
    "The turn stopped. The agent process is still shutting down.";
pub const EMERGENCY_KILLED_TEXT: &str = "The agent process was killed.";
pub const EMERGENCY_SUPERSEDED_TEXT: &str = "Emergency stop did not apply because the run changed.";

pub fn stop_line_pending_text(seconds: u64) -> String {
    format!("Stopping the run: {seconds}s")
}

pub fn stop_line_unanswered_text(seconds: u64) -> String {
    format!("The agent did not answer Stop: {seconds}s")
}

pub fn stop_failed_notice_text(reason: &str) -> String {
    let reason = reason.trim();
    if reason.is_empty() {
        "Could not stop the run.".to_string()
    } else {
        format!("Could not stop the run: {reason}")
    }
}

pub const fn emergency_outcome_text(outcome: EmergencyStopOutcome) -> &'static str {
    match outcome {
        EmergencyStopOutcome::Released => EMERGENCY_RELEASED_TEXT,
        EmergencyStopOutcome::Releasing => EMERGENCY_RELEASING_TEXT,
        EmergencyStopOutcome::Killed => EMERGENCY_KILLED_TEXT,
    }
}

pub fn emergency_failed_notice_text(reason: &str) -> String {
    let reason = reason.trim();
    if reason.is_empty() {
        "Emergency stop failed.".to_string()
    } else {
        format!("Emergency stop failed: {reason}")
    }
}
