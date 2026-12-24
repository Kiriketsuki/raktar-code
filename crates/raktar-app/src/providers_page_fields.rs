//! Field entities and live data mapping of the providers page.

use std::collections::HashSet;

use gpui::{AppContext, Context, Entity, Window};
use raktar_client::ProviderRecord;

use crate::control_look::control_focus_handle;
use crate::environment_data::EnvironmentViewData;
use crate::environment_parts::{EnvironmentParts, LocalAgentSettings as StoredSettings};
use crate::open_parts_state::OpenPartsState;
use crate::providers_form_model::{DEFAULT_PROVIDER_ID, ProviderEnvironment, ProvidersEvent};
use crate::providers_form_rows::{RowId, VariableRow, variable_identity_locked};
use crate::providers_page::{FieldKind, FieldSlot, ProvidersPage};
use crate::providers_page_layout::{argument_field_width, half_field_width, variable_field_widths};
use crate::providers_texts as texts;
use crate::text_field::{
    FieldMode, TextConfig, TextEvent, TextFieldProps, TextFieldView, TextKey, TextModel,
};

const ENVIRONMENT_FALLBACK_NAME: &str = "The environment";
const PROVIDER_RECORD_UNREADABLE_LOG_EVENT: &str = "provider_record_unreadable";

#[derive(Clone, Copy)]
struct FieldWidths {
    single: f32,
    argument: f32,
    variable_name: f32,
    variable_value: f32,
}

fn field_widths(content_width: f32) -> FieldWidths {
    let (variable_name, variable_value) = variable_field_widths(content_width);
    FieldWidths {
        single: half_field_width(content_width),
        argument: argument_field_width(content_width),
        variable_name,
        variable_value,
    }
}

fn numbered_label(label: &str, index: usize) -> String {
    format!("{label} {}", index.saturating_add(1))
}

impl ProvidersPage {
    pub(crate) fn sync_fields(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        content_width: f32,
    ) {
        let display_value = self.model.draft().display_name.clone();
        let executable_value = self.model.draft().executable.clone();
        let arguments: Vec<(RowId, String)> = self
            .model
            .arguments()
            .iter()
            .map(|row| (row.id, row.text.clone()))
            .collect();
        let variables: Vec<VariableRow> = self.model.variables().to_vec();
        let widths = field_widths(content_width);
        self.ensure_single_fields(&display_value, &executable_value, widths, window, cx);
        self.ensure_argument_fields(&arguments, widths, window, cx);
        self.ensure_variable_fields(&variables, widths, window, cx);
        self.prune_fields(&arguments, &variables);
        let editable = self.model.editable();
        let mode = if editable {
            FieldMode::Editable
        } else {
            FieldMode::Disabled
        };
        self.sync_single_fields(&display_value, &executable_value, widths, mode, window, cx);
        self.sync_argument_fields(&arguments, widths, mode, window, cx);
        self.sync_variable_fields(&variables, widths, editable, mode, window, cx);
        self.ensure_row_focus(&arguments, &variables, cx);
    }

    fn ensure_single_fields(
        &mut self,
        display_value: &str,
        executable_value: &str,
        widths: FieldWidths,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.display_name.is_none() {
            let slot = make_field_slot(
                cx,
                window,
                self.open_parts.clone(),
                FieldKind::DisplayName,
                texts::DISPLAY_NAME_LABEL,
                widths.single,
                TextConfig::single_line(),
                display_value,
            );
            self.display_name = Some(slot);
        }
        if self.executable.is_none() {
            let slot = make_field_slot(
                cx,
                window,
                self.open_parts.clone(),
                FieldKind::Executable,
                texts::EXECUTABLE_LABEL,
                widths.single,
                TextConfig::single_line(),
                executable_value,
            );
            self.executable = Some(slot);
        }
    }

    fn ensure_argument_fields(
        &mut self,
        arguments: &[(RowId, String)],
        widths: FieldWidths,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for (index, (id, text)) in arguments.iter().enumerate() {
            if self.arguments.contains_key(id) {
                continue;
            }
            let label = numbered_label(texts::ARGUMENT_LABEL, index);
            let slot = make_field_slot(
                cx,
                window,
                self.open_parts.clone(),
                FieldKind::Argument(*id),
                &label,
                widths.argument,
                TextConfig::single_line(),
                text,
            );
            self.arguments.insert(*id, slot);
        }
    }

    fn ensure_variable_fields(
        &mut self,
        variables: &[VariableRow],
        widths: FieldWidths,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for (index, row) in variables.iter().enumerate() {
            if !self.variable_names.contains_key(&row.id) {
                let label = numbered_label(texts::VARIABLE_NAME_FIELD_LABEL, index);
                let slot = make_field_slot(
                    cx,
                    window,
                    self.open_parts.clone(),
                    FieldKind::VariableName(row.id),
                    &label,
                    widths.variable_name,
                    TextConfig::single_line(),
                    &row.name,
                );
                self.variable_names.insert(row.id, slot);
            }
            if !self.variable_values.contains_key(&row.id) {
                let label = numbered_label(texts::VARIABLE_VALUE_FIELD_LABEL, index);
                let config = if row.sensitive {
                    TextConfig::single_line().hidden()
                } else {
                    TextConfig::single_line()
                };
                let slot = make_field_slot(
                    cx,
                    window,
                    self.open_parts.clone(),
                    FieldKind::VariableValue(row.id),
                    &label,
                    widths.variable_value,
                    config,
                    &row.value,
                );
                self.variable_values.insert(row.id, slot);
            }
        }
    }

    fn prune_fields(&mut self, arguments: &[(RowId, String)], variables: &[VariableRow]) {
        let argument_ids: HashSet<RowId> = arguments.iter().map(|(id, _)| *id).collect();
        let variable_ids: HashSet<RowId> = variables.iter().map(|row| row.id).collect();
        self.arguments.retain(|id, _| argument_ids.contains(id));
        self.variable_names
            .retain(|id, _| variable_ids.contains(id));
        self.variable_values
            .retain(|id, _| variable_ids.contains(id));
        self.remove_argument_focus
            .retain(|id, _| argument_ids.contains(id));
        self.remove_variable_focus
            .retain(|id, _| variable_ids.contains(id));
        self.sensitive_focus
            .retain(|id, _| variable_ids.contains(id));
    }

    fn ensure_row_focus(
        &mut self,
        arguments: &[(RowId, String)],
        variables: &[VariableRow],
        cx: &mut Context<Self>,
    ) {
        for (id, _) in arguments {
            self.remove_argument_focus
                .entry(*id)
                .or_insert_with(|| control_focus_handle(cx));
        }
        for row in variables {
            self.sensitive_focus
                .entry(row.id)
                .or_insert_with(|| control_focus_handle(cx));
            self.remove_variable_focus
                .entry(row.id)
                .or_insert_with(|| control_focus_handle(cx));
        }
    }

    fn sync_single_fields(
        &self,
        display_value: &str,
        executable_value: &str,
        widths: FieldWidths,
        mode: FieldMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(slot) = self.display_name.as_ref() {
            sync_field_entity(
                &slot.entity,
                display_value,
                false,
                widths.single,
                mode,
                false,
                false,
                texts::DISPLAY_NAME_LABEL,
                window,
                cx,
            );
        }
        if let Some(slot) = self.executable.as_ref() {
            sync_field_entity(
                &slot.entity,
                executable_value,
                false,
                widths.single,
                mode,
                false,
                false,
                texts::EXECUTABLE_LABEL,
                window,
                cx,
            );
        }
    }

    fn sync_argument_fields(
        &self,
        arguments: &[(RowId, String)],
        widths: FieldWidths,
        mode: FieldMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for (index, (id, text)) in arguments.iter().enumerate() {
            if let Some(slot) = self.arguments.get(id) {
                let label = numbered_label(texts::ARGUMENT_LABEL, index);
                sync_field_entity(
                    &slot.entity,
                    text,
                    false,
                    widths.argument,
                    mode,
                    false,
                    false,
                    &label,
                    window,
                    cx,
                );
            }
        }
    }

    fn sync_variable_fields(
        &self,
        variables: &[VariableRow],
        widths: FieldWidths,
        editable: bool,
        mode: FieldMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for (index, row) in variables.iter().enumerate() {
            if let Some(slot) = self.variable_names.get(&row.id) {
                let name_mode = if !editable {
                    FieldMode::Disabled
                } else if variable_identity_locked(row) {
                    FieldMode::ReadOnly
                } else {
                    FieldMode::Editable
                };
                sync_field_entity(
                    &slot.entity,
                    &row.name,
                    false,
                    widths.variable_name,
                    name_mode,
                    false,
                    row.name_mark.is_some(),
                    &numbered_label(texts::VARIABLE_NAME_FIELD_LABEL, index),
                    window,
                    cx,
                );
            }
            if let Some(slot) = self.variable_values.get(&row.id) {
                sync_field_entity(
                    &slot.entity,
                    &row.value,
                    row.sensitive,
                    widths.variable_value,
                    mode,
                    row.sensitive,
                    false,
                    &numbered_label(texts::VARIABLE_VALUE_FIELD_LABEL, index),
                    window,
                    cx,
                );
            }
        }
    }

    fn on_text_event(
        &mut self,
        kind: FieldKind,
        field: &Entity<TextFieldView>,
        event: &TextEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let next = match event {
            TextEvent::Changed => Some(changed_event(kind, field.read(cx).value())),
            TextEvent::Key(key)
                if key.key == TextKey::Enter
                    && !key.shift
                    && !key.alt
                    && !key.repeat
                    && !key.composition_open =>
            {
                Some(submitted_event(kind))
            }
            TextEvent::FocusOut => Some(submitted_event(kind)),
            _ => None,
        };
        if let Some(event) = next {
            self.dispatch(event, cx);
        }
    }
}

fn changed_event(kind: FieldKind, text: String) -> ProvidersEvent {
    match kind {
        FieldKind::DisplayName => ProvidersEvent::DisplayNameChanged(text),
        FieldKind::Executable => ProvidersEvent::ExecutableChanged(text),
        FieldKind::Argument(id) => ProvidersEvent::ArgumentChanged(id, text),
        FieldKind::VariableName(id) => ProvidersEvent::VariableNameChanged(id, text),
        FieldKind::VariableValue(id) => ProvidersEvent::VariableValueChanged(id, text),
    }
}

fn submitted_event(kind: FieldKind) -> ProvidersEvent {
    match kind {
        FieldKind::DisplayName => ProvidersEvent::DisplayNameSubmitted,
        FieldKind::Executable => ProvidersEvent::ExecutableSubmitted,
        FieldKind::Argument(id) => ProvidersEvent::ArgumentSubmitted(id),
        FieldKind::VariableName(id) => ProvidersEvent::VariableNameSubmitted(id),
        FieldKind::VariableValue(id) => ProvidersEvent::VariableValueSubmitted(id),
    }
}

#[allow(clippy::too_many_arguments)]
fn make_field_slot(
    cx: &mut Context<ProvidersPage>,
    window: &mut Window,
    open_parts: Entity<OpenPartsState>,
    kind: FieldKind,
    label: &str,
    width: f32,
    config: TextConfig,
    initial: &str,
) -> FieldSlot {
    let props = TextFieldProps::new(label).width(width);
    let model = TextModel::new(config);
    let field = cx.new(|cx| TextFieldView::new(window, cx, open_parts, model, props));
    field.update(cx, |field, cx| field.set_value(initial, window, cx));
    let subscription = cx.subscribe_in(
        &field,
        window,
        move |this: &mut ProvidersPage,
              field: &Entity<TextFieldView>,
              event: &TextEvent,
              window: &mut Window,
              cx: &mut Context<ProvidersPage>| {
            this.on_text_event(kind, field, event, window, cx);
        },
    );
    FieldSlot {
        entity: field,
        _subscription: subscription,
    }
}

#[allow(clippy::too_many_arguments)]
fn sync_field_entity(
    field: &Entity<TextFieldView>,
    value: &str,
    fresh_history: bool,
    width: f32,
    mode: FieldMode,
    hidden: bool,
    invalid: bool,
    label: &str,
    window: &mut Window,
    cx: &mut Context<ProvidersPage>,
) {
    let value = value.to_string();
    let label = label.to_string();
    field.update(cx, |field, cx| {
        if (field.width() - width).abs() > 0.01 {
            field.set_width_quiet(width, cx);
        }
        let clear_history =
            fresh_history && value.is_empty() && (field.undo_depth() > 0 || field.redo_depth() > 0);
        if field.value().as_str() != value || clear_history {
            if fresh_history {
                field.set_value(&value, window, cx);
            } else {
                field.restore_value(&value, window, cx);
            }
        }
        if field.mode() != mode {
            field.set_mode(mode, window, cx);
        }
        if field.hidden() != hidden {
            field.set_hidden(hidden, window, cx);
        }
        if field.invalid() != invalid {
            field.set_invalid(invalid, cx);
        }
        if field.label() != label {
            field.set_label(label, cx);
        }
    });
}

pub(crate) fn default_stored_settings() -> StoredSettings {
    StoredSettings {
        provider_id: DEFAULT_PROVIDER_ID.to_string(),
        enabled: true,
        display_name: None,
        executable: String::new(),
        arguments: Vec::new(),
        environment_variables: Vec::new(),
    }
}

pub(crate) fn stored_and_record(
    parts: &EnvironmentParts,
) -> (StoredSettings, Option<ProviderRecord>) {
    let stored = parts
        .local_agent_settings
        .first()
        .cloned()
        .unwrap_or_else(default_stored_settings);
    let record = parts
        .provider_records
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(local_record)
        .find(|record| record.provider_id == stored.provider_id);
    (stored, record)
}

fn local_record(value: &serde_json::Value) -> Option<ProviderRecord> {
    match serde_json::from_value(value.clone()) {
        Ok(record) => Some(record),
        Err(_) => {
            let provider_id = value
                .get("provider_id")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("");
            crate::app_log_writer::log_event(
                PROVIDER_RECORD_UNREADABLE_LOG_EVENT,
                &[("provider_id", provider_id)],
            );
            None
        }
    }
}

pub(crate) fn environment_name(environment: &EnvironmentViewData) -> String {
    let name = environment
        .parts()
        .and_then(|parts| parts.environment_profile.get("display_name"))
        .and_then(serde_json::Value::as_str)
        .unwrap_or("");
    if name.is_empty() {
        ENVIRONMENT_FALLBACK_NAME.to_string()
    } else {
        name.to_string()
    }
}

// Slice 1 local sessions get every scope. The client does not expose session scopes.
pub(crate) fn local_session_environment(
    connected: bool,
    environment_name: String,
) -> ProviderEnvironment {
    ProviderEnvironment {
        connected,
        can_configure: true,
        can_operate: true,
        environment_name,
    }
}
