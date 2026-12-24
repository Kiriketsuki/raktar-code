//! Pure state machine of the providers form of spec 15 B200 to B237 and E28.

use std::fmt;
use std::sync::Arc;

use raktar_client::{
    CheckRequestReply, ClientError, LocalAgentSettingsReply, LocalAgentSettingsUpdate,
    ProviderRecord,
};

use crate::catalog_data::ThreadRow;
use crate::client_ids::{IdError, new_command_id};
use crate::environment_parts::LocalAgentSettings as StoredSettings;
use crate::notices::{Notice, NoticeKind};
use crate::providers_form_rows::{
    ArgumentRow, DraftForm, DraftParts, PartSet, RowId, VariableRow, adopt_arguments,
    adopt_variables, build_update, check_variable_name, copy_part, count_runs_in_flight,
    merge_live_settings, part_equal, snapshot_variables_valid, stored_from_view, stored_snapshot,
    validate_variables, variable_identity_locked,
};
use crate::providers_texts as texts;

pub const DEFAULT_PROVIDER_ID: &str = "local-acp";

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProviderEnvironment {
    pub connected: bool,
    pub can_configure: bool,
    pub can_operate: bool,
    pub environment_name: String,
}

#[derive(Clone, PartialEq, Eq)]
pub enum ProvidersEvent {
    Open,
    Leave,
    Environment(ProviderEnvironment),
    StoredSettings(StoredSettings),
    Record(Option<ProviderRecord>),
    Catalog(Arc<Vec<ThreadRow>>),
    SwitchToggled(bool),
    DisplayNameChanged(String),
    DisplayNameSubmitted,
    ExecutableChanged(String),
    ExecutableSubmitted,
    ArgumentAdded,
    ArgumentRemoved(RowId),
    ArgumentChanged(RowId, String),
    ArgumentSubmitted(RowId),
    VariableAdded,
    VariableRemoved(RowId),
    VariableNameChanged(RowId, String),
    VariableNameSubmitted(RowId),
    VariableValueChanged(RowId, String),
    VariableValueSubmitted(RowId),
    VariableSensitiveToggled(RowId, bool),
    CheckPressed,
    SaveReply {
        command_id: String,
        result: Result<LocalAgentSettingsReply, ClientError>,
    },
    CheckReply {
        command_id: String,
        result: Result<CheckRequestReply, ClientError>,
    },
}

#[derive(Clone, PartialEq, Eq)]
pub struct SaveRequest {
    pub command_id: String,
    pub input: LocalAgentSettingsUpdate,
}

impl fmt::Debug for SaveRequest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SaveRequest")
            .field("command_id", &self.command_id)
            .field("input", &"<local agent settings>")
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckRequest {
    pub command_id: String,
    pub provider_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderAction {
    Save(SaveRequest),
    Check(CheckRequest),
    Notice(Notice),
}

struct SaveInFlight {
    command_id: String,
    parts: PartSet,
    sent: DraftParts,
    epoch: u64,
}

#[derive(Default)]
struct Waiting {
    parts: PartSet,
    snapshot: DraftParts,
}

pub struct ProvidersFormModel {
    pub(crate) open: bool,
    pub(crate) epoch: u64,
    pub(crate) env: ProviderEnvironment,
    pub(crate) stored: StoredSettings,
    pub(crate) provider_id: String,
    pub(crate) record: Option<ProviderRecord>,
    pub(crate) runs_in_flight: usize,
    pub(crate) draft: DraftForm,
    pub(crate) next_row_id: RowId,
    pub(crate) argument_note: Option<String>,
    pub(crate) variable_note: Option<String>,
    in_flight: Option<SaveInFlight>,
    waiting: Waiting,
    unsent: PartSet,
    pub(crate) check_request: Option<String>,
}

impl ProvidersFormModel {
    pub fn new(
        stored: StoredSettings,
        record: Option<ProviderRecord>,
        env: ProviderEnvironment,
        runs_in_flight: usize,
    ) -> Self {
        let provider_id = stored.provider_id.clone();
        let mut next_row_id = 0;
        let draft = DraftForm::from_stored(&stored, &mut next_row_id);
        let record = record.filter(|record| record.provider_id == provider_id);
        Self {
            open: false,
            epoch: 0,
            env,
            stored,
            provider_id,
            record,
            runs_in_flight,
            draft,
            next_row_id,
            argument_note: None,
            variable_note: None,
            in_flight: None,
            waiting: Waiting::default(),
            unsent: PartSet::default(),
            check_request: None,
        }
    }

    pub fn apply(
        mut self,
        event: ProvidersEvent,
        id_source: &mut dyn FnMut() -> Result<String, IdError>,
    ) -> (Self, Vec<ProviderAction>) {
        let mut actions = Vec::new();
        self.apply_event(event, id_source, &mut actions);
        (self, actions)
    }

    pub fn apply_in_place(
        &mut self,
        event: ProvidersEvent,
        id_source: &mut dyn FnMut() -> Result<String, IdError>,
    ) -> Vec<ProviderAction> {
        let mut actions = Vec::new();
        self.apply_event(event, id_source, &mut actions);
        actions
    }

    fn apply_event(
        &mut self,
        event: ProvidersEvent,
        id_source: &mut dyn FnMut() -> Result<String, IdError>,
        actions: &mut Vec<ProviderAction>,
    ) {
        match event {
            ProvidersEvent::Open => self.open_page(),
            ProvidersEvent::Leave => self.leave_page(id_source, actions),
            ProvidersEvent::Environment(env) => self.set_environment(env, actions),
            ProvidersEvent::StoredSettings(settings) => self.apply_stored(settings),
            ProvidersEvent::Record(record) => self.apply_record(record),
            ProvidersEvent::Catalog(threads) => {
                self.runs_in_flight = count_runs_in_flight(&threads, &self.provider_id);
            }
            person => self.apply_person_event(person, id_source, actions),
        }
    }

    fn apply_person_event(
        &mut self,
        event: ProvidersEvent,
        id_source: &mut dyn FnMut() -> Result<String, IdError>,
        actions: &mut Vec<ProviderAction>,
    ) {
        match event {
            ProvidersEvent::SaveReply { command_id, result } => {
                self.apply_save_reply(&command_id, result, id_source, actions);
            }
            ProvidersEvent::CheckReply { command_id, result } => {
                self.apply_check_reply(&command_id, result, actions);
            }
            ProvidersEvent::CheckPressed => self.press_check(id_source, actions),
            event if self.is_open() && self.editable() => {
                self.apply_edit_event(event, id_source, actions)
            }
            _ => {}
        }
    }

    fn apply_edit_event(
        &mut self,
        event: ProvidersEvent,
        id_source: &mut dyn FnMut() -> Result<String, IdError>,
        actions: &mut Vec<ProviderAction>,
    ) {
        match event {
            ProvidersEvent::SwitchToggled(value) => self.toggle_switch(value, id_source, actions),
            ProvidersEvent::DisplayNameChanged(text) => {
                self.draft.display_name = text;
                self.unsent.insert(PartSet::DISPLAY_NAME);
            }
            ProvidersEvent::DisplayNameSubmitted => {
                self.unsent.remove(PartSet::DISPLAY_NAME);
                self.trigger_part(PartSet::DISPLAY_NAME, id_source, actions);
            }
            ProvidersEvent::ExecutableChanged(text) => {
                self.draft.executable = text;
                self.unsent.insert(PartSet::EXECUTABLE);
            }
            ProvidersEvent::ExecutableSubmitted => {
                self.unsent.remove(PartSet::EXECUTABLE);
                self.trigger_part(PartSet::EXECUTABLE, id_source, actions);
            }
            argument => self.apply_argument_or_variable(argument, id_source, actions),
        }
    }

    fn apply_argument_or_variable(
        &mut self,
        event: ProvidersEvent,
        id_source: &mut dyn FnMut() -> Result<String, IdError>,
        actions: &mut Vec<ProviderAction>,
    ) {
        match event {
            ProvidersEvent::ArgumentAdded => self.add_argument(id_source, actions),
            ProvidersEvent::ArgumentRemoved(id) => self.remove_argument(id, id_source, actions),
            ProvidersEvent::ArgumentChanged(id, text) => self.change_argument(id, text),
            ProvidersEvent::ArgumentSubmitted(id) => self.submit_argument(id, id_source, actions),
            ProvidersEvent::VariableAdded => self.add_variable(),
            ProvidersEvent::VariableRemoved(id) => self.remove_variable(id, id_source, actions),
            ProvidersEvent::VariableNameChanged(id, text) => self.change_variable_name(id, text),
            ProvidersEvent::VariableNameSubmitted(id) => {
                self.submit_variable(id, id_source, actions)
            }
            ProvidersEvent::VariableValueChanged(id, text) => self.change_variable_value(id, text),
            ProvidersEvent::VariableValueSubmitted(id) => {
                self.submit_variable(id, id_source, actions)
            }
            ProvidersEvent::VariableSensitiveToggled(id, value) => {
                self.toggle_variable_sensitive(id, value, id_source, actions)
            }
            _ => {}
        }
    }

    fn open_page(&mut self) {
        self.open = true;
        self.epoch = self.epoch.wrapping_add(1);
        self.argument_note = None;
        self.variable_note = None;
        self.reset_draft_from_stored();
        self.unsent = PartSet::default();
    }

    fn leave_page(
        &mut self,
        id_source: &mut dyn FnMut() -> Result<String, IdError>,
        actions: &mut Vec<ProviderAction>,
    ) {
        if self.editable() {
            self.submit_unsent_on_leave(id_source, actions);
        }
        self.argument_note = None;
        self.variable_note = None;
        self.open = false;
        self.epoch = self.epoch.wrapping_add(1);
        self.reset_draft_from_stored();
        self.unsent = PartSet::default();
    }

    fn submit_unsent_on_leave(
        &mut self,
        id_source: &mut dyn FnMut() -> Result<String, IdError>,
        actions: &mut Vec<ProviderAction>,
    ) {
        if self.unsent.contains(PartSet::DISPLAY_NAME) {
            self.trigger_part(PartSet::DISPLAY_NAME, id_source, actions);
        }
        if self.unsent.contains(PartSet::EXECUTABLE) {
            self.trigger_part(PartSet::EXECUTABLE, id_source, actions);
        }
        if self.unsent.contains(PartSet::ARGUMENTS) {
            self.trigger_part(PartSet::ARGUMENTS, id_source, actions);
        }
        if self.unsent.contains(PartSet::VARIABLES) && validate_variables(&mut self.draft) {
            self.trigger_part(PartSet::VARIABLES, id_source, actions);
        }
    }

    fn set_environment(&mut self, env: ProviderEnvironment, actions: &mut Vec<ProviderAction>) {
        let was_connected = self.env.connected;
        let was_configure = self.env.can_configure;
        self.env = env;
        if was_connected && !self.env.connected {
            self.connection_lost(actions);
        } else if was_configure && !self.env.can_configure {
            self.reset_draft_from_stored();
            self.unsent = PartSet::default();
            self.argument_note = None;
            self.variable_note = None;
            self.waiting = Waiting::default();
        }
    }

    fn connection_lost(&mut self, actions: &mut Vec<ProviderAction>) {
        if self.in_flight.take().is_some() {
            actions.push(ProviderAction::Notice(notice(
                texts::SAVE_UNKNOWN_NOTICE_ID,
                texts::SAVE_UNKNOWN_NOTICE,
            )));
        }
        self.waiting = Waiting::default();
        self.check_request = None;
        self.argument_note = None;
        self.variable_note = None;
        self.epoch = self.epoch.wrapping_add(1);
        self.reset_draft_from_stored();
        self.unsent = PartSet::default();
    }

    fn apply_stored(&mut self, new_stored: StoredSettings) {
        if new_stored == self.stored {
            return;
        }
        let old = std::mem::replace(&mut self.stored, new_stored);
        self.provider_id = self.stored.provider_id.clone();
        merge_live_settings(&mut self.draft, &old, &self.stored, &mut self.next_row_id);
    }

    fn apply_record(&mut self, record: Option<ProviderRecord>) {
        match record {
            Some(record) if record.provider_id != self.provider_id => {}
            other => self.record = other,
        }
    }

    fn reset_draft_from_stored(&mut self) {
        self.draft = DraftForm::from_stored(&self.stored, &mut self.next_row_id);
    }

    fn toggle_switch(
        &mut self,
        value: bool,
        id_source: &mut dyn FnMut() -> Result<String, IdError>,
        actions: &mut Vec<ProviderAction>,
    ) {
        if self.draft.enabled == value {
            return;
        }
        self.draft.enabled = value;
        self.trigger_part(PartSet::ENABLED, id_source, actions);
    }

    fn add_argument(
        &mut self,
        id_source: &mut dyn FnMut() -> Result<String, IdError>,
        actions: &mut Vec<ProviderAction>,
    ) {
        let id = take_row_id(&mut self.next_row_id);
        self.draft.arguments.push(ArgumentRow {
            id,
            text: String::new(),
        });
        self.unsent.remove(PartSet::ARGUMENTS);
        self.trigger_part(PartSet::ARGUMENTS, id_source, actions);
    }

    fn remove_argument(
        &mut self,
        id: RowId,
        id_source: &mut dyn FnMut() -> Result<String, IdError>,
        actions: &mut Vec<ProviderAction>,
    ) {
        let Some(index) = self.draft.arguments.iter().position(|row| row.id == id) else {
            return;
        };
        self.draft.arguments.remove(index);
        self.unsent.remove(PartSet::ARGUMENTS);
        self.trigger_part(PartSet::ARGUMENTS, id_source, actions);
    }

    fn change_argument(&mut self, id: RowId, text: String) {
        if let Some(row) = self.draft.arguments.iter_mut().find(|row| row.id == id) {
            row.text = text;
            self.unsent.insert(PartSet::ARGUMENTS);
        }
    }

    fn submit_argument(
        &mut self,
        id: RowId,
        id_source: &mut dyn FnMut() -> Result<String, IdError>,
        actions: &mut Vec<ProviderAction>,
    ) {
        if self.draft.arguments.iter().any(|row| row.id == id) {
            self.unsent.remove(PartSet::ARGUMENTS);
            self.trigger_part(PartSet::ARGUMENTS, id_source, actions);
        }
    }

    fn add_variable(&mut self) {
        let id = take_row_id(&mut self.next_row_id);
        self.draft.variables.push(VariableRow::new(id));
    }

    fn remove_variable(
        &mut self,
        id: RowId,
        id_source: &mut dyn FnMut() -> Result<String, IdError>,
        actions: &mut Vec<ProviderAction>,
    ) {
        let Some(index) = self.draft.variables.iter().position(|row| row.id == id) else {
            return;
        };
        self.draft.variables.remove(index);
        self.unsent.remove(PartSet::VARIABLES);
        self.trigger_variables(id_source, actions);
    }

    fn change_variable_name(&mut self, id: RowId, text: String) {
        let Some(row) = self.draft.variables.iter_mut().find(|row| row.id == id) else {
            return;
        };
        if variable_identity_locked(row) {
            return;
        }
        row.name = text;
        row.touched = true;
        self.unsent.insert(PartSet::VARIABLES);
        if row.name_mark.is_some() {
            row.name_mark = check_variable_name(&row.name).err();
        }
    }

    fn change_variable_value(&mut self, id: RowId, text: String) {
        if let Some(row) = self.draft.variables.iter_mut().find(|row| row.id == id) {
            row.value = text;
            row.touched = true;
            self.unsent.insert(PartSet::VARIABLES);
        }
    }

    fn submit_variable(
        &mut self,
        id: RowId,
        id_source: &mut dyn FnMut() -> Result<String, IdError>,
        actions: &mut Vec<ProviderAction>,
    ) {
        if self.draft.variables.iter().any(|row| row.id == id) {
            self.unsent.remove(PartSet::VARIABLES);
            self.trigger_variables(id_source, actions);
        }
    }

    fn toggle_variable_sensitive(
        &mut self,
        id: RowId,
        value: bool,
        id_source: &mut dyn FnMut() -> Result<String, IdError>,
        actions: &mut Vec<ProviderAction>,
    ) {
        let Some(row) = self.draft.variables.iter_mut().find(|row| row.id == id) else {
            return;
        };
        if variable_identity_locked(row) || row.sensitive == value {
            return;
        }
        row.sensitive = value;
        if !value {
            row.redacted = false;
        }
        row.touched = true;
        self.unsent.remove(PartSet::VARIABLES);
        self.trigger_variables(id_source, actions);
    }

    fn trigger_variables(
        &mut self,
        id_source: &mut dyn FnMut() -> Result<String, IdError>,
        actions: &mut Vec<ProviderAction>,
    ) {
        if !validate_variables(&mut self.draft) {
            return;
        }
        self.trigger_part(PartSet::VARIABLES, id_source, actions);
    }

    fn trigger_part(
        &mut self,
        part: PartSet,
        id_source: &mut dyn FnMut() -> Result<String, IdError>,
        actions: &mut Vec<ProviderAction>,
    ) {
        let current = self.draft.snapshot();
        let baseline = match self.in_flight.as_ref() {
            Some(in_flight) if in_flight.parts.contains(part) => in_flight.sent.clone(),
            _ => stored_snapshot(&self.stored),
        };
        if part_equal(&current, &baseline, part) {
            if self.in_flight.is_some() {
                self.waiting.parts.remove(part);
            }
            return;
        }
        if self.in_flight.is_some() {
            copy_part(&mut self.waiting.snapshot, &current, part);
            self.waiting.parts.insert(part);
            return;
        }
        self.start_save(part, &current, id_source, actions);
    }

    fn start_save(
        &mut self,
        mut parts: PartSet,
        draft_parts: &DraftParts,
        id_source: &mut dyn FnMut() -> Result<String, IdError>,
        actions: &mut Vec<ProviderAction>,
    ) -> bool {
        if parts.contains(PartSet::VARIABLES) && !snapshot_variables_valid(draft_parts) {
            parts.remove(PartSet::VARIABLES);
        }
        if parts.is_empty() {
            return false;
        }
        let input = build_update(&self.stored, draft_parts, parts);
        let command_id = match new_command_id(&mut *id_source) {
            Ok(command_id) => command_id,
            Err(error) => {
                actions.push(ProviderAction::Notice(notice(
                    texts::ID_FAILED_NOTICE_ID,
                    texts::id_failure_notice(error.message()),
                )));
                return false;
            }
        };
        self.in_flight = Some(SaveInFlight {
            command_id: command_id.clone(),
            parts,
            sent: draft_parts.clone(),
            epoch: self.epoch,
        });
        actions.push(ProviderAction::Save(SaveRequest { command_id, input }));
        true
    }

    fn apply_save_reply(
        &mut self,
        command_id: &str,
        result: Result<LocalAgentSettingsReply, ClientError>,
        id_source: &mut dyn FnMut() -> Result<String, IdError>,
        actions: &mut Vec<ProviderAction>,
    ) {
        let Some(in_flight) = self.in_flight.take() else {
            return;
        };
        if in_flight.command_id != command_id {
            self.in_flight = Some(in_flight);
            return;
        }
        let pre_snapshot = stored_snapshot(&self.stored);
        match result {
            Ok(reply) => self.save_succeeded(&in_flight, reply, &pre_snapshot),
            Err(error) => self.save_refused(&in_flight, &error, actions),
        }
        self.send_waiting(id_source, actions);
    }

    fn save_succeeded(
        &mut self,
        in_flight: &SaveInFlight,
        reply: LocalAgentSettingsReply,
        pre_snapshot: &DraftParts,
    ) {
        let new_stored = stored_from_view(&reply.settings);
        self.provider_id = new_stored.provider_id.clone();
        self.stored = new_stored;
        if in_flight.parts.contains(PartSet::ARGUMENTS) {
            self.argument_note = None;
        }
        if in_flight.parts.contains(PartSet::VARIABLES) {
            self.variable_note = None;
        }
        self.reconcile_sent(in_flight, pre_snapshot);
    }

    fn reconcile_sent(&mut self, in_flight: &SaveInFlight, pre_snapshot: &DraftParts) {
        let stored_parts = stored_snapshot(&self.stored);
        let same_session = self.open && in_flight.epoch == self.epoch;
        let parts = [
            PartSet::ENABLED,
            PartSet::DISPLAY_NAME,
            PartSet::EXECUTABLE,
            PartSet::ARGUMENTS,
            PartSet::VARIABLES,
        ];
        for part in parts {
            if !in_flight.parts.contains(part) {
                continue;
            }
            let current = self.draft.snapshot();
            let baseline = if same_session {
                &in_flight.sent
            } else {
                pre_snapshot
            };
            if part_equal(&current, baseline, part) {
                self.adopt_stored_part(part, &stored_parts);
            }
        }
    }

    fn adopt_stored_part(&mut self, part: PartSet, stored_parts: &DraftParts) {
        if part.contains(PartSet::ENABLED) {
            self.draft.enabled = stored_parts.enabled;
        }
        if part.contains(PartSet::DISPLAY_NAME) {
            self.draft.display_name = stored_parts.display_name.clone();
        }
        if part.contains(PartSet::EXECUTABLE) {
            self.draft.executable = stored_parts.executable.clone();
        }
        if part.contains(PartSet::ARGUMENTS) {
            adopt_arguments(
                &mut self.draft,
                &mut self.next_row_id,
                &stored_parts.arguments,
            );
        }
        if part.contains(PartSet::VARIABLES) {
            adopt_variables(
                &mut self.draft,
                &mut self.next_row_id,
                &self.stored.environment_variables,
            );
        }
    }

    fn save_refused(
        &mut self,
        in_flight: &SaveInFlight,
        error: &ClientError,
        actions: &mut Vec<ProviderAction>,
    ) {
        let words = texts::local_refusal_words(error);
        actions.push(ProviderAction::Notice(notice(
            texts::SAVE_REFUSED_NOTICE_ID,
            texts::save_refusal_notice(&words),
        )));
        if self.open && in_flight.epoch == self.epoch {
            self.revert_refused_single_parts(in_flight);
            if in_flight.parts.contains(PartSet::ARGUMENTS) {
                self.argument_note = Some(texts::list_refusal_note(&words));
            }
            if in_flight.parts.contains(PartSet::VARIABLES) {
                self.variable_note = Some(texts::list_refusal_note(&words));
            }
        }
    }

    fn revert_refused_single_parts(&mut self, in_flight: &SaveInFlight) {
        let parts = in_flight.parts;
        if parts.contains(PartSet::ENABLED) && self.draft.enabled == in_flight.sent.enabled {
            self.draft.enabled = self.stored.enabled;
        }
        if parts.contains(PartSet::DISPLAY_NAME)
            && self.draft.display_name == in_flight.sent.display_name
        {
            self.draft.display_name = self.stored.display_name.clone().unwrap_or_default();
        }
        if parts.contains(PartSet::EXECUTABLE) && self.draft.executable == in_flight.sent.executable
        {
            self.draft.executable = self.stored.executable.clone();
        }
    }

    fn send_waiting(
        &mut self,
        id_source: &mut dyn FnMut() -> Result<String, IdError>,
        actions: &mut Vec<ProviderAction>,
    ) {
        if self.in_flight.is_some() || self.waiting.parts.is_empty() {
            return;
        }
        let waiting = std::mem::take(&mut self.waiting);
        let mut parts = waiting.parts;
        let stored_parts = stored_snapshot(&self.stored);
        let all_parts = [
            PartSet::ENABLED,
            PartSet::DISPLAY_NAME,
            PartSet::EXECUTABLE,
            PartSet::ARGUMENTS,
            PartSet::VARIABLES,
        ];
        for part in all_parts {
            if parts.contains(part) && part_equal(&waiting.snapshot, &stored_parts, part) {
                parts.remove(part);
            }
        }
        if parts.contains(PartSet::VARIABLES) && !snapshot_variables_valid(&waiting.snapshot) {
            parts.remove(PartSet::VARIABLES);
        }
        if parts.is_empty() {
            return;
        }
        self.start_save(parts, &waiting.snapshot, id_source, actions);
    }

    fn press_check(
        &mut self,
        id_source: &mut dyn FnMut() -> Result<String, IdError>,
        actions: &mut Vec<ProviderAction>,
    ) {
        if !self.check_enabled() {
            return;
        }
        let command_id = match new_command_id(&mut *id_source) {
            Ok(command_id) => command_id,
            Err(error) => {
                actions.push(ProviderAction::Notice(notice(
                    texts::ID_FAILED_NOTICE_ID,
                    texts::id_failure_notice(error.message()),
                )));
                return;
            }
        };
        self.check_request = Some(command_id.clone());
        actions.push(ProviderAction::Check(CheckRequest {
            command_id,
            provider_id: self.provider_id.clone(),
        }));
    }

    fn apply_check_reply(
        &mut self,
        command_id: &str,
        result: Result<CheckRequestReply, ClientError>,
        actions: &mut Vec<ProviderAction>,
    ) {
        if self.check_request.as_deref() != Some(command_id) {
            return;
        }
        self.check_request = None;
        match result {
            Ok(reply) => {
                self.record = reply
                    .provider_records
                    .into_iter()
                    .find(|record| record.provider_id == self.provider_id);
            }
            Err(error) => {
                let words = texts::local_refusal_words(&error);
                actions.push(ProviderAction::Notice(notice(
                    texts::CHECK_FAILED_NOTICE_ID,
                    texts::check_failure_notice(&words),
                )));
            }
        }
    }
}

pub fn take_row_id(next_id: &mut RowId) -> RowId {
    let id = *next_id;
    *next_id = next_id.saturating_add(1);
    id
}

fn notice(id: &'static str, text: impl Into<String>) -> Notice {
    Notice::timed(id, NoticeKind::Error, text)
}

#[cfg(test)]
#[path = "providers_form_model_tests.rs"]
mod tests;
