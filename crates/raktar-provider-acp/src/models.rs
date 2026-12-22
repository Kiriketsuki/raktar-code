//! Model list values read from bounded ACP session setup options.

use crate::session::{ConfigOption, ConfigOptionKind, MODEL_CATEGORY};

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

pub(crate) fn read_models(options: Option<&[ConfigOption]>) -> ModelRead {
    let Some(options) = options else {
        return empty_read();
    };
    for option in options {
        if option.category.as_deref() != Some(MODEL_CATEGORY) {
            continue;
        }
        let ConfigOptionKind::Select { current, choices } = &option.kind else {
            continue;
        };
        let models = choices
            .iter()
            .map(|choice| Model {
                id: choice.value.clone(),
                name: choice.name.clone(),
            })
            .collect();
        return ModelRead {
            models: ModelList {
                models,
                current: Some(current.clone()),
            },
            config_id: Some(option.id.clone()),
        };
    }
    empty_read()
}

fn empty_read() -> ModelRead {
    ModelRead {
        models: ModelList::default(),
        config_id: None,
    }
}
