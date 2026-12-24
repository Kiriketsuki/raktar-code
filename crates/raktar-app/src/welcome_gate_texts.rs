//! Texts of the welcome gate of spec 07 B16 to B26, B51, B52, E13 to E15.

use raktar_client::SignInStatus;

use crate::welcome_gate_model::WelcomeAgentStatus;

pub const HEADLINE: &str = "Welcome to Raktar Code";
pub const AGENT_HEADING: &str = "Local agent";
pub const DEFAULT_AGENT_NAME: &str = "Local agent";
pub const CHECKING_NOTE: &str = "Checking the local agent";
pub const STATUS_LABEL: &str = "Status";
pub const MESSAGE_LABEL: &str = "Message";
pub const VERSION_LABEL: &str = "Version";
pub const SIGN_IN_LABEL: &str = "Sign-in";
pub const OPEN_PROVIDERS_LABEL: &str = "Set up local agent";
pub const OPEN_PROVIDERS_ARIA_LABEL: &str = "Set up the local agent";
pub const START_PRIMARY_LABEL: &str = "Start";
pub const START_PRIMARY_ARIA_LABEL: &str = "Start with the local agent";
pub const START_WITHOUT_AGENT_LABEL: &str = "Start without an agent";
pub const START_WITHOUT_AGENT_ARIA_LABEL: &str = "Start without an agent";
pub const SETTINGS_RECOVERY_HEADING: &str = "Local settings could not be read";
pub const SETTINGS_PATH_LABEL: &str = "Settings file path";
pub const RETRY_LABEL: &str = "Retry";
pub const RETRY_ARIA_LABEL: &str = "Retry reading local settings";
pub const CONNECTION_RECOVERY_HEADING: &str = "The local server is not answering";
pub const CONNECTION_RECOVERY_TEXT: &str = "Select Reload to try the connection again.";
pub const RELOAD_LABEL: &str = "Reload";
pub const RELOAD_ARIA_LABEL: &str = "Reload the local connection";

pub const fn agent_status_text(status: WelcomeAgentStatus) -> &'static str {
    match status {
        WelcomeAgentStatus::Checking => "Checking",
        WelcomeAgentStatus::Ready => "Ready",
        WelcomeAgentStatus::Warning => "Warning",
        WelcomeAgentStatus::Error => "Error",
        WelcomeAgentStatus::Disabled => "Disabled",
    }
}

pub const fn sign_in_status_text(status: SignInStatus) -> &'static str {
    match status {
        SignInStatus::Unknown => "Unknown",
        SignInStatus::Unauthenticated => "Sign-in required",
        SignInStatus::Authenticated => "Signed in",
    }
}

pub fn labeled_field(label: &str, value: &str) -> String {
    format!("{label}: {value}")
}

pub fn settings_recovery_text(path: &str) -> String {
    format!(
        "The local settings file at {path} could not be read. Fix this file, or delete it to start with the default values."
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn b21_b38_status_and_sign_in_texts_use_words() {
        let statuses = [
            (WelcomeAgentStatus::Checking, "Checking"),
            (WelcomeAgentStatus::Ready, "Ready"),
            (WelcomeAgentStatus::Warning, "Warning"),
            (WelcomeAgentStatus::Error, "Error"),
            (WelcomeAgentStatus::Disabled, "Disabled"),
        ];
        for (status, expected) in statuses {
            assert_eq!(agent_status_text(status), expected);
        }
        let sign_in = [
            (SignInStatus::Unknown, "Unknown"),
            (SignInStatus::Unauthenticated, "Sign-in required"),
            (SignInStatus::Authenticated, "Signed in"),
        ];
        for (status, expected) in sign_in {
            assert_eq!(sign_in_status_text(status), expected);
        }
    }

    #[test]
    fn b21_labeled_field_joins_label_and_value() {
        assert_eq!(labeled_field(STATUS_LABEL, "Ready"), "Status: Ready");
        assert_eq!(labeled_field(VERSION_LABEL, "1.2.3"), "Version: 1.2.3");
    }

    #[test]
    fn e13_settings_recovery_text_names_full_path_and_delete_option() {
        let path = "/data/raktar-code/device-preferences.json";
        let text = settings_recovery_text(path);
        assert!(text.contains(path));
        assert!(text.contains("delete"));
        assert!(text.contains("default values"));
    }
}
