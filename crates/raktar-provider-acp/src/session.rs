//! Plain session setup data read from ACP session start calls and updates.

use agent_client_protocol::v1::schema::{
    SessionConfigKind, SessionConfigOption, SessionConfigOptionCategory,
    SessionConfigSelectOptions, SessionModeState,
};

use crate::models::{ModelList, read_models};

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
        self.config_options = options.iter().filter_map(read_config_option).collect();
    }

    pub(crate) fn update_mode(&mut self, mode_id: &str) {
        self.modes.current = Some(mode_id.to_owned());
    }
}

pub(crate) fn read_modes(mode_state: Option<&SessionModeState>) -> SessionModes {
    let Some(state) = mode_state else {
        return SessionModes::default();
    };
    SessionModes {
        current: Some(state.current_mode_id.to_string()),
        available: state
            .available_modes
            .iter()
            .map(|mode| SessionMode {
                id: mode.id.to_string(),
                name: mode.name.clone(),
                description: mode.description.clone(),
            })
            .collect(),
    }
}

fn read_config_option(option: &SessionConfigOption) -> Option<ConfigOption> {
    let kind = match &option.kind {
        SessionConfigKind::Select(select) => ConfigOptionKind::Select {
            current: select.current_value.to_string(),
            choices: select_choices(&select.options),
        },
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
        SessionConfigOptionCategory::Mode => Some("mode".to_owned()),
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

pub(crate) fn find_plan_mode(modes: &SessionModes) -> Option<&SessionMode> {
    modes
        .available
        .iter()
        .find(|mode| mode.id.eq_ignore_ascii_case("plan") || mode.name.eq_ignore_ascii_case("plan"))
}
