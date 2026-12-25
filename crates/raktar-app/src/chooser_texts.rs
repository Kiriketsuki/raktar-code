//! Texts of the composer chooser, the permission mode control and the agent notice.
//! Spec 10 B6, B10, B12, B13, B79, B81 to B83 and B91.

use raktar_client::{PermissionMode, ProviderStatus};

pub const DEFAULT_AGENT_NAME: &str = "Local agent";
pub const AGENT_NOTICE_MESSAGE_MAX_GRAPHEMES: usize = 160;

pub const PROVIDER_STATUS_READY: &str = "Ready";
pub const PROVIDER_STATUS_WARNING: &str = "Warning";
pub const PROVIDER_STATUS_ERROR: &str = "Error";
pub const PROVIDER_STATUS_DISABLED: &str = "Disabled";
pub const PROVIDER_STATUS_CHECKING: &str = "Checking";

pub const CHOOSER_LABEL: &str = "Model";
pub const CHOOSER_CONTROL_ID: &str = "composer-chooser";
pub const CHOOSER_SETTINGS_ID: &str = "composer-provider-settings";
pub const MODE_CONTROL_ID: &str = "composer-mode";
pub const CHOOSER_MODE_CONTROL_ID: &str = "chooser-mode-control";
pub const CHOOSER_LIST_ID: &str = "chooser-model-list";
pub const CHOOSER_ARIA_PREFIX: &str = "Model: ";
pub const MODE_LIST_ID: &str = "permission-mode-list";

pub const MODEL_UNAVAILABLE_REASON: &str = "The agent does not list this model.";
pub const MODEL_LOCKED_REASON: &str = "A started thread keeps its model.";
pub const MODEL_PROVIDER_OFF_REASON: &str = "The agent is off.";
pub const MODEL_NO_PROVIDER_REASON: &str = "No agent is available.";

pub const PERMISSION_MODE_LABEL: &str = "Permission mode";
pub const PERMISSION_MODE_ASK_FIRST: &str = "Ask first";
pub const PERMISSION_MODE_ACCEPT_EDITS: &str = "Accept edits";
pub const PERMISSION_MODE_ROUTINE_ACTIONS: &str = "Routine actions";
pub const PERMISSION_MODE_UNRESTRICTED: &str = "Unrestricted";
pub const PERMISSION_MODE_ARIA_PREFIX: &str = "Permission mode: ";
pub const MODE_CHANGING_LABEL: &str = " (changing)";
pub const MODE_COMMAND_FAILED_TEXT: &str = "The permission mode was not changed.";
pub const MODE_COMMAND_UNCERTAIN_TEXT: &str =
    "The permission mode change is not certain. The next Send sets the mode again.";
pub const MODE_OTHER_THREAD_REASON: &str =
    "The message was not sent because the open thread changed before the reply.";

pub const AGENT_NOTICE_ID: &str = "agent-notice";
pub const AGENT_NOTICE_NAME_ID: &str = "agent-notice-name";
pub const AGENT_NOTICE_MESSAGE_ID: &str = "agent-notice-message";
pub const AGENT_NOTICE_COPY_ID: &str = "agent-notice-copy";
pub const AGENT_NOTICE_CHECK_ID: &str = "agent-notice-check";
pub const AGENT_NOTICE_SETTINGS_ID: &str = "agent-notice-settings";
pub const AGENT_NOTICE_CLOSE_ID: &str = "agent-notice-close";
pub const AGENT_NOTICE_CHECK_LABEL: &str = "Check";
pub const AGENT_NOTICE_CHECK_BUSY_LABEL: &str = "Checking";
pub const AGENT_NOTICE_SETTINGS_LABEL: &str = "Agent settings";
pub const AGENT_NOTICE_CHECKING_MESSAGE: &str = "The agent is being checked.";
pub const AGENT_NOTICE_GENERIC_MESSAGE: &str = "The agent reported a problem.";
pub const AGENT_NOTICE_SEPARATOR: &str = ": ";
pub const AGENT_NOTICE_ELLIPSIS: &str = "…";

pub const fn permission_mode_label(mode: PermissionMode) -> &'static str {
    match mode {
        PermissionMode::AskFirst => PERMISSION_MODE_ASK_FIRST,
        PermissionMode::AcceptEdits => PERMISSION_MODE_ACCEPT_EDITS,
        PermissionMode::RoutineActions => PERMISSION_MODE_ROUTINE_ACTIONS,
        PermissionMode::Unrestricted => PERMISSION_MODE_UNRESTRICTED,
    }
}

pub const fn provider_status_text(status: ProviderStatus, checking: bool) -> &'static str {
    if checking {
        return PROVIDER_STATUS_CHECKING;
    }
    match status {
        ProviderStatus::Ready => PROVIDER_STATUS_READY,
        ProviderStatus::Warning => PROVIDER_STATUS_WARNING,
        ProviderStatus::Error => PROVIDER_STATUS_ERROR,
        ProviderStatus::Disabled => PROVIDER_STATUS_DISABLED,
    }
}

pub fn permission_mode_aria(mode: PermissionMode) -> String {
    format!(
        "{PERMISSION_MODE_ARIA_PREFIX}{}",
        permission_mode_label(mode)
    )
}

pub fn mode_command_failed_notice(reason: &str) -> String {
    let trimmed = reason.trim();
    if trimmed.is_empty() {
        MODE_COMMAND_FAILED_TEXT.to_string()
    } else {
        format!("{MODE_COMMAND_FAILED_TEXT} {trimmed}")
    }
}

pub fn mode_command_uncertain_notice(reason: &str) -> String {
    let trimmed = reason.trim();
    if trimmed.is_empty() {
        MODE_COMMAND_UNCERTAIN_TEXT.to_string()
    } else {
        format!("{MODE_COMMAND_UNCERTAIN_TEXT} {trimmed}")
    }
}

pub fn agent_notice_aria(name: &str, message: &str) -> String {
    format!("{name}{AGENT_NOTICE_SEPARATOR}{message}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn b12_mode_names_are_words_and_the_three_local_modes_keep_their_order() {
        assert_eq!(permission_mode_label(PermissionMode::AskFirst), "Ask first");
        assert_eq!(
            permission_mode_label(PermissionMode::AcceptEdits),
            "Accept edits"
        );
        assert_eq!(
            permission_mode_label(PermissionMode::RoutineActions),
            "Routine actions"
        );
        assert_eq!(
            permission_mode_label(PermissionMode::Unrestricted),
            "Unrestricted"
        );
        assert_eq!(
            permission_mode_aria(PermissionMode::AskFirst),
            "Permission mode: Ask first"
        );
    }

    #[test]
    fn b15_mode_command_failure_notice_names_the_reason() {
        assert_eq!(
            mode_command_failed_notice("no permission"),
            "The permission mode was not changed. no permission"
        );
        assert_eq!(
            mode_command_failed_notice("  "),
            "The permission mode was not changed."
        );
    }

    #[test]
    fn b15_mode_other_thread_notice_reports_only_unsent_message() {
        assert!(!MODE_OTHER_THREAD_REASON.contains(MODE_COMMAND_FAILED_TEXT));
        assert!(MODE_OTHER_THREAD_REASON.contains("message was not sent"));
        assert!(MODE_OTHER_THREAD_REASON.contains("open thread changed"));
    }

    #[test]
    fn b15_mode_command_uncertain_notice_names_the_reason() {
        let with_reason = mode_command_uncertain_notice("connection lost");
        assert_eq!(
            with_reason,
            "The permission mode change is not certain. The next Send sets the mode again. connection lost"
        );
        assert!(!with_reason.contains(MODE_COMMAND_FAILED_TEXT));
        let blank = mode_command_uncertain_notice("  ");
        assert_eq!(
            blank,
            "The permission mode change is not certain. The next Send sets the mode again."
        );
        assert!(!blank.contains(MODE_COMMAND_FAILED_TEXT));
    }
}
