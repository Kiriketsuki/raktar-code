//! Pure turn setup rules for the model and the mode of a turn.
//!
//! Rules: spec 05 B121 to B125 and E20.

use crate::error::AcpError;
use crate::session::{ConfigOption, ConfigOptionKind, MODE_CATEGORY, SessionSetupData};
use crate::turn::{PermissionMode, TurnRequest, WorkStyle};

const DEFAULT_MODEL_ID: &str = "default";
const AUTO_MODEL_ID: &str = "auto";
const PLAN_MODE_IDS: [&str; 2] = ["plan", "architect"];
const MODE_NAME_SEPARATOR: char = '#';
const COPILOT_PROGRAM_NAMES: [&str; 3] = ["copilot", "copilot.exe", "copilot.cmd"];

#[derive(Debug, Clone, PartialEq, Eq)]
struct TurnSettings {
    model: String,
    permission_mode: PermissionMode,
    work_style: WorkStyle,
}

/// Turn setup values kept in the memory of the driver for one worker.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct TurnSetupState {
    last_settings: Option<TurnSettings>,
    kept_mode: Option<String>,
}

impl TurnSetupState {
    pub(crate) fn reset_turn_setup(&mut self) {
        self.last_settings = None;
    }
}

/// One mode call selected by the setup rules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ModeSelection {
    ConfigOption { option_id: String, mode_id: String },
    SessionMode { mode_id: String },
}

/// Calls to send before the prompt, plus the state after they succeed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SetupPlan {
    pub model: Option<String>,
    pub mode: Option<ModeSelection>,
    pub next_state: TurnSetupState,
}

pub(crate) fn is_copilot_cli(program: Option<&str>) -> bool {
    let Some(program) = program else {
        return false;
    };
    let file_name = program.rsplit(['/', '\\']).next().unwrap_or(program);
    COPILOT_PROGRAM_NAMES
        .iter()
        .any(|name| file_name.eq_ignore_ascii_case(name))
}

pub(crate) fn plan_turn_setup(
    setup: &SessionSetupData,
    request: &TurnRequest,
    state: &TurnSetupState,
    copilot_cli: bool,
) -> Result<SetupPlan, AcpError> {
    validate_model(setup, &request.model)?;
    let settings = TurnSettings {
        model: request.model.clone(),
        permission_mode: request.permission_mode,
        work_style: request.work_style,
    };
    if state.last_settings.as_ref() == Some(&settings) {
        return Ok(SetupPlan {
            model: None,
            mode: None,
            next_state: state.clone(),
        });
    }
    let model = model_call(setup, request, copilot_cli);
    let (mode, kept_mode) = mode_call(setup, request, state);
    Ok(SetupPlan {
        model,
        mode,
        next_state: TurnSetupState {
            last_settings: Some(settings),
            kept_mode,
        },
    })
}

fn validate_model(setup: &SessionSetupData, model: &str) -> Result<(), AcpError> {
    if setup.model_config_id.is_none() {
        return Ok(());
    }
    let listed = setup.models.models.iter().any(|entry| entry.id == model);
    if listed || is_default_model(model) {
        return Ok(());
    }
    Err(AcpError::ModelNotAdvertised {
        model: model.to_owned(),
    })
}

fn is_default_model(model: &str) -> bool {
    model == DEFAULT_MODEL_ID || model == AUTO_MODEL_ID
}

fn model_call(
    setup: &SessionSetupData,
    request: &TurnRequest,
    copilot_cli: bool,
) -> Option<String> {
    setup.model_config_id.as_ref()?;
    let listed = setup
        .models
        .models
        .iter()
        .any(|entry| entry.id == request.model);
    if !listed {
        return None;
    }
    if copilot_cli || setup.models.current.as_deref() != Some(request.model.as_str()) {
        Some(request.model.clone())
    } else {
        None
    }
}

fn mode_call(
    setup: &SessionSetupData,
    request: &TurnRequest,
    state: &TurnSetupState,
) -> (Option<ModeSelection>, Option<String>) {
    match request.work_style {
        WorkStyle::Normal => {
            let Some(kept) = state.kept_mode.as_deref() else {
                return (None, None);
            };
            if !agent_offers_mode(setup, kept) {
                return (None, None);
            }
            (mode_selection(setup, kept), None)
        }
        WorkStyle::PlanOnly => plan_only_mode_call(setup, state),
    }
}

fn plan_only_mode_call(
    setup: &SessionSetupData,
    state: &TurnSetupState,
) -> (Option<ModeSelection>, Option<String>) {
    let Some(plan_mode) = plan_mode_id(setup) else {
        return (None, state.kept_mode.clone());
    };
    let current = current_mode(setup);
    if current.as_deref() == Some(plan_mode.as_str()) {
        return (None, state.kept_mode.clone());
    }
    let selection = mode_selection(setup, &plan_mode);
    (selection, current)
}

fn mode_selection(setup: &SessionSetupData, target: &str) -> Option<ModeSelection> {
    if current_mode(setup).as_deref() == Some(target) {
        return None;
    }
    match mode_option(setup) {
        Some(option) => Some(ModeSelection::ConfigOption {
            option_id: option.id.clone(),
            mode_id: target.to_owned(),
        }),
        None => Some(ModeSelection::SessionMode {
            mode_id: target.to_owned(),
        }),
    }
}

fn mode_option(setup: &SessionSetupData) -> Option<&ConfigOption> {
    setup.config_options.iter().find(|option| {
        option.category.as_deref() == Some(MODE_CATEGORY)
            && matches!(option.kind, ConfigOptionKind::Select { .. })
    })
}

fn current_mode(setup: &SessionSetupData) -> Option<String> {
    if let Some(current) = &setup.modes.current {
        return Some(current.clone());
    }
    match mode_option(setup).map(|option| &option.kind) {
        Some(ConfigOptionKind::Select { current, .. }) => Some(current.clone()),
        _ => None,
    }
}

fn plan_mode_id(setup: &SessionSetupData) -> Option<String> {
    if let Some(mode) = setup
        .modes
        .available
        .iter()
        .find(|mode| is_plan_mode_id(&mode.id))
    {
        return Some(mode.id.clone());
    }
    let option = mode_option(setup)?;
    let ConfigOptionKind::Select { choices, .. } = &option.kind else {
        return None;
    };
    choices
        .iter()
        .find(|choice| is_plan_mode_id(&choice.value))
        .map(|choice| choice.value.clone())
}

fn agent_offers_mode(setup: &SessionSetupData, mode_id: &str) -> bool {
    if setup.modes.available.iter().any(|mode| mode.id == mode_id) {
        return true;
    }
    let Some(option) = mode_option(setup) else {
        return false;
    };
    let ConfigOptionKind::Select { choices, .. } = &option.kind else {
        return false;
    };
    choices.iter().any(|choice| choice.value == mode_id)
}

fn is_plan_mode_id(mode_id: &str) -> bool {
    let base = mode_id
        .rsplit_once(MODE_NAME_SEPARATOR)
        .map_or(mode_id, |(_, name)| name);
    PLAN_MODE_IDS.contains(&base)
}
