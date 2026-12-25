//! Texts for the rejected settings file notice, banner and reset dialog.

use raktar_client::{ClientError, ClientErrorKind, CommandRefusal};
use raktar_wire::{ErrorReason, ErrorTag, SETTINGS_FILE_NOT_REJECTED, Scope};

pub const KEYBOARD_BINDING_PROBLEM_NOTICE_ID: &str = "keyboard-binding-problem";
pub const SETTINGS_REJECTED_NOTICE_ID: &str = "settings-file-rejected";
pub const SETTINGS_RESET_ACTION_ID: &str = "settings-file-reset";
pub const SETTINGS_RESET_SUCCESS_NOTICE_ID: &str = "settings-file-reset-success";
pub const SETTINGS_RESET_ALREADY_CLEAR_NOTICE_ID: &str = "settings-file-not-rejected";
pub const SETTINGS_RESET_FAILED_NOTICE_ID: &str = "settings-file-reset-failed";
pub const SETTINGS_RESET_ID_FAILED_NOTICE_ID: &str = "settings-file-reset-id-failed";

pub const SETTINGS_REJECTED_NOTICE_TEXT: &str =
    "The server rejected the stored settings. Default settings apply.";
pub const RESET_CONTROL_LABEL: &str = "Reset settings";
pub const RESET_CONTROL_ARIA_LABEL: &str = "Reset rejected settings";
pub const RESET_DIALOG_TITLE: &str = "Reset rejected settings";
pub const RESET_DIALOG_TEXT: &str = "The environment loses its stored display name and the stored settings of its local agent. The app cannot bring them back. Projects, threads and keyboard bindings stay.";
pub const RESET_DIALOG_CONFIRM_LABEL: &str = "Reset settings";
pub const RESET_DIALOG_BUSY_LABEL: &str = "Resetting";
pub const RESET_SUCCESS_NOTICE: &str = "Default settings apply. Saving settings works again.";
pub const RESET_ALREADY_CLEAR_NOTICE: &str = "The server does not reject the settings any more.";

const RESET_FAILED_PREFIX: &str = "The settings file could not be reset: ";
const ID_FAILED_PREFIX: &str = "The reset could not start: ";

/// Notice text for a reported settings file problem.
pub fn notice_text_for_problem(message: &str) -> String {
    let trimmed = message.trim();
    if trimmed.is_empty() {
        SETTINGS_REJECTED_NOTICE_TEXT.to_string()
    } else {
        trimmed.to_string()
    }
}

/// Safe failure reason for a failed settings reset without raw server text.
pub fn reset_failed_reason(error: &ClientError) -> &'static str {
    match error.refusal() {
        Some(refusal) => refusal_words(&refusal),
        None => kind_words(error.kind()),
    }
}

/// Safe notice text for a failed settings reset without raw server text.
pub fn reset_failed_notice(error: &ClientError) -> String {
    format!("{RESET_FAILED_PREFIX}{}", reset_failed_reason(error))
}

/// Notice text when the app cannot make a command id for the reset.
pub fn id_failure_notice(message: &str) -> String {
    format!("{ID_FAILED_PREFIX}{message}")
}

fn refusal_words(refusal: &CommandRefusal) -> &'static str {
    match refusal.tag {
        ErrorTag::ScopeDenied => scope_words(refusal.required_scope),
        ErrorTag::Unauthenticated => "the session is not signed in",
        ErrorTag::InvalidRequest => "the reset request is not valid",
        ErrorTag::NotFound => "the reset route is not available on this server",
        ErrorTag::Conflict => conflict_words(refusal.reason.as_ref()),
        ErrorTag::PayloadTooLarge => "the request is too long",
        ErrorTag::VersionUnsupported => "the app and the server versions do not fit",
        ErrorTag::Unavailable => "the server is not available",
        ErrorTag::InternalError => "the server had an error",
    }
}

fn scope_words(scope: Option<Scope>) -> &'static str {
    match scope {
        Some(Scope::SettingsUpdate) => "this connection cannot change settings",
        Some(Scope::ProvidersConfigure) => "this connection cannot change the local agent settings",
        Some(Scope::StateRead) => "this connection cannot read environment state",
        Some(Scope::StateOperate) => "this connection cannot operate this environment",
        Some(Scope::FilesRead) => "this connection cannot read files",
        None => "this connection lacks permission to reset settings",
    }
}

fn conflict_words(reason: Option<&ErrorReason>) -> &'static str {
    match reason {
        Some(ErrorReason::Other(text)) if text == SETTINGS_FILE_NOT_REJECTED => {
            "the server does not reject the settings any more"
        }
        _ => "the server refused the reset",
    }
}

fn kind_words(kind: &ClientErrorKind) -> &'static str {
    match kind {
        ClientErrorKind::Transport => "the connection was lost",
        ClientErrorKind::Runtime => "the connection client is not running",
        ClientErrorKind::Protocol => "the server reply could not be read",
        ClientErrorKind::Input => "the reset request is not valid",
        ClientErrorKind::Server(_) => "the server refused the reset",
    }
}
