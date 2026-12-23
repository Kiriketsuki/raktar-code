//! Plain session setup data read from ACP session start calls and updates.

use agent_client_protocol::v1::schema::{
    LoadSessionResponse, ResumeSessionResponse, SessionConfigKind, SessionConfigOption,
    SessionConfigOptionCategory, SessionConfigSelectOptions, SessionModeState,
};

use crate::limits::trim_white_space;
use crate::models::{ModelList, read_models};

pub(crate) const MODE_CATEGORY: &str = "mode";
const COLLABORATION_MODE_CATEGORY: &str = "collaboration_mode";

pub(crate) trait ReactivateResponse {
    fn modes(&self) -> Option<&SessionModeState>;
    fn config_options(&self) -> Option<&[SessionConfigOption]>;
}

impl ReactivateResponse for LoadSessionResponse {
    fn modes(&self) -> Option<&SessionModeState> {
        self.modes.as_ref()
    }

    fn config_options(&self) -> Option<&[SessionConfigOption]> {
        self.config_options.as_deref()
    }
}

impl ReactivateResponse for ResumeSessionResponse {
    fn modes(&self) -> Option<&SessionModeState> {
        self.modes.as_ref()
    }

    fn config_options(&self) -> Option<&[SessionConfigOption]> {
        self.config_options.as_deref()
    }
}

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
        let read = read_models(Some(options));
        self.models = read.models;
        self.model_config_id = read.config_id;
        self.config_options = options
            .iter()
            .filter(|option| !is_hidden_config_option(option))
            .filter_map(read_config_option)
            .collect();
        let current = mode_option_current(&self.config_options).map(str::to_owned);
        match current {
            Some(current) if current.is_empty() => self.modes = SessionModes::default(),
            Some(current) => self.modes.current = Some(current),
            None => {}
        }
    }

    /// Apply one mode update from the agent (spec 05 B182).
    pub(crate) fn apply_mode_update(&mut self, mode_id: &str) {
        let trimmed = trim_white_space(mode_id);
        if trimmed.is_empty() || !self.offers_mode(trimmed) {
            return;
        }
        self.set_current_mode(trimmed);
    }

    /// Set the current mode to a mode the engine selected.
    pub(crate) fn set_current_mode(&mut self, mode_id: &str) {
        self.modes.current = Some(mode_id.to_owned());
        for option in &mut self.config_options {
            if option.category.as_deref() != Some(MODE_CATEGORY) {
                continue;
            }
            if let ConfigOptionKind::Select { current, .. } = &mut option.kind {
                *current = mode_id.to_owned();
            }
        }
    }

    fn offers_mode(&self, mode_id: &str) -> bool {
        if self.modes.available.iter().any(|mode| mode.id == mode_id) {
            return true;
        }
        let Some(option) = self.config_options.iter().find(|option| {
            option.category.as_deref() == Some(MODE_CATEGORY)
                && matches!(option.kind, ConfigOptionKind::Select { .. })
        }) else {
            return false;
        };
        let ConfigOptionKind::Select { choices, .. } = &option.kind else {
            return false;
        };
        choices.iter().any(|choice| choice.value == mode_id)
    }
}

fn is_hidden_config_option(option: &SessionConfigOption) -> bool {
    match &option.category {
        Some(SessionConfigOptionCategory::Model) => true,
        Some(SessionConfigOptionCategory::Other(name)) => name == COLLABORATION_MODE_CATEGORY,
        _ => false,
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
        available: modes,
        current: Some(current),
    }
}

fn read_config_option(option: &SessionConfigOption) -> Option<ConfigOption> {
    let kind = match &option.kind {
        SessionConfigKind::Select(select) => {
            let raw_current = select.current_value.to_string();
            let current = if option.category == Some(SessionConfigOptionCategory::Mode) {
                trim_white_space(&raw_current).to_owned()
            } else {
                raw_current
            };
            ConfigOptionKind::Select {
                current,
                choices: select_choices(&select.options),
            }
        }
        SessionConfigKind::Boolean(boolean) => ConfigOptionKind::Boolean {
            current: boolean.current_value,
        },
        _ => return None,
    };
    Some(ConfigOption {
        id: option.id.to_string(),
        name: option.name.clone(),
        category: option.category.as_ref().and_then(read_category),
        kind,
    })
}

fn read_category(category: &SessionConfigOptionCategory) -> Option<String> {
    match category {
        SessionConfigOptionCategory::Mode => Some(MODE_CATEGORY.to_owned()),
        SessionConfigOptionCategory::Model => Some("model".to_owned()),
        SessionConfigOptionCategory::ModelConfig => Some("model_config".to_owned()),
        SessionConfigOptionCategory::Speed => Some("speed".to_owned()),
        SessionConfigOptionCategory::ThoughtLevel => Some("thought_level".to_owned()),
        SessionConfigOptionCategory::Other(name) => Some(name.clone()),
        _ => None,
    }
}

fn select_choices(options: &SessionConfigSelectOptions) -> Vec<ConfigChoice> {
    match options {
        SessionConfigSelectOptions::Ungrouped(items) => items.iter().map(read_choice).collect(),
        SessionConfigSelectOptions::Grouped(groups) => groups
            .iter()
            .flat_map(|group| group.options.iter().map(read_choice))
            .collect(),
        _ => Vec::new(),
    }
}

fn read_choice(
    option: &agent_client_protocol::v1::schema::SessionConfigSelectOption,
) -> ConfigChoice {
    ConfigChoice {
        value: option.value.to_string(),
        name: option.name.clone(),
    }
}
