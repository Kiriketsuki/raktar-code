//! Texts and refusal words of the providers page of spec 15 B200 to B237.

use raktar_client::{ClientError, ProviderRecord, ProviderStatus, SignInStatus};

use crate::providers_form_rows::{VariableNameIssue, record_is_checking};
use crate::refusal_words::{RefusalArea, error_words};

pub const FORM_HEADING: &str = "Local agent";
pub const ENABLED_LABEL: &str = "Enabled";
pub const ENABLED_ON: &str = "On";
pub const ENABLED_OFF: &str = "Off";
pub const DISPLAY_NAME_LABEL: &str = "Display name";
pub const EXECUTABLE_LABEL: &str = "Executable";
pub const ARGUMENTS_LABEL: &str = "Arguments";
pub const ARGUMENT_LABEL: &str = "Argument";
pub const ADD_ARGUMENT_LABEL: &str = "Add argument";
pub const REMOVE_ARGUMENT_LABEL: &str = "Remove argument";
pub const VARIABLES_LABEL: &str = "Environment variables";
pub const ENABLED_DESCRIPTION: &str = "Turn the local agent on or off.";
pub const DISPLAY_NAME_DESCRIPTION: &str = "Set the display name of the local agent.";
pub const EXECUTABLE_DESCRIPTION: &str = "Set the program path for the local agent.";
pub const ARGUMENTS_DESCRIPTION: &str = "Set command line arguments for the local agent.";
pub const VARIABLES_DESCRIPTION: &str = "Set environment variables for the local agent.";
pub const VARIABLE_NAME_LABEL: &str = "Name";
pub const VARIABLE_VALUE_LABEL: &str = "Value";
pub const VARIABLE_NAME_FIELD_LABEL: &str = "Variable name";
pub const VARIABLE_VALUE_FIELD_LABEL: &str = "Variable value";
pub const VARIABLE_SENSITIVE_LABEL: &str = "Sensitive";
pub const ADD_VARIABLE_LABEL: &str = "Add variable";
pub const REMOVE_VARIABLE_LABEL: &str = "Remove variable";
pub const REDACTED_MARK: &str = "The server holds a value";
pub const DEFAULT_AGENT_NAME: &str = "Local agent";
pub const RECORD_HEADING: &str = "Provider record";
pub const RECORD_STATE_LABEL: &str = "State";
pub const RECORD_MESSAGE_LABEL: &str = "Message";
pub const RECORD_VERSION_LABEL: &str = "Version";
pub const RECORD_SIGN_IN_LABEL: &str = "Sign-in";
pub const RECORD_EMPTY: &str = "No record";
pub const REMOVE_LABEL: &str = "Remove";
pub const CHECK_LABEL: &str = "Check";
pub const CHECK_BUSY_LABEL: &str = "Checking";
pub const CHECK_ARIA_LABEL: &str = "Check the local agent";
pub const CHECK_NEVER_TEXT: &str = "Not checked yet";
pub const READ_ONLY_NOTE: &str = "This connection cannot change the local agent settings.";
pub const SAVE_UNKNOWN_NOTICE: &str = "The connection ended before the server answered the save. The form shows the server state after it reconnects.";
pub const SAVE_REFUSED_NOTICE_ID: &str = "providers-save-refused";
pub const SAVE_UNKNOWN_NOTICE_ID: &str = "providers-save-unknown";
pub const CHECK_FAILED_NOTICE_ID: &str = "providers-check-failed";
pub const ID_FAILED_NOTICE_ID: &str = "providers-id-failed";
pub const GENERIC_LOCAL_REFUSAL: &str = "the request was not accepted";
const JUST_NOW_SECONDS: i64 = 5;

pub fn not_connected_note(environment_name: &str) -> String {
    format!("{environment_name} is not connected. Reconnect it to change the local agent settings.")
}

pub fn runs_in_flight_note(count: usize) -> String {
    if count == 1 {
        "A change here ends 1 run.".to_string()
    } else {
        format!("A change here ends {count} runs.")
    }
}

pub fn save_refusal_notice(words: &str) -> String {
    format!("The local agent settings were not saved: {words}")
}

pub fn list_refusal_note(words: &str) -> String {
    format!("The changes of this list are not saved: {words}")
}

pub fn check_failure_notice(words: &str) -> String {
    format!("The local agent check could not run: {words}")
}

pub fn id_failure_notice(message: &str) -> String {
    format!("The action could not start: {message}")
}

pub fn local_refusal_words(error: &ClientError) -> String {
    error_words(error, RefusalArea::LocalAgent).unwrap_or_else(|| GENERIC_LOCAL_REFUSAL.to_string())
}

pub fn record_state_text(record: &ProviderRecord) -> &'static str {
    if record_is_checking(record) {
        return "Checking";
    }
    match record.status {
        ProviderStatus::Ready => "Ready",
        ProviderStatus::Warning => "Warning",
        ProviderStatus::Error => "Error",
        ProviderStatus::Disabled => "Disabled",
    }
}

pub const fn sign_in_text(status: SignInStatus) -> &'static str {
    match status {
        SignInStatus::Unknown => "Unknown",
        SignInStatus::Unauthenticated => "Sign-in required",
        SignInStatus::Authenticated => "Signed in",
    }
}

pub const fn variable_name_mark_text(issue: VariableNameIssue) -> &'static str {
    match issue {
        VariableNameIssue::Empty => "A variable name is required.",
        VariableNameIssue::TooLong => "A variable name has at most 128 characters.",
        VariableNameIssue::BadCharacter => {
            "A name starts with a letter or underscore and holds letters, digits and underscores."
        }
    }
}

pub fn checked_time_text(checked_at: &str, now: jiff::Timestamp) -> String {
    let Ok(checked) = checked_at.parse::<jiff::Timestamp>() else {
        return CHECK_NEVER_TEXT.to_string();
    };
    let seconds = now.as_second().saturating_sub(checked.as_second()).max(0);
    checked_elapsed_text(seconds)
}

fn checked_elapsed_text(seconds: i64) -> String {
    if seconds < JUST_NOW_SECONDS {
        return "Checked just now".to_string();
    }
    if seconds < 60 {
        return unit_text(seconds, "second", "seconds");
    }
    let minutes = seconds / 60;
    if minutes < 60 {
        return unit_text(minutes, "minute", "minutes");
    }
    let hours = minutes / 60;
    if hours < 24 {
        return unit_text(hours, "hour", "hours");
    }
    unit_text(hours / 24, "day", "days")
}

fn unit_text(count: i64, one: &str, many: &str) -> String {
    if count == 1 {
        format!("Checked 1 {one} ago")
    } else {
        format!("Checked {count} {many} ago")
    }
}
