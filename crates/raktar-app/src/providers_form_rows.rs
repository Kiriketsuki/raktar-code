//! Rows, variable name rules and request building of the providers form.

use std::fmt;

use raktar_client::{
    LocalAgentSettingsUpdate, LocalAgentSettingsView, LocalAgentVariable as ClientVariable,
    ProviderRecord, ProviderStatus,
};

use crate::catalog_data::ThreadRow;
use crate::environment_parts::{
    LocalAgentSettings as StoredSettings, LocalAgentVariable as StoredVariable,
};

pub const ENVIRONMENT_NAME_MAX_UNITS: usize = 128;
pub const IN_FLIGHT_RUN_STATUSES: [&str; 3] = ["preparing", "starting", "running"];
const PROVIDER_STATUS_WARNING: ProviderStatus = ProviderStatus::Warning;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VariableNameIssue {
    Empty,
    TooLong,
    BadCharacter,
}

/// Trim the ECMAScript white space and line terminator set at both ends.
pub fn trim_white_space(text: &str) -> &str {
    text.trim_matches(is_ecmascript_white_space)
}

fn is_ecmascript_white_space(character: char) -> bool {
    matches!(
        character,
        '\u{0009}'
            | '\u{000A}'
            | '\u{000B}'
            | '\u{000C}'
            | '\u{000D}'
            | '\u{0020}'
            | '\u{00A0}'
            | '\u{1680}'
            | '\u{2000}'
            ..='\u{200A}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202F}'
                | '\u{205F}'
                | '\u{3000}'
                | '\u{FEFF}'
    )
}

/// Trim the name and check the rule of spec 06 for an environment variable name.
pub fn check_variable_name(text: &str) -> Result<String, VariableNameIssue> {
    let trimmed = trim_white_space(text);
    if trimmed.is_empty() {
        return Err(VariableNameIssue::Empty);
    }
    if trimmed.encode_utf16().count() > ENVIRONMENT_NAME_MAX_UNITS {
        return Err(VariableNameIssue::TooLong);
    }
    let mut characters = trimmed.chars();
    let first = characters.next().ok_or(VariableNameIssue::Empty)?;
    if !(first.is_ascii_alphabetic() || first == '_') {
        return Err(VariableNameIssue::BadCharacter);
    }
    if !characters.all(|character| character.is_ascii_alphanumeric() || character == '_') {
        return Err(VariableNameIssue::BadCharacter);
    }
    Ok(trimmed.to_string())
}

pub fn record_is_checking(record: &ProviderRecord) -> bool {
    record.status == PROVIDER_STATUS_WARNING && !record.found && record.message.is_none()
}

pub fn count_runs_in_flight(threads: &[ThreadRow], provider_id: &str) -> usize {
    threads
        .iter()
        .filter(|thread| thread.provider == provider_id)
        .filter(|thread| {
            thread.presented_run.as_ref().is_some_and(|run| {
                IN_FLIGHT_RUN_STATUSES
                    .iter()
                    .any(|status| *status == run.status.as_str())
            })
        })
        .count()
}

pub type RowId = u64;

#[derive(Clone, PartialEq, Eq)]
pub struct ArgumentRow {
    pub id: RowId,
    pub text: String,
}

impl fmt::Debug for ArgumentRow {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ArgumentRow")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct VariableRow {
    pub id: RowId,
    pub name: String,
    pub value: String,
    pub sensitive: bool,
    pub redacted: bool,
    pub touched: bool,
    pub name_mark: Option<VariableNameIssue>,
}

impl VariableRow {
    pub fn new(id: RowId) -> Self {
        Self {
            id,
            name: String::new(),
            value: String::new(),
            sensitive: true,
            redacted: false,
            touched: false,
            name_mark: None,
        }
    }
}

impl fmt::Debug for VariableRow {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("VariableRow")
            .field("id", &self.id)
            .field("sensitive", &self.sensitive)
            .field("redacted", &self.redacted)
            .field("touched", &self.touched)
            .field("name_mark", &self.name_mark)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct VariableDraft {
    pub name: String,
    pub value: String,
    pub sensitive: bool,
    pub redacted: bool,
}

impl fmt::Debug for VariableDraft {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("VariableDraft")
            .field("name", &self.name)
            .field("sensitive", &self.sensitive)
            .field("redacted", &self.redacted)
            .finish_non_exhaustive()
    }
}

impl VariableDraft {
    pub fn from_row(row: &VariableRow) -> Self {
        let redacted = row.sensitive && row.redacted && row.value.is_empty();
        Self {
            name: trim_white_space(&row.name).to_string(),
            value: if redacted {
                String::new()
            } else {
                row.value.clone()
            },
            sensitive: row.sensitive,
            redacted,
        }
    }

    fn from_stored(variable: &StoredVariable) -> Self {
        let redacted = variable.sensitive && variable.redacted;
        Self {
            name: variable.name.clone(),
            value: if variable.sensitive {
                String::new()
            } else {
                variable.value.clone().unwrap_or_default()
            },
            sensitive: variable.sensitive,
            redacted,
        }
    }
}

#[derive(Clone, PartialEq, Eq, Default)]
pub struct DraftParts {
    pub enabled: bool,
    pub display_name: String,
    pub executable: String,
    pub arguments: Vec<String>,
    pub variables: Vec<VariableDraft>,
}

impl fmt::Debug for DraftParts {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DraftParts")
            .field("enabled", &self.enabled)
            .field("arguments", &self.arguments.len())
            .field("variables", &self.variables.len())
            .finish_non_exhaustive()
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct DraftForm {
    pub enabled: bool,
    pub display_name: String,
    pub executable: String,
    pub arguments: Vec<ArgumentRow>,
    pub variables: Vec<VariableRow>,
}

impl fmt::Debug for DraftForm {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DraftForm")
            .field("enabled", &self.enabled)
            .field("arguments", &self.arguments.len())
            .field("variables", &self.variables.len())
            .finish_non_exhaustive()
    }
}

impl DraftForm {
    pub fn from_stored(stored: &StoredSettings, next_id: &mut RowId) -> Self {
        let arguments = stored
            .arguments
            .iter()
            .map(|text| ArgumentRow {
                id: take_id(next_id),
                text: text.clone(),
            })
            .collect();
        let variables = stored
            .environment_variables
            .iter()
            .map(|variable| {
                let mut row = VariableRow::new(take_id(next_id));
                apply_stored_variable(&mut row, variable);
                row
            })
            .collect();
        Self {
            enabled: stored.enabled,
            display_name: stored.display_name.clone().unwrap_or_default(),
            executable: stored.executable.clone(),
            arguments,
            variables,
        }
    }

    pub fn snapshot(&self) -> DraftParts {
        DraftParts {
            enabled: self.enabled,
            display_name: self.display_name.clone(),
            executable: self.executable.clone(),
            arguments: self.arguments.iter().map(|row| row.text.clone()).collect(),
            variables: self
                .variables
                .iter()
                .filter(|row| row.touched)
                .map(VariableDraft::from_row)
                .collect(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PartSet(u8);

impl PartSet {
    pub const ENABLED: Self = Self(1);
    pub const DISPLAY_NAME: Self = Self(2);
    pub const EXECUTABLE: Self = Self(4);
    pub const ARGUMENTS: Self = Self(8);
    pub const VARIABLES: Self = Self(16);

    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    pub fn insert(&mut self, other: Self) {
        self.0 |= other.0;
    }

    pub fn remove(&mut self, other: Self) {
        self.0 &= !other.0;
    }

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub const fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }
}

pub fn part_equal(left: &DraftParts, right: &DraftParts, part: PartSet) -> bool {
    let mut equal = true;
    if part.contains(PartSet::ENABLED) {
        equal = equal && left.enabled == right.enabled;
    }
    if part.contains(PartSet::DISPLAY_NAME) {
        equal = equal && left.display_name == right.display_name;
    }
    if part.contains(PartSet::EXECUTABLE) {
        equal = equal && left.executable == right.executable;
    }
    if part.contains(PartSet::ARGUMENTS) {
        equal = equal && left.arguments == right.arguments;
    }
    if part.contains(PartSet::VARIABLES) {
        equal = equal && left.variables == right.variables;
    }
    equal
}

pub fn copy_part(destination: &mut DraftParts, source: &DraftParts, part: PartSet) {
    if part.contains(PartSet::ENABLED) {
        destination.enabled = source.enabled;
    }
    if part.contains(PartSet::DISPLAY_NAME) {
        destination.display_name = source.display_name.clone();
    }
    if part.contains(PartSet::EXECUTABLE) {
        destination.executable = source.executable.clone();
    }
    if part.contains(PartSet::ARGUMENTS) {
        destination.arguments = source.arguments.clone();
    }
    if part.contains(PartSet::VARIABLES) {
        destination.variables = source.variables.clone();
    }
}

pub fn snapshot_variables_valid(parts: &DraftParts) -> bool {
    parts
        .variables
        .iter()
        .all(|variable| check_variable_name(&variable.name).is_ok())
}

pub fn stored_snapshot(stored: &StoredSettings) -> DraftParts {
    DraftParts {
        enabled: stored.enabled,
        display_name: stored.display_name.clone().unwrap_or_default(),
        executable: stored.executable.clone(),
        arguments: stored.arguments.clone(),
        variables: stored
            .environment_variables
            .iter()
            .map(VariableDraft::from_stored)
            .collect(),
    }
}

pub fn build_update(
    stored: &StoredSettings,
    source: &DraftParts,
    parts: PartSet,
) -> LocalAgentSettingsUpdate {
    LocalAgentSettingsUpdate {
        enabled: enabled_for(stored, source, parts),
        display_name: display_name_for(stored, source, parts),
        executable: executable_for(stored, source, parts),
        arguments: arguments_for(stored, source, parts),
        environment_variables: variables_for(stored, source, parts),
    }
}

fn enabled_for(stored: &StoredSettings, source: &DraftParts, parts: PartSet) -> bool {
    if parts.contains(PartSet::ENABLED) {
        source.enabled
    } else {
        stored.enabled
    }
}

fn display_name_for(
    stored: &StoredSettings,
    source: &DraftParts,
    parts: PartSet,
) -> Option<String> {
    if parts.contains(PartSet::DISPLAY_NAME) {
        if source.display_name.is_empty() {
            None
        } else {
            Some(source.display_name.clone())
        }
    } else {
        stored.display_name.clone()
    }
}

fn executable_for(stored: &StoredSettings, source: &DraftParts, parts: PartSet) -> String {
    if parts.contains(PartSet::EXECUTABLE) {
        source.executable.clone()
    } else {
        stored.executable.clone()
    }
}

fn arguments_for(stored: &StoredSettings, source: &DraftParts, parts: PartSet) -> Vec<String> {
    if parts.contains(PartSet::ARGUMENTS) {
        source.arguments.clone()
    } else {
        stored.arguments.clone()
    }
}

fn variables_for(
    stored: &StoredSettings,
    source: &DraftParts,
    parts: PartSet,
) -> Vec<ClientVariable> {
    if parts.contains(PartSet::VARIABLES) {
        source.variables.iter().map(client_variable).collect()
    } else {
        stored
            .environment_variables
            .iter()
            .map(stored_client_variable)
            .collect()
    }
}

fn client_variable(variable: &VariableDraft) -> ClientVariable {
    let name = variable.name.as_str();
    if variable.sensitive {
        if variable.redacted {
            ClientVariable::redacted(name)
        } else {
            ClientVariable::sensitive(name, variable.value.clone())
        }
    } else {
        ClientVariable::plain(name, variable.value.clone())
    }
}

fn stored_client_variable(variable: &StoredVariable) -> ClientVariable {
    let value = variable.value.clone().unwrap_or_default();
    if variable.sensitive {
        if variable.redacted {
            ClientVariable::redacted(&variable.name)
        } else {
            ClientVariable::sensitive(&variable.name, value)
        }
    } else {
        ClientVariable::plain(&variable.name, value)
    }
}

pub fn stored_from_view(view: &LocalAgentSettingsView) -> StoredSettings {
    StoredSettings {
        provider_id: view.provider_id.clone(),
        enabled: view.enabled,
        display_name: view.display_name.clone(),
        executable: view.executable.clone(),
        arguments: view.arguments.clone(),
        environment_variables: view
            .environment_variables
            .iter()
            .map(|variable| StoredVariable {
                name: variable.name.clone(),
                value: if variable.sensitive {
                    None
                } else {
                    variable.value.clone()
                },
                sensitive: variable.sensitive,
                redacted: variable.redacted,
            })
            .collect(),
    }
}

pub fn variable_identity_locked(row: &VariableRow) -> bool {
    row.redacted && row.value.is_empty()
}

pub fn validate_variables(draft: &mut DraftForm) -> bool {
    let mut all_valid = true;
    for row in &mut draft.variables {
        if !row.touched {
            row.name_mark = None;
            continue;
        }
        match check_variable_name(&row.name) {
            Ok(_) => row.name_mark = None,
            Err(issue) => {
                row.name_mark = Some(issue);
                all_valid = false;
            }
        }
    }
    all_valid
}

pub fn adopt_arguments(draft: &mut DraftForm, next_id: &mut RowId, arguments: &[String]) {
    let mut old = std::mem::take(&mut draft.arguments);
    let mut rows = Vec::with_capacity(arguments.len());
    for text in arguments {
        let existing = old.iter().position(|row| row.text == *text);
        let id = match existing {
            Some(index) => old.remove(index).id,
            None => take_id(next_id),
        };
        rows.push(ArgumentRow {
            id,
            text: text.clone(),
        });
    }
    draft.arguments = rows;
}

pub fn adopt_variables(draft: &mut DraftForm, next_id: &mut RowId, variables: &[StoredVariable]) {
    let old = std::mem::take(&mut draft.variables);
    let (untouched, mut loaded): (Vec<_>, Vec<_>) = old.into_iter().partition(|row| !row.touched);
    let mut rows = Vec::with_capacity(variables.len());
    for variable in variables {
        let name = trim_white_space(&variable.name);
        let existing = loaded
            .iter()
            .position(|row| trim_white_space(&row.name) == name);
        let mut row = match existing {
            Some(index) => loaded.remove(index),
            None => VariableRow::new(take_id(next_id)),
        };
        apply_stored_variable(&mut row, variable);
        rows.push(row);
    }
    rows.extend(untouched);
    draft.variables = rows;
}

fn apply_stored_variable(row: &mut VariableRow, variable: &StoredVariable) {
    row.name = trim_white_space(&variable.name).to_string();
    row.sensitive = variable.sensitive;
    row.redacted = variable.sensitive && variable.redacted;
    row.value = if variable.sensitive {
        String::new()
    } else {
        variable.value.clone().unwrap_or_default()
    };
    row.touched = true;
    row.name_mark = None;
}

pub fn merge_live_settings(
    draft: &mut DraftForm,
    old: &StoredSettings,
    new: &StoredSettings,
    next_id: &mut RowId,
) {
    if draft.enabled == old.enabled {
        draft.enabled = new.enabled;
    }
    let old_display = old.display_name.as_deref().unwrap_or("");
    if draft.display_name == old_display {
        draft.display_name = new.display_name.clone().unwrap_or_default();
    }
    if draft.executable == old.executable {
        draft.executable = new.executable.clone();
    }
    merge_live_arguments(draft, &old.arguments, &new.arguments, next_id);
    merge_live_variables(draft, old, new, next_id);
}

fn merge_live_arguments(
    draft: &mut DraftForm,
    old: &[String],
    new: &[String],
    next_id: &mut RowId,
) {
    let current: Vec<String> = draft.arguments.iter().map(|row| row.text.clone()).collect();
    if current == old {
        adopt_arguments(draft, next_id, new);
        return;
    }
    for (index, row) in draft.arguments.iter_mut().enumerate() {
        if old.get(index) == Some(&row.text)
            && let Some(text) = new.get(index)
        {
            row.text = text.clone();
        }
    }
}

fn merge_live_variables(
    draft: &mut DraftForm,
    old: &StoredSettings,
    new: &StoredSettings,
    next_id: &mut RowId,
) {
    let old_snapshot: Vec<VariableDraft> = old
        .environment_variables
        .iter()
        .map(VariableDraft::from_stored)
        .collect();
    let current: Vec<VariableDraft> = draft
        .variables
        .iter()
        .filter(|row| row.touched)
        .map(VariableDraft::from_row)
        .collect();
    if current == old_snapshot {
        adopt_variables(draft, next_id, &new.environment_variables);
        return;
    }
    for (index, row) in draft.variables.iter_mut().enumerate() {
        if !row.touched {
            continue;
        }
        let row_snapshot = VariableDraft::from_row(row);
        if old_snapshot.get(index) == Some(&row_snapshot)
            && let Some(variable) = new.environment_variables.get(index)
        {
            apply_stored_variable(row, variable);
        }
    }
}

fn take_id(next_id: &mut RowId) -> RowId {
    let id = *next_id;
    *next_id = next_id.saturating_add(1);
    id
}
