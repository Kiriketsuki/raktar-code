//! Pure view model of the composer chooser, the mode rows and the send reason.
//! Spec 10 B6, B7, B8, B9, B10, B12, B15, B20, B51, B57, B79, B80, B84, B85, B88, B91.

use raktar_client::{PermissionMode, ProviderRecord, ProviderStatus};

use crate::agent_notice::{AgentNoticeState, AgentNoticeView};
use crate::chooser_texts;
use crate::composer_model::SendBlocker;
use crate::composer_texts;
use crate::environment_parts::LocalAgentSettings;
use crate::model_choice::{self, ModelSelection, ProviderView, StoredModelChoice};
use crate::permission_mode_view::{self, ModePlacement, ModeRow};
use crate::providers_form_rows::record_is_checking;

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
        has_data: bool,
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SendControl {
    pub enabled: bool,
    pub reason: Option<SendBlocker>,
    pub reason_text: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChooserViewModel {
    pub provider_line: ProviderLine,
    pub model_rows: Vec<ModelRow>,
    pub mode_rows: Vec<ModeRow>,
    pub shown_mode: PermissionMode,
    pub mode_known: bool,
    pub mode_placement: ModePlacement,
    pub mode_label: Option<&'static str>,
    pub agent_notice: Option<AgentNoticeView>,
    pub send: SendControl,
    /// A promoting draft, a running send or a mode command locks the controls. Spec 10 B86.
    pub controls_locked: bool,
    pub controls_lock_reason: Option<&'static str>,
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
    let checking = check_running || record.is_some_and(record_is_checking);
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

fn context_mode(context: &ChoiceContext) -> Option<PermissionMode> {
    match context {
        ChoiceContext::Draft {
            permission_mode, ..
        } => Some(permission_mode_view::stored_mode(
            permission_mode.as_deref(),
        )),
        ChoiceContext::Thread {
            permission_mode,
            pending_mode,
            has_data,
            ..
        } => has_data.then(|| {
            pending_mode.unwrap_or_else(|| {
                permission_mode_view::thread_record_mode(Some(permission_mode.as_str()))
            })
        }),
    }
}

fn send_off_reason(
    input: &ChooserInput<'_>,
    started: bool,
    provider_is_available: bool,
    mode_known: bool,
) -> Option<SendBlocker> {
    if input.sending {
        return Some(SendBlocker::Sending);
    }
    if input.promoting {
        return Some(SendBlocker::Promoting);
    }
    if started && input.mode_command_pending {
        return Some(SendBlocker::ModeChangePending);
    }
    match input.text {
        ComposerTextState::Blank => return Some(SendBlocker::Blank),
        ComposerTextState::TooLong { excess } => {
            return Some(SendBlocker::TooLong { excess });
        }
        ComposerTextState::Ok => {}
    }
    if started && !mode_known {
        return Some(SendBlocker::ThreadLoading);
    }
    if !input.can_operate {
        return Some(SendBlocker::NoOperateScope);
    }
    if !input.connected {
        return Some(SendBlocker::NoConnection);
    }
    if !provider_is_available {
        return Some(SendBlocker::NoProvider);
    }
    if !started && !input.has_project {
        return Some(SendBlocker::NoProject);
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

fn controls_lock_reason(input: &ChooserInput<'_>, started: bool) -> Option<&'static str> {
    if input.promoting {
        return Some(composer_texts::SEND_DISABLED_PROMOTING);
    }
    if started && input.mode_command_pending {
        return Some(composer_texts::SEND_DISABLED_MODE_PENDING);
    }
    if input.sending {
        return Some(composer_texts::SEND_DISABLED_PENDING);
    }
    None
}

struct ModeDisplay {
    rows: Vec<ModeRow>,
    shown: PermissionMode,
    known: bool,
    placement: ModePlacement,
    label: Option<&'static str>,
}

fn mode_display(
    context: &ChoiceContext,
    record_modes: &[PermissionMode],
    started: bool,
) -> ModeDisplay {
    let context_mode = context_mode(context);
    let known = context_mode.is_some();
    let shown = context_mode
        .map(|mode| permission_mode_view::effective_mode(mode, record_modes))
        .unwrap_or(PermissionMode::AskFirst);
    let rows = if known {
        permission_mode_view::mode_rows(record_modes, shown)
    } else {
        Vec::new()
    };
    let placement = if known {
        permission_mode_view::mode_placement(started, shown)
    } else {
        ModePlacement::BesideChooser
    };
    let label = match (known, placement) {
        (false, _) | (true, ModePlacement::ChooserOnly) => None,
        (true, _) => Some(chooser_texts::permission_mode_label(shown)),
    };
    ModeDisplay {
        rows,
        shown,
        known,
        placement,
        label,
    }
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
    let send_selection = model_choice::resolve_model_choice(input.providers, &stored, started);
    let provider_ready = available && (started || send_selection.is_some());
    let record = resolved.record.as_ref();
    let record_modes = record
        .map(|record| record.permission_modes.as_slice())
        .unwrap_or(&[]);
    let mode = mode_display(&input.context, record_modes, started);
    let agent_notice = notice_view(&input, record, resolved.provider_id.as_deref());
    let reason = send_off_reason(&input, started, provider_ready, mode.known);
    let send = SendControl {
        enabled: reason.is_none(),
        reason,
        reason_text: reason.map(composer_texts::send_disabled_reason),
    };
    let controls_lock_reason = controls_lock_reason(&input, started);
    ChooserViewModel {
        provider_line: resolved.provider_line,
        model_rows: resolved.model_rows,
        mode_rows: mode.rows,
        shown_mode: mode.shown,
        mode_known: mode.known,
        mode_placement: mode.placement,
        mode_label: mode.label,
        agent_notice,
        send,
        controls_locked: controls_lock_reason.is_some(),
        controls_lock_reason,
    }
}

#[cfg(test)]
#[path = "chooser_model_tests.rs"]
mod tests;
