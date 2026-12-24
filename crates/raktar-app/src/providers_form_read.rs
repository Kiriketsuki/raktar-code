//! Read accessors of the providers form model.

use raktar_client::ProviderRecord;

use crate::environment_parts::LocalAgentSettings as StoredSettings;
use crate::providers_form_model::{ProviderEnvironment, ProvidersFormModel};
use crate::providers_form_rows::{
    ArgumentRow, DraftForm, VariableRow, record_is_checking, trim_white_space,
};
use crate::providers_texts as texts;

impl ProvidersFormModel {
    pub const fn is_open(&self) -> bool {
        self.open
    }

    pub const fn connected(&self) -> bool {
        self.env.connected
    }

    pub const fn can_configure(&self) -> bool {
        self.env.can_configure
    }

    pub const fn can_operate(&self) -> bool {
        self.env.can_operate
    }

    pub fn environment_name(&self) -> &str {
        self.env.environment_name.as_str()
    }

    pub const fn form_visible(&self) -> bool {
        self.env.connected
    }

    pub fn connection_note(&self) -> Option<String> {
        if self.env.connected {
            None
        } else {
            Some(texts::not_connected_note(&self.env.environment_name))
        }
    }

    pub fn read_only_note(&self) -> Option<&'static str> {
        if self.env.connected && !self.env.can_configure {
            Some(texts::READ_ONLY_NOTE)
        } else {
            None
        }
    }

    pub const fn editable(&self) -> bool {
        self.env.connected && self.env.can_configure
    }

    pub fn environment(&self) -> &ProviderEnvironment {
        &self.env
    }

    pub fn provider_id(&self) -> &str {
        self.provider_id.as_str()
    }

    pub fn stored(&self) -> &StoredSettings {
        &self.stored
    }

    pub fn draft(&self) -> &DraftForm {
        &self.draft
    }

    pub fn arguments(&self) -> &[ArgumentRow] {
        &self.draft.arguments
    }

    pub fn variables(&self) -> &[VariableRow] {
        &self.draft.variables
    }

    pub fn argument_note(&self) -> Option<&str> {
        self.argument_note.as_deref()
    }

    pub fn variable_note(&self) -> Option<&str> {
        self.variable_note.as_deref()
    }

    pub fn runs_in_flight(&self) -> usize {
        self.runs_in_flight
    }

    pub fn runs_note(&self) -> Option<String> {
        if self.runs_in_flight == 0 {
            None
        } else {
            Some(texts::runs_in_flight_note(self.runs_in_flight))
        }
    }

    pub fn record(&self) -> Option<&ProviderRecord> {
        self.record.as_ref()
    }

    pub fn agent_name(&self) -> String {
        match self.stored.display_name.as_deref() {
            Some(name) if !trim_white_space(name).is_empty() => name.to_string(),
            _ => texts::DEFAULT_AGENT_NAME.to_string(),
        }
    }

    pub fn check_running(&self) -> bool {
        self.check_request.is_some() || self.record.as_ref().is_some_and(record_is_checking)
    }

    pub fn check_enabled(&self) -> bool {
        self.env.connected && self.env.can_operate && !self.check_running()
    }

    pub fn check_label(&self) -> &'static str {
        if self.check_running() {
            texts::CHECK_BUSY_LABEL
        } else {
            texts::CHECK_LABEL
        }
    }

    pub fn checked_text(&self, now: jiff::Timestamp) -> String {
        match self.record.as_ref() {
            Some(record) => texts::checked_time_text(&record.checked_at, now),
            None => texts::CHECK_NEVER_TEXT.to_string(),
        }
    }
}
