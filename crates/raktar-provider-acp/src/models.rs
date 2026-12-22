//! Model list values read from ACP session setup.

use agent_client_protocol::v1::schema::{
    SessionConfigKind, SessionConfigOption, SessionConfigOptionCategory, SessionConfigSelect,
    SessionConfigSelectOptions,
};

use crate::limits::trim_white_space;

/// One model offered by the agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Model {
    pub id: String,
    pub name: String,
}

/// Model list with the current model id.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ModelList {
    pub models: Vec<Model>,
    pub current: Option<String>,
}

pub(crate) struct ModelRead {
    pub models: ModelList,
    pub config_id: Option<String>,
}

pub(crate) fn is_model_option(option: &SessionConfigOption) -> bool {
    option.category == Some(SessionConfigOptionCategory::Model)
        && matches!(option.kind, SessionConfigKind::Select(_))
        && !trim_white_space(&option.id.to_string()).is_empty()
}

pub(crate) fn model_option_index(options: &[SessionConfigOption]) -> Option<usize> {
    options.iter().position(is_model_option)
}

pub(crate) fn read_models(options: Option<&[SessionConfigOption]>) -> ModelRead {
    let Some(options) = options else {
        return ModelRead {
            models: ModelList::default(),
            config_id: None,
        };
    };
    for option in options {
        if !is_model_option(option) {
            continue;
        }
        let SessionConfigKind::Select(select) = &option.kind else {
            continue;
        };
        return ModelRead {
            models: model_list(select),
            config_id: Some(option.id.to_string()),
        };
    }
    ModelRead {
        models: ModelList::default(),
        config_id: None,
    }
}

fn model_list(select: &SessionConfigSelect) -> ModelList {
    ModelList {
        models: select_models(&select.options),
        current: Some(select.current_value.to_string()),
    }
}

fn select_models(options: &SessionConfigSelectOptions) -> Vec<Model> {
    match options {
        SessionConfigSelectOptions::Ungrouped(options) => options.iter().map(model_from).collect(),
        SessionConfigSelectOptions::Grouped(groups) => groups
            .iter()
            .flat_map(|group| group.options.iter().map(model_from))
            .collect(),
        _ => Vec::new(),
    }
}

fn model_from(option: &agent_client_protocol::v1::schema::SessionConfigSelectOption) -> Model {
    Model {
        id: option.value.to_string(),
        name: option.name.clone(),
    }
}
