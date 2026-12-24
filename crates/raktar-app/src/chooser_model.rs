//! Pure view model of the composer chooser, the mode rows and the send reason.
//! Spec 10 B6, B7, B8, B9, B10, B12, B15, B20, B51, B57, B79, B80, B84, B85, B88, B91.

use raktar_client::{PermissionMode, ProviderRecord, ProviderStatus};

use crate::agent_notice::{self, AgentNoticeState, AgentNoticeView};
use crate::chooser_texts;
use crate::environment_parts::LocalAgentSettings;
use crate::model_choice::{self, ModelSelection, ProviderView, StoredModelChoice, fixed_model};
use crate::permission_mode_view::{self, ModePlacement, ModeRow};

const MODEL_ROW_ID_PREFIX: &str = "chooser-model-";
const MODEL_ROW_ARIA_SEPARATOR: &str = ". ";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComposerTextState {
    Ok,
    Blank,
    TooLong { excess: usize },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChoiceContext {
    Draft {
        choice: StoredModelChoice,
        permission_mode: Option<String>,
    },
    Thread {
        choice: StoredModelChoice,
        permission_mode: String,
        pending_mode: Option<PermissionMode>,
    },
}

impl ChoiceContext {
    pub fn started_thread(&self) -> bool {
        matches!(self, Self::Thread { .. })
    }

    fn stored_choice(&self) -> &StoredModelChoice {
        match self {
            Self::Draft { choice, .. } | Self::Thread { choice, .. } => choice,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelRowState {
    Current,
    Available,
    Unavailable,
    Locked,
    Disabled,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelRow {
    pub element_id: String,
    pub provider_id: String,
    pub model_id: String,
    pub name: String,
    pub state: ModelRowState,
    pub selected: bool,
    pub enabled: bool,
    pub reason: Option<String>,
    pub aria_label: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderLine {
    pub provider_id: Option<String>,
    pub name: String,
    pub status_words: Option<&'static str>,
    pub available: bool,
    pub show_settings_control: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendOffReason {
    Sending,
    Promoting,
    ModeChangePending,
    Blank,
    TooLong { excess: usize },
    NoOperateScope,
    NoConnection,
    NoProvider,
    NoProject,
}

impl SendOffReason {
    pub fn text(self) -> String {
        match self {
            Self::Sending => chooser_texts::SEND_OFF_SENDING.to_string(),
            Self::Promoting => chooser_texts::SEND_OFF_PROMOTING.to_string(),
            Self::ModeChangePending => chooser_texts::SEND_OFF_MODE_PENDING.to_string(),
            Self::Blank => chooser_texts::SEND_OFF_BLANK.to_string(),
            Self::TooLong { excess } => chooser_texts::send_too_long_text(excess),
            Self::NoOperateScope => chooser_texts::SEND_OFF_SCOPE.to_string(),
            Self::NoConnection => chooser_texts::SEND_OFF_CONNECTION.to_string(),
            Self::NoProvider => chooser_texts::SEND_OFF_PROVIDER.to_string(),
            Self::NoProject => chooser_texts::SEND_OFF_PROJECT.to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SendControl {
    pub enabled: bool,
    pub reason: Option<SendOffReason>,
    pub reason_text: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChooserViewModel {
    pub provider_line: ProviderLine,
    pub model_rows: Vec<ModelRow>,
    pub mode_rows: Vec<ModeRow>,
    pub shown_mode: PermissionMode,
    pub mode_placement: ModePlacement,
    pub mode_label: Option<&'static str>,
    pub agent_notice: Option<AgentNoticeView>,
    pub send: SendControl,
}

pub struct ChooserInput<'a> {
    pub providers: ProviderView<'a>,
    pub context: ChoiceContext,
    pub connected: bool,
    pub can_operate: bool,
    pub check_running: bool,
    pub text: ComposerTextState,
    pub has_project: bool,
    pub sending: bool,
    pub promoting: bool,
    pub mode_command_pending: bool,
    pub notice_state: &'a AgentNoticeState,
}

fn resolve_context(input: &ChooserInput<'_>, stored: &StoredModelChoice) -> Option<ModelSelection> {
    if !input.providers.loaded {
        return None;
    }
    model_choice::resolve_model_choice(input.providers, stored, input.context.started_thread())
}

fn display_record<'a>(
    records: &'a [ProviderRecord],
    selection: Option<&ModelSelection>,
    stored: &StoredModelChoice,
) -> Option<&'a ProviderRecord> {
    let by_selection = selection.and_then(|selection| {
        records
            .iter()
            .find(|record| record.provider_id == selection.provider_id)
    });
    by_selection
        .or_else(|| {
            stored.provider_id.as_deref().and_then(|provider_id| {
                records
                    .iter()
                    .find(|record| record.provider_id == provider_id)
            })
        })
        .or_else(|| records.first())
}

fn provider_is_enabled(record: &ProviderRecord, settings: &[LocalAgentSettings]) -> bool {
    if record.status == ProviderStatus::Disabled {
        return false;
    }
    if settings.is_empty() {
        return true;
    }
    settings
        .iter()
        .any(|setting| setting.provider_id == record.provider_id && setting.enabled)
}

fn model_row(
    index: usize,
    provider_id: &str,
    model_id: &str,
    name: &str,
    state: ModelRowState,
    selected: bool,
    reason: Option<String>,
) -> ModelRow {
    let enabled = matches!(state, ModelRowState::Current | ModelRowState::Available);
    let base_name = if name.trim().is_empty() {
        model_id
    } else {
        name
    };
    let aria_label = match reason.as_deref() {
        Some(reason) => format!("{base_name}{MODEL_ROW_ARIA_SEPARATOR}{reason}"),
        None => base_name.to_string(),
    };
    ModelRow {
        element_id: format!("{MODEL_ROW_ID_PREFIX}{index}"),
        provider_id: provider_id.to_string(),
        model_id: model_id.to_string(),
        name: base_name.to_string(),
        state,
        selected,
        enabled,
        reason,
        aria_label,
    }
}

fn draft_model_rows(
    record: Option<&ProviderRecord>,
    settings: &[LocalAgentSettings],
    stored: &StoredModelChoice,
    selection: Option<&ModelSelection>,
) -> Vec<ModelRow> {
    let Some(record) = record else {
        return Vec::new();
    };
    let provider_on = provider_is_enabled(record, settings);
    let same_agent = stored
        .provider_id
        .as_deref()
        .is_none_or(|provider_id| provider_id == record.provider_id);
    let fixed_left = if same_agent {
        stored.fixed_model()
    } else {
        None
    }
    .filter(|model_id| !record.models.iter().any(|model| model.id == *model_id));
    let mut rows = Vec::new();
    if let Some(model_id) = fixed_left {
        rows.push(model_row(
            0,
            &record.provider_id,
            model_id,
            model_id,
            ModelRowState::Unavailable,
            true,
            Some(chooser_texts::MODEL_UNAVAILABLE_REASON.to_string()),
        ));
    }
    let selected_id = selection.map(|selection| selection.model_id.as_str());
    let offset = rows.len();
    rows.extend(draft_listed_rows(record, provider_on, selected_id, offset));
    rows
}

fn draft_listed_rows(
    record: &ProviderRecord,
    provider_on: bool,
    selected_id: Option<&str>,
    offset: usize,
) -> Vec<ModelRow> {
    record
        .models
        .iter()
        .enumerate()
        .map(|(index, model)| {
            let selected = selected_id == Some(model.id.as_str());
            let (state, reason) = if !provider_on {
                (
                    ModelRowState::Disabled,
                    Some(chooser_texts::MODEL_PROVIDER_OFF_REASON.to_string()),
                )
            } else if selected {
                (ModelRowState::Current, None)
            } else {
                (ModelRowState::Available, None)
            };
            model_row(
                offset + index,
                &record.provider_id,
                &model.id,
                &model.name,
                state,
                selected,
                reason,
            )
        })
        .collect()
}

fn listed_thread_model_row(
    index: usize,
    record: &ProviderRecord,
    row_model_id: &str,
    shown_model_id: &str,
) -> ModelRow {
    let selected = row_model_id == shown_model_id;
    let (state, reason) = if selected {
        (ModelRowState::Current, None)
    } else {
        (
            ModelRowState::Locked,
            Some(chooser_texts::MODEL_LOCKED_REASON.to_string()),
        )
    };
    let model = record.models.iter().find(|model| model.id == row_model_id);
    let name = model
        .map(|model| model.name.as_str())
        .unwrap_or(row_model_id);
    model_row(
        index,
        &record.provider_id,
        row_model_id,
        name,
        state,
        selected,
        reason,
    )
}

fn thread_model_rows(
    record: Option<&ProviderRecord>,
    stored: &StoredModelChoice,
    selection: Option<&ModelSelection>,
) -> Vec<ModelRow> {
    let provider_id = selection
        .map(|selection| selection.provider_id.as_str())
        .or(stored.provider_id.as_deref())
        .unwrap_or_default();
    let model_id = selection
        .map(|selection| selection.model_id.clone())
        .or_else(|| stored.model.clone())
        .unwrap_or_default();
    let mut rows = Vec::new();
    let listed = record.is_some_and(|record| {
        record.provider_id == provider_id && record.models.iter().any(|model| model.id == model_id)
    });
    if !listed && !model_id.is_empty() {
        rows.push(model_row(
            0,
            provider_id,
            &model_id,
            &model_id,
            ModelRowState::Unavailable,
            true,
            Some(chooser_texts::MODEL_UNAVAILABLE_REASON.to_string()),
        ));
    }
    let Some(record) = record else {
        return rows;
    };
    let offset = rows.len();
    let provider_rows = record.models.iter().enumerate().map(|(position, model)| {
        listed_thread_model_row(offset + position, record, &model.id, &model_id)
    });
    rows.extend(provider_rows);
    rows
}

fn provider_line(
    settings: &[LocalAgentSettings],
    record: Option<&ProviderRecord>,
    selected_provider: Option<&str>,
    available: bool,
    loading: bool,
    check_running: bool,
) -> ProviderLine {
    let provider_id = record
        .map(|record| record.provider_id.clone())
        .or_else(|| selected_provider.map(str::to_string));
    let name = model_choice::agent_display_name(settings, provider_id.as_deref())
        .unwrap_or_else(|| chooser_texts::DEFAULT_AGENT_NAME.to_string());
    let checking = check_running || record.is_some_and(agent_notice::record_is_checking);
    let status_words =
        record.map(|record| chooser_texts::provider_status_text(record.status, checking));
    ProviderLine {
        provider_id,
        name,
        status_words,
        available,
        show_settings_control: !loading && !available,
    }
}

fn stored_mode(context: &ChoiceContext) -> PermissionMode {
    match context {
        ChoiceContext::Draft {
            permission_mode, ..
        } => permission_mode_view::stored_mode(permission_mode.as_deref()),
        ChoiceContext::Thread {
            permission_mode,
            pending_mode,
            ..
        } => pending_mode
            .unwrap_or_else(|| permission_mode_view::stored_mode(Some(permission_mode.as_str()))),
    }
}

fn send_off_reason(
    input: &ChooserInput<'_>,
    started: bool,
    provider_is_available: bool,
) -> Option<SendOffReason> {
    if input.sending {
        return Some(SendOffReason::Sending);
    }
    if input.promoting {
        return Some(SendOffReason::Promoting);
    }
    if started && input.mode_command_pending {
        return Some(SendOffReason::ModeChangePending);
    }
    match input.text {
        ComposerTextState::Blank => return Some(SendOffReason::Blank),
        ComposerTextState::TooLong { excess } => {
            return Some(SendOffReason::TooLong { excess });
        }
        ComposerTextState::Ok => {}
    }
    if !input.can_operate {
        return Some(SendOffReason::NoOperateScope);
    }
    if !input.connected {
        return Some(SendOffReason::NoConnection);
    }
    if !provider_is_available {
        return Some(SendOffReason::NoProvider);
    }
    if !started && !input.has_project {
        return Some(SendOffReason::NoProject);
    }
    None
}

struct ResolvedRows {
    provider_id: Option<String>,
    provider_line: ProviderLine,
    model_rows: Vec<ModelRow>,
    record: Option<ProviderRecord>,
}

fn resolved_rows(
    input: &ChooserInput<'_>,
    stored: &StoredModelChoice,
    selection: Option<&ModelSelection>,
    available: bool,
) -> ResolvedRows {
    let started = input.context.started_thread();
    let loading = !input.providers.loaded;
    let record = display_record(input.providers.records, selection, stored).cloned();
    let model_rows = if loading {
        Vec::new()
    } else if started {
        thread_model_rows(record.as_ref(), stored, selection)
    } else {
        draft_model_rows(record.as_ref(), input.providers.settings, stored, selection)
    };
    let selected_provider = selection.map(|selection| selection.provider_id.as_str());
    let line = provider_line(
        input.providers.settings,
        record.as_ref(),
        selected_provider,
        available,
        loading,
        input.check_running,
    );
    ResolvedRows {
        provider_id: line.provider_id.clone(),
        provider_line: line,
        model_rows,
        record,
    }
}

fn notice_view(
    input: &ChooserInput<'_>,
    record: Option<&ProviderRecord>,
    provider_id: Option<&str>,
) -> Option<AgentNoticeView> {
    let name = model_choice::agent_display_name(input.providers.settings, provider_id)
        .unwrap_or_else(|| chooser_texts::DEFAULT_AGENT_NAME.to_string());
    input
        .notice_state
        .view(record, &name, input.check_running, input.can_operate)
}

pub fn chooser_view_model(input: ChooserInput<'_>) -> ChooserViewModel {
    let started = input.context.started_thread();
    let stored = input.context.stored_choice().clone();
    let draft_has_fixed = !started && stored.fixed_model().is_some();
    let available = model_choice::provider_available(
        input.providers,
        started,
        draft_has_fixed,
        stored.provider_id.as_deref(),
    );
    let selection = resolve_context(&input, &stored);
    let resolved = resolved_rows(&input, &stored, selection.as_ref(), available);
    let provider_ready = available && (started || selection.is_some());
    let record = resolved.record.as_ref();
    let record_modes = record
        .map(|record| record.permission_modes.as_slice())
        .unwrap_or(&[]);
    let shown_mode =
        permission_mode_view::effective_mode(stored_mode(&input.context), record_modes);
    let mode_rows = permission_mode_view::mode_rows(record_modes, shown_mode);
    let mode_placement = permission_mode_view::mode_placement(started, shown_mode);
    let mode_label = match mode_placement {
        ModePlacement::ChooserOnly => None,
        _ => Some(chooser_texts::permission_mode_label(shown_mode)),
    };
    let agent_notice = notice_view(&input, record, resolved.provider_id.as_deref());
    let reason = send_off_reason(&input, started, provider_ready);
    let send = SendControl {
        enabled: reason.is_none(),
        reason,
        reason_text: reason.map(SendOffReason::text),
    };
    ChooserViewModel {
        provider_line: resolved.provider_line,
        model_rows: resolved.model_rows,
        mode_rows,
        shown_mode,
        mode_placement,
        mode_label,
        agent_notice,
        send,
    }
}

#[cfg(test)]
#[path = "chooser_model_tests.rs"]
mod tests;
