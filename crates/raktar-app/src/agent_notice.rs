//! Pure notice of an agent that is not ready. Spec 10 B81 to B83 and 06 B38.

use std::fmt;

use raktar_client::{ProviderRecord, ProviderStatus, SignInStatus};
use unicode_segmentation::UnicodeSegmentation;

use crate::chooser_texts;
use crate::providers_form_rows::record_is_checking;

const ELLIPSIS_GRAPHEMES: usize = 1;

/// The fields that bring a closed notice back. Spec 10 B82.
#[derive(Clone, PartialEq, Eq)]
pub struct AgentNoticeKey {
    pub provider_id: String,
    pub status: ProviderStatus,
    pub sign_in_status: SignInStatus,
    pub message: String,
}

impl fmt::Debug for AgentNoticeKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AgentNoticeKey")
            .field("provider_id", &self.provider_id)
            .field("status", &self.status)
            .field("sign_in_status", &self.sign_in_status)
            .field("message_len", &self.message.chars().count())
            .finish()
    }
}

#[derive(Clone, PartialEq, Eq, Default)]
pub struct AgentNoticeState {
    dismissed: Option<AgentNoticeKey>,
}

impl fmt::Debug for AgentNoticeState {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AgentNoticeState")
            .field("dismissed", &self.dismissed)
            .finish()
    }
}

impl AgentNoticeState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn dismiss(&mut self, key: AgentNoticeKey) {
        self.dismissed = Some(key);
    }

    pub fn dismiss_record(&mut self, record: &ProviderRecord) {
        self.dismiss(key_for(record));
    }

    pub fn is_dismissed(&self, key: &AgentNoticeKey) -> bool {
        self.dismissed.as_ref() == Some(key)
    }

    pub fn view(
        &self,
        record: Option<&ProviderRecord>,
        agent_name: &str,
        check_running: bool,
        can_operate: bool,
    ) -> Option<AgentNoticeView> {
        let record = record?;
        if !notice_status(record.status) {
            return None;
        }
        let key = key_for(record);
        if self.is_dismissed(&key) {
            return None;
        }
        Some(build_view(
            record,
            key,
            agent_name,
            check_running,
            can_operate,
        ))
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct AgentNoticeView {
    pub key: AgentNoticeKey,
    pub notice_id: &'static str,
    pub name_id: &'static str,
    pub message_id: &'static str,
    pub copy_id: &'static str,
    pub check_id: &'static str,
    pub settings_id: &'static str,
    pub close_id: &'static str,
    pub agent_name: String,
    pub message: String,
    pub copy_reason: Option<String>,
    pub check_label: &'static str,
    pub check_enabled: bool,
    pub settings_enabled: bool,
    pub aria_label: String,
}

impl fmt::Debug for AgentNoticeView {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AgentNoticeView")
            .field("agent_name", &self.agent_name)
            .field("message_len", &self.message.chars().count())
            .field("has_copy_reason", &self.copy_reason.is_some())
            .field("check_enabled", &self.check_enabled)
            .finish()
    }
}

fn notice_status(status: ProviderStatus) -> bool {
    matches!(status, ProviderStatus::Warning | ProviderStatus::Error)
}

pub fn raw_message(record: &ProviderRecord) -> String {
    if let Some(message) = record.message.as_deref() {
        let trimmed = message.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    if record_is_checking(record) {
        chooser_texts::AGENT_NOTICE_CHECKING_MESSAGE.to_string()
    } else {
        chooser_texts::AGENT_NOTICE_GENERIC_MESSAGE.to_string()
    }
}

pub fn key_for(record: &ProviderRecord) -> AgentNoticeKey {
    AgentNoticeKey {
        provider_id: record.provider_id.clone(),
        status: record.status,
        sign_in_status: record.sign_in_status,
        message: raw_message(record),
    }
}

/// One plain line, with outer white space gone and a long text cut.
pub fn display_message(message: &str) -> String {
    let collapsed: String = message.split_whitespace().collect::<Vec<_>>().join(" ");
    let graphemes: Vec<&str> = collapsed.graphemes(true).collect();
    let max = chooser_texts::AGENT_NOTICE_MESSAGE_MAX_GRAPHEMES;
    if graphemes.len() <= max {
        return collapsed;
    }
    let keep = max.saturating_sub(ELLIPSIS_GRAPHEMES);
    let mut cut = graphemes.iter().take(keep).copied().collect::<String>();
    cut.push_str(chooser_texts::AGENT_NOTICE_ELLIPSIS);
    cut
}

fn resolved_name(agent_name: &str) -> String {
    let trimmed = agent_name.trim();
    if trimmed.is_empty() {
        chooser_texts::DEFAULT_AGENT_NAME.to_string()
    } else {
        trimmed.to_string()
    }
}

fn copy_reason_for(record: &ProviderRecord) -> Option<String> {
    if record.status != ProviderStatus::Error {
        return None;
    }
    record
        .message
        .as_deref()
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_string)
}

fn build_view(
    record: &ProviderRecord,
    key: AgentNoticeKey,
    agent_name: &str,
    check_running: bool,
    can_operate: bool,
) -> AgentNoticeView {
    let name = resolved_name(agent_name);
    let message = display_message(&key.message);
    let busy = check_running || record_is_checking(record);
    AgentNoticeView {
        key: key.clone(),
        notice_id: chooser_texts::AGENT_NOTICE_ID,
        name_id: chooser_texts::AGENT_NOTICE_NAME_ID,
        message_id: chooser_texts::AGENT_NOTICE_MESSAGE_ID,
        copy_id: chooser_texts::AGENT_NOTICE_COPY_ID,
        check_id: chooser_texts::AGENT_NOTICE_CHECK_ID,
        settings_id: chooser_texts::AGENT_NOTICE_SETTINGS_ID,
        close_id: chooser_texts::AGENT_NOTICE_CLOSE_ID,
        aria_label: chooser_texts::agent_notice_aria(&name, &message),
        agent_name: name,
        message,
        copy_reason: copy_reason_for(record),
        check_label: if busy {
            chooser_texts::AGENT_NOTICE_CHECK_BUSY_LABEL
        } else {
            chooser_texts::AGENT_NOTICE_CHECK_LABEL
        },
        check_enabled: can_operate && !busy,
        settings_enabled: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use raktar_client::ProviderModel;

    fn record(status: ProviderStatus, found: bool, message: Option<&str>) -> ProviderRecord {
        ProviderRecord {
            provider_id: "local".to_string(),
            status,
            found,
            version: None,
            sign_in_status: SignInStatus::Unknown,
            message: message.map(str::to_string),
            checked_at: "2027-01-01T00:00:00Z".to_string(),
            models: vec![ProviderModel {
                id: "default".to_string(),
                name: "default".to_string(),
                default_flag: Some(true),
            }],
            permission_modes: Vec::new(),
        }
    }

    #[test]
    fn b81_notice_shows_for_warning_and_error_and_hides_for_ready_or_disabled() {
        let state = AgentNoticeState::new();
        assert!(
            state
                .view(
                    Some(&record(ProviderStatus::Warning, false, None)),
                    "Agent",
                    false,
                    true
                )
                .is_some()
        );
        assert!(
            state
                .view(
                    Some(&record(ProviderStatus::Error, false, Some("wrong path"))),
                    "Agent",
                    false,
                    true
                )
                .is_some()
        );
        assert!(
            state
                .view(
                    Some(&record(ProviderStatus::Ready, true, None)),
                    "Agent",
                    false,
                    true
                )
                .is_none()
        );
        assert!(
            state
                .view(
                    Some(&record(ProviderStatus::Disabled, false, Some("off"))),
                    "Agent",
                    false,
                    true
                )
                .is_none()
        );
        assert!(state.view(None, "Agent", false, true).is_none());
    }

    #[test]
    fn b81_notice_names_the_agent_with_a_plain_cut_message() {
        let state = AgentNoticeState::new();
        let view = state
            .view(
                Some(&record(ProviderStatus::Error, false, Some("  bad path  "))),
                " ",
                false,
                true,
            )
            .expect("view");
        assert_eq!(view.agent_name, "Local agent");
        assert_eq!(view.message, "bad path");
        assert!(view.aria_label.contains("Local agent"));
        assert!(view.aria_label.contains("bad path"));
    }

    #[test]
    fn b82_closed_notice_returns_only_when_status_sign_in_or_message_changes() {
        let mut state = AgentNoticeState::new();
        let first = record(ProviderStatus::Error, false, Some("bad path"));
        let view = state
            .view(Some(&first), "Agent", false, true)
            .expect("view");
        state.dismiss(view.key);
        assert!(state.view(Some(&first), "Agent", false, true).is_none());
        let changed_message = record(ProviderStatus::Error, false, Some("other path"));
        assert!(
            state
                .view(Some(&changed_message), "Agent", false, true)
                .is_some()
        );
        let mut changed_sign_in = first.clone();
        changed_sign_in.sign_in_status = SignInStatus::Unauthenticated;
        assert!(
            state
                .view(Some(&changed_sign_in), "Agent", false, true)
                .is_some()
        );
        let mut changed_status = first.clone();
        changed_status.status = ProviderStatus::Warning;
        assert!(
            state
                .view(Some(&changed_status), "Agent", false, true)
                .is_some()
        );
    }

    #[test]
    fn b82_b211_check_control_disabled_while_check_runs_or_without_scope() {
        let state = AgentNoticeState::new();
        let running = record(ProviderStatus::Warning, false, Some("checking"));
        let view = state
            .view(Some(&running), "Agent", true, true)
            .expect("view");
        assert!(!view.check_enabled);
        assert_eq!(view.check_label, "Checking");
        let view = state
            .view(Some(&running), "Agent", false, false)
            .expect("view");
        assert!(!view.check_enabled);
        let view = state
            .view(Some(&running), "Agent", false, true)
            .expect("view");
        assert!(view.check_enabled);
        assert_eq!(view.check_label, "Check");
        assert!(view.settings_enabled);
        assert_eq!(view.notice_id, "agent-notice");
        assert_eq!(view.name_id, "agent-notice-name");
        assert_eq!(view.message_id, "agent-notice-message");
        assert_eq!(view.check_id, "agent-notice-check");
        assert_eq!(view.settings_id, "agent-notice-settings");
        assert_eq!(view.close_id, "agent-notice-close");
    }

    #[test]
    fn p6_closed_notice_key_includes_the_provider_id() {
        let mut state = AgentNoticeState::new();
        let first = record(ProviderStatus::Error, false, Some("bad path"));
        let view = state
            .view(Some(&first), "First agent", false, true)
            .expect("view");
        state.dismiss(view.key);
        assert!(
            state
                .view(Some(&first), "First agent", false, true)
                .is_none()
        );
        let mut second = record(ProviderStatus::Error, false, Some("bad path"));
        second.provider_id = "other".to_string();
        assert!(
            state
                .view(Some(&second), "Other agent", false, true)
                .is_some()
        );
    }

    #[test]
    fn f2_notice_key_and_state_debug_hide_the_agent_message() {
        let secret = "secret agent text";
        let record = record(ProviderStatus::Error, false, Some(secret));
        let key = key_for(&record);
        let key_debug = format!("{key:?}");
        assert!(!key_debug.contains(secret));
        assert!(key_debug.contains("message_len"));
        let mut state = AgentNoticeState::new();
        state.dismiss(key);
        let state_debug = format!("{state:?}");
        assert!(!state_debug.contains(secret));
        assert!(state_debug.contains("message_len"));
    }

    #[test]
    fn b81_message_is_plain_one_line_and_cut_on_a_grapheme() {
        let text = "one\n\ttwo   three";
        assert_eq!(display_message(text), "one two three");
        let long = "🙂".repeat(chooser_texts::AGENT_NOTICE_MESSAGE_MAX_GRAPHEMES + 5);
        let cut = display_message(&long);
        assert_eq!(
            cut.chars().count(),
            chooser_texts::AGENT_NOTICE_MESSAGE_MAX_GRAPHEMES
        );
        assert!(cut.ends_with('…'));
        let view = AgentNoticeState::new()
            .view(
                Some(&record(ProviderStatus::Error, false, Some(text))),
                "Agent",
                false,
                true,
            )
            .expect("view");
        assert_eq!(view.message, "one two three");
        assert_eq!(view.copy_reason.as_deref(), Some(text));
        assert!(!format!("{view:?}").contains("one"));
        let warn = AgentNoticeState::new()
            .view(
                Some(&record(ProviderStatus::Warning, false, Some(text))),
                "Agent",
                false,
                true,
            )
            .expect("warn view");
        assert_eq!(warn.copy_reason, None);
    }
}
