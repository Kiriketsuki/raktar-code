use crate::{cut_utf16, trim_white_space, utf16_length};
use raktar_messages::{ModelEntry, ProviderRecord};

/// Model id cap. Counts are UTF-16 code units.
pub const MODEL_ID_MAX_CHARS: usize = 128;
/// Model name cap. Counts are UTF-16 code units.
pub const MODEL_NAME_MAX_CHARS: usize = 160;
/// Maximum entries kept in a provider record model list.
pub const MODEL_LIST_MAX_ENTRIES: usize = 256;
/// Model id of the entry added when the agent lists no model.
pub const DEFAULT_MODEL_ID: &str = "default";
/// B30 accepts a list with at least this many entries for a later failed check.
pub(crate) const MULTI_MODEL_MIN_ENTRIES: usize = 2;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentModel {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentModelOptions {
    Flat(Vec<AgentModel>),
    Grouped(Vec<Vec<AgentModel>>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentModels {
    ModelChoice {
        current_value: Option<String>,
        options: AgentModelOptions,
    },
    ModelList {
        current_model: Option<String>,
        models: Vec<AgentModel>,
    },
}

pub fn default_model_entry() -> ModelEntry {
    ModelEntry {
        id: DEFAULT_MODEL_ID.to_string(),
        name: DEFAULT_MODEL_ID.to_string(),
        default_flag: true,
    }
}

pub fn build_model_list(
    models: Option<&AgentModels>,
    earlier: Option<&ProviderRecord>,
) -> Vec<ModelEntry> {
    let mut entries = sanitize_models(models);
    let current = current_model_id(models);
    let current_match = current.and_then(|id| entries.iter().position(|entry| entry.id == id));
    apply_default_flags(&mut entries, current_match, earlier);
    let entries = cap_model_list(entries, current_match);
    if entries.is_empty() {
        return vec![default_model_entry()];
    }
    entries
}

pub fn client_model_choice(models: &[ModelEntry]) -> Option<&ModelEntry> {
    models
        .iter()
        .find(|entry| entry.default_flag)
        .or_else(|| models.first())
}

pub(crate) fn models_after_failed_check(earlier: Option<&ProviderRecord>) -> Vec<ModelEntry> {
    match earlier {
        Some(record) if record.models.len() >= MULTI_MODEL_MIN_ENTRIES => record.models.clone(),
        _ => vec![default_model_entry()],
    }
}

pub(crate) fn models_after_sign_in_failure(earlier: Option<&ProviderRecord>) -> Vec<ModelEntry> {
    let earlier_models = match earlier {
        Some(record) => record.models.as_slice(),
        None => &[],
    };
    // The default entry leads so a client choice picks it while sign-in is pending.
    let mut models = vec![default_model_entry()];
    for entry in earlier_models {
        if entry.id == DEFAULT_MODEL_ID {
            continue;
        }
        models.push(entry.clone());
    }
    models
}

fn sanitize_models(models: Option<&AgentModels>) -> Vec<ModelEntry> {
    let mut entries: Vec<ModelEntry> = Vec::new();
    for model in agent_model_entries(models) {
        if !is_kept_model_id(&model.id) {
            continue;
        }
        if entries
            .iter()
            .any(|entry| entry.id.as_str() == model.id.as_str())
        {
            continue;
        }
        entries.push(ModelEntry {
            id: model.id.clone(),
            name: normalized_model_name(&model.name, &model.id),
            default_flag: false,
        });
    }
    entries
}

fn is_kept_model_id(id: &str) -> bool {
    !id.is_empty() && trim_white_space(id) == id && utf16_length(id) <= MODEL_ID_MAX_CHARS
}

fn normalized_model_name(name: &str, id: &str) -> String {
    let trimmed = trim_white_space(name);
    if trimmed.is_empty() {
        return id.to_string();
    }
    cut_utf16(trimmed, MODEL_NAME_MAX_CHARS).to_string()
}

fn agent_model_entries(models: Option<&AgentModels>) -> Vec<&AgentModel> {
    let Some(models) = models else {
        return Vec::new();
    };
    match models {
        AgentModels::ModelChoice { options, .. } => match options {
            AgentModelOptions::Flat(items) => items.iter().collect(),
            AgentModelOptions::Grouped(groups) => {
                groups.iter().flat_map(|group| group.iter()).collect()
            }
        },
        AgentModels::ModelList { models, .. } => models.iter().collect(),
    }
}

fn current_model_id(models: Option<&AgentModels>) -> Option<&str> {
    match models? {
        AgentModels::ModelChoice { current_value, .. } => current_value.as_deref(),
        AgentModels::ModelList { current_model, .. } => current_model.as_deref(),
    }
}

fn apply_default_flags(
    entries: &mut [ModelEntry],
    current_match: Option<usize>,
    earlier: Option<&ProviderRecord>,
) {
    if let Some(index) = current_match {
        if let Some(entry) = entries.get_mut(index) {
            entry.default_flag = true;
        }
        return;
    }
    let Some(record) = earlier else {
        return;
    };
    for earlier_entry in &record.models {
        if !earlier_entry.default_flag {
            continue;
        }
        if let Some(entry) = entries
            .iter_mut()
            .find(|entry| entry.id == earlier_entry.id)
        {
            entry.default_flag = true;
        }
    }
}

fn cap_model_list(entries: Vec<ModelEntry>, current_match: Option<usize>) -> Vec<ModelEntry> {
    if entries.len() <= MODEL_LIST_MAX_ENTRIES {
        return entries;
    }
    let keep_count = MODEL_LIST_MAX_ENTRIES.saturating_sub(1);
    let current_past_limit = current_match.filter(|index| *index >= MODEL_LIST_MAX_ENTRIES);
    let mut capped: Vec<ModelEntry> = entries.iter().take(keep_count).cloned().collect();
    let kept_index = match current_past_limit {
        Some(index) => index,
        None => keep_count,
    };
    if let Some(entry) = entries.get(kept_index) {
        capped.push(entry.clone());
    }
    capped
}
