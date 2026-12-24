//! Field entities and live data mapping of the providers page.

use std::collections::HashSet;

use gpui::{AppContext, Context, Entity, Window};
use raktar_client::ProviderRecord;

use crate::environment_data::EnvironmentViewData;
use crate::environment_parts::{EnvironmentParts, LocalAgentSettings as StoredSettings};
use crate::open_parts_state::OpenPartsState;
use crate::providers_form_model::{DEFAULT_PROVIDER_ID, ProvidersEvent};
use crate::providers_form_rows::{RowId, VariableRow, variable_identity_locked};
use crate::providers_page::{FieldKind, FieldSlot, ProvidersPage};
use crate::providers_texts as texts;
use crate::text_field::{
    FieldMode, TextConfig, TextEvent, TextFieldProps, TextFieldView, TextKey, TextModel,
};
use crate::theme::{
    PROVIDERS_ARGUMENT_WIDTH, PROVIDERS_NAME_WIDTH, PROVIDERS_VALUE_WIDTH, TEXT_FIELD_DEFAULT_WIDTH,
};

const ENVIRONMENT_FALLBACK_NAME: &str = "The environment";

impl ProvidersPage {
    pub(crate) fn sync_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let display_value = self.model.draft().display_name.clone();
        let executable_value = self.model.draft().executable.clone();
        let arguments: Vec<(RowId, String)> = self
            .model
            .arguments()
            .iter()
            .map(|row| (row.id, row.text.clone()))
            .collect();
        let variables: Vec<VariableRow> = self.model.variables().to_vec();
        self.ensure_single_fields(&display_value, &executable_value, window, cx);
        self.ensure_argument_fields(&arguments, window, cx);
        self.ensure_variable_fields(&variables, window, cx);
        self.prune_fields(&arguments, &variables);
        self.sync_text_fields(
            &display_value,
            &executable_value,
            &arguments,
            &variables,
            window,
            cx,
        );
        self.ensure_row_focus(&arguments, &variables, cx);
    }

    fn ensure_single_fields(
        &mut self,
        display_value: &str,
        executable_value: &str,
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
                TEXT_FIELD_DEFAULT_WIDTH,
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
                TEXT_FIELD_DEFAULT_WIDTH,
                TextConfig::single_line(),
                executable_value,
            );
            self.executable = Some(slot);
        }
    }

    fn ensure_argument_fields(
        &mut self,
        arguments: &[(RowId, String)],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for (index, (id, text)) in arguments.iter().enumerate() {
            if self.arguments.contains_key(id) {
                continue;
            }
            let label = format!("{} {}", texts::ARGUMENT_LABEL, index.saturating_add(1));
            let slot = make_field_slot(
                cx,
                window,
                self.open_parts.clone(),
                FieldKind::Argument(*id),
                &label,
                PROVIDERS_ARGUMENT_WIDTH,
                TextConfig::single_line(),
                text,
            );
            self.arguments.insert(*id, slot);
        }
    }

    fn ensure_variable_fields(
        &mut self,
        variables: &[VariableRow],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for (index, row) in variables.iter().enumerate() {
            if !self.variable_names.contains_key(&row.id) {
                let label = format!(
                    "{} {}",
                    texts::VARIABLE_NAME_FIELD_LABEL,
                    index.saturating_add(1)
                );
                let slot = make_field_slot(
                    cx,
                    window,
                    self.open_parts.clone(),
                    FieldKind::VariableName(row.id),
                    &label,
                    PROVIDERS_NAME_WIDTH,
                    TextConfig::single_line(),
                    &row.name,
                );
                self.variable_names.insert(row.id, slot);
            }
            if !self.variable_values.contains_key(&row.id) {
                let label = format!(
                    "{} {}",
                    texts::VARIABLE_VALUE_FIELD_LABEL,
                    index.saturating_add(1)
                );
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
                    PROVIDERS_VALUE_WIDTH,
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
            if !self.remove_argument_focus.contains_key(id) {
                let handle = cx.focus_handle().tab_stop(true);
                self.remove_argument_focus.insert(*id, handle);
            }
        }
        for row in variables {
            if !self.sensitive_focus.contains_key(&row.id) {
                let handle = cx.focus_handle().tab_stop(true);
                self.sensitive_focus.insert(row.id, handle);
            }
            if !self.remove_variable_focus.contains_key(&row.id) {
                let handle = cx.focus_handle().tab_stop(true);
                self.remove_variable_focus.insert(row.id, handle);
            }
        }
    }

    fn sync_text_fields(
        &self,
        display_value: &str,
        executable_value: &str,
        arguments: &[(RowId, String)],
        variables: &[VariableRow],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let editable = self.model.editable();
        let mode = if editable {
            FieldMode::Editable
        } else {
            FieldMode::Disabled
        };
        self.sync_single_fields(display_value, executable_value, mode, window, cx);
        self.sync_argument_fields(arguments, mode, window, cx);
        self.sync_variable_fields(variables, editable, mode, window, cx);
    }

    fn sync_single_fields(
        &self,
        display_value: &str,
        executable_value: &str,
        mode: FieldMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(slot) = self.display_name.as_ref() {
            sync_field_entity(
                &slot.entity,
                display_value,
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
        mode: FieldMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for (index, (id, text)) in arguments.iter().enumerate() {
            if let Some(slot) = self.arguments.get(id) {
                let label = format!("{} {}", texts::ARGUMENT_LABEL, index.saturating_add(1));
                sync_field_entity(&slot.entity, text, mode, false, false, &label, window, cx);
            }
        }
    }

    fn sync_variable_fields(
        &self,
        variables: &[VariableRow],
        editable: bool,
        mode: FieldMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for (index, row) in variables.iter().enumerate() {
            let name_label = format!(
                "{} {}",
                texts::VARIABLE_NAME_FIELD_LABEL,
                index.saturating_add(1)
            );
            let value_label = format!(
                "{} {}",
                texts::VARIABLE_VALUE_FIELD_LABEL,
                index.saturating_add(1)
            );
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
                    name_mode,
                    false,
                    row.name_mark.is_some(),
                    &name_label,
                    window,
                    cx,
                );
            }
            if let Some(slot) = self.variable_values.get(&row.id) {
                sync_field_entity(
                    &slot.entity,
                    &row.value,
                    mode,
                    row.sensitive,
                    false,
                    &value_label,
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
        if field.value().as_str() != value {
            field.restore_value(&value, window, cx);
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
    serde_json::from_value(value.clone()).ok()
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
