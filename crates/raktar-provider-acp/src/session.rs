//! Plain session setup data read from ACP session start calls and updates.

use agent_client_protocol::v1::schema::{
    SessionConfigKind, SessionConfigOption, SessionConfigOptionCategory, SessionConfigSelectOption,
    SessionConfigSelectOptions, SessionModeState,
};

use crate::limits::{
    MAX_CHOICES, MAX_CONFIG_DESCRIPTION_CODE_UNITS, MAX_CONFIG_LABEL_CODE_UNITS,
    MAX_CONFIG_OPTIONS, MAX_OPTION_ID_CODE_UNITS, cut_utf16, trim_white_space, utf16_length,
};
use crate::models::{ModelList, model_option_index, read_models};

pub(crate) const MODE_CATEGORY: &str = "mode";
pub(crate) const MODEL_CATEGORY: &str = "model";

/// Mode state advertised by the agent.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SessionModes {
    pub current: Option<String>,
    pub available: Vec<SessionMode>,
}

/// One mode offered by the agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionMode {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
}

/// One configuration option advertised by the agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigOption {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub category: Option<String>,
    pub kind: ConfigOptionKind,
}

/// Value shape of a configuration option.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigOptionKind {
    Select {
        current: String,
        choices: Vec<ConfigChoice>,
    },
    Boolean {
        current: bool,
    },
}

/// One choice of a select configuration option.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigChoice {
    pub value: String,
    pub name: String,
    pub description: Option<String>,
}

/// Values returned when a session opens or reactivates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionStart {
    pub native_conversation_id: String,
    pub models: ModelList,
    pub modes: SessionModes,
    pub config_options: Vec<ConfigOption>,
    pub capabilities: crate::CapabilityReport,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct SessionSetupData {
    pub models: ModelList,
    pub model_config_id: Option<String>,
    pub modes: SessionModes,
    pub config_options: Vec<ConfigOption>,
}

impl SessionSetupData {
    pub(crate) fn update_config_options(&mut self, options: &[SessionConfigOption]) {
        let bounded = bounded_config_options(options);
        let read = read_models(Some(options));
        self.models = read.models;
        self.model_config_id = read.config_id;
        self.config_options = bounded;
        let current = mode_option_current(&self.config_options).map(str::to_owned);
        match current {
            Some(current) if current.is_empty() => self.modes = SessionModes::default(),
            Some(current) => self.modes.current = Some(current),
            None => {}
        }
    }

    pub(crate) fn update_mode(&mut self, mode_id: &str) {
        let trimmed = trim_white_space(mode_id);
        if trimmed.is_empty() {
            self.modes = SessionModes::default();
            return;
        }
        self.modes.current = Some(trimmed.to_owned());
        for option in &mut self.config_options {
            if option.category.as_deref() != Some(MODE_CATEGORY) {
                continue;
            }
            if let ConfigOptionKind::Select { current, .. } = &mut option.kind {
                *current = trimmed.to_owned();
            }
        }
    }
}

fn mode_option_current(options: &[ConfigOption]) -> Option<&str> {
    options.iter().find_map(|option| {
        if option.category.as_deref() != Some(MODE_CATEGORY) {
            return None;
        }
        match &option.kind {
            ConfigOptionKind::Select { current, .. } => Some(current.as_str()),
            _ => None,
        }
    })
}

pub(crate) fn read_modes(mode_state: Option<&SessionModeState>) -> SessionModes {
    let Some(state) = mode_state else {
        return SessionModes::default();
    };
    let current_raw = state.current_mode_id.to_string();
    let current = trim_white_space(&current_raw).to_owned();
    if current.is_empty() {
        return SessionModes::default();
    }
    let modes: Vec<SessionMode> = state
        .available_modes
        .iter()
        .filter_map(|mode| {
            let id_raw = mode.id.to_string();
            let id = trim_white_space(&id_raw).to_owned();
            let name = trim_white_space(&mode.name).to_owned();
            if id.is_empty() || name.is_empty() {
                return None;
            }
            Some(SessionMode {
                id,
                name,
                description: mode.description.clone(),
            })
        })
        .collect();
    if modes.is_empty() {
        return SessionModes::default();
    }
    SessionModes {
        available: cap_modes(modes, &current),
        current: Some(current),
    }
}

fn cap_modes(modes: Vec<SessionMode>, current: &str) -> Vec<SessionMode> {
    if modes.len() <= MAX_CHOICES {
        return modes;
    }
    let mut kept: Vec<SessionMode> = modes[..MAX_CHOICES].to_vec();
    if kept.iter().any(|mode| mode.id == current) {
        return kept;
    }
    if let Some(extra) = modes[MAX_CHOICES..].iter().find(|mode| mode.id == current) {
        kept.push(extra.clone());
    } else {
        kept.push(SessionMode {
            id: current.to_owned(),
            name: current.to_owned(),
            description: None,
        });
    }
    kept
}

fn bounded_config_options(options: &[SessionConfigOption]) -> Vec<ConfigOption> {
    let mut seen = Vec::new();
    let mut kept = Vec::new();
    let model_index = model_option_index(options);
    let candidates = options
        .iter()
        .enumerate()
        .filter(|(index, _)| Some(*index) != model_index)
        .map(|(_, option)| option)
        .take(MAX_CONFIG_OPTIONS);
    for option in candidates {
        let id = option.id.to_string();
        if !valid_option_id(&id) || seen.iter().any(|seen_id| seen_id == &id) {
            continue;
        }
        let Some(read) = read_config_option(option, id.clone()) else {
            continue;
        };
        seen.push(id);
        kept.push(read);
    }
    kept
}

fn valid_option_id(id: &str) -> bool {
    !id.is_empty() && trim_white_space(id) == id && utf16_length(id) <= MAX_OPTION_ID_CODE_UNITS
}

fn valid_choice_value(value: &str) -> bool {
    value.is_empty() || valid_option_id(value)
}

fn read_config_option(option: &SessionConfigOption, id: String) -> Option<ConfigOption> {
    let category = option.category.as_ref().and_then(read_category);
    let kind = match &option.kind {
        SessionConfigKind::Select(select) => {
            let raw_current = select.current_value.to_string();
            let current = if category.as_deref() == Some(MODE_CATEGORY) {
                trim_white_space(&raw_current).to_owned()
            } else {
                raw_current
            };
            ConfigOptionKind::Select {
                choices: bound_choices(&select.options, &current, &id),
                current,
            }
        }
        SessionConfigKind::Boolean(boolean) => ConfigOptionKind::Boolean {
            current: boolean.current_value,
        },
        _ => return None,
    };
    let name = normalize_label(&option.name, &id);
    Some(ConfigOption {
        id,
        name,
        description: normalize_optional_text(
            option.description.as_deref(),
            MAX_CONFIG_DESCRIPTION_CODE_UNITS,
        ),
        category,
        kind,
    })
}

fn normalize_label(value: &str, fallback: &str) -> String {
    let trimmed = trim_white_space(value);
    let source = if trimmed.is_empty() {
        fallback
    } else {
        trimmed
    };
    cut_utf16(source, MAX_CONFIG_LABEL_CODE_UNITS).to_owned()
}

fn normalize_optional_text(value: Option<&str>, limit: usize) -> Option<String> {
    value.map(|text| cut_utf16(trim_white_space(text), limit).to_owned())
}

fn bound_choices(
    options: &SessionConfigSelectOptions,
    current: &str,
    owner_id: &str,
) -> Vec<ConfigChoice> {
    let mut all = Vec::new();
    let mut seen_values = Vec::new();
    for raw in raw_choices(options) {
        let value = raw.value.to_string();
        if !valid_choice_value(&value) || seen_values.iter().any(|seen| seen == &value) {
            continue;
        }
        seen_values.push(value.clone());
        let fallback = if value.is_empty() {
            owner_id
        } else {
            value.as_str()
        };
        let name = normalize_label(&raw.name, fallback);
        all.push(ConfigChoice {
            value,
            name,
            description: normalize_optional_text(
                raw.description.as_deref(),
                MAX_CONFIG_DESCRIPTION_CODE_UNITS,
            ),
        });
    }
    if all.len() <= MAX_CHOICES {
        return all;
    }
    let mut kept: Vec<ConfigChoice> = all[..MAX_CHOICES].to_vec();
    if current.is_empty() || kept.iter().any(|choice| choice.value == current) {
        return kept;
    }
    if let Some(extra) = all[MAX_CHOICES..]
        .iter()
        .find(|choice| choice.value == current)
    {
        kept.push(extra.clone());
    } else {
        kept.push(ConfigChoice {
            value: current.to_owned(),
            name: normalize_label(current, current),
            description: None,
        });
    }
    kept
}

fn raw_choices(options: &SessionConfigSelectOptions) -> Vec<&SessionConfigSelectOption> {
    match options {
        SessionConfigSelectOptions::Ungrouped(items) => items.iter().collect(),
        SessionConfigSelectOptions::Grouped(groups) => groups
            .iter()
            .flat_map(|group| group.options.iter())
            .collect(),
        _ => Vec::new(),
    }
}

fn read_category(category: &SessionConfigOptionCategory) -> Option<String> {
    match category {
        SessionConfigOptionCategory::Mode => Some(MODE_CATEGORY.to_owned()),
        SessionConfigOptionCategory::Model => Some(MODEL_CATEGORY.to_owned()),
        SessionConfigOptionCategory::ModelConfig => Some("model_config".to_owned()),
        SessionConfigOptionCategory::Speed => Some("speed".to_owned()),
        SessionConfigOptionCategory::ThoughtLevel => Some("thought_level".to_owned()),
        SessionConfigOptionCategory::Other(name) => Some(name.clone()),
        _ => None,
    }
}
