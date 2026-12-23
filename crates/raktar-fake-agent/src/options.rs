use std::time::Duration;

use agent_client_protocol::v1::schema::{
    SessionConfigOption, SessionConfigOptionCategory, SessionConfigSelectOption,
    SessionConfigSelectOptions,
};

const MODELS_FLAG: &str = "--models";
const UPDATE_MODELS_FLAG: &str = "--update-models";
const MODEL_UPDATE_DELAY_FLAG: &str = "--model-update-delay-ms";
const UPDATE_SESSION_ID_FLAG: &str = "--update-session-id";
const EARLY_MODEL_UPDATE_FLAG: &str = "--early-model-update";
const LOAD_SESSION_FLAG: &str = "--load-session";
const DELETE_SESSION_FLAG: &str = "--delete-session";
const DELETE_MARKER_FLAG: &str = "--delete-marker";
const SLOW_HANDSHAKE_FLAG: &str = "--slow-handshake-ms";
const REQUIRE_SIGN_IN_FLAG: &str = "--require-sign-in";
const FAIL_SESSION_FLAG: &str = "--fail-session";
const TURN_SCRIPT_FLAG: &str = "--turn-script";
const RUN_COUNTER_FLAG: &str = "--run-counter";
const STRICT_READY_CHECK_FLAG: &str = "--strict-ready-check";
const MODEL_CONFIG_ID: &str = "model";
const MODEL_CONFIG_NAME: &str = "Model";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TurnScript {
    #[default]
    Legacy,
    Full,
    EndTurn,
    Reasoning,
    Plan,
    ToolFailure,
    ExitDuringTurn,
    MaxTokens,
    MaxTurnRequests,
    Refusal,
    Cancelled,
    PromptError,
}

impl TurnScript {
    fn parse(value: &str) -> Result<Self, String> {
        match value {
            "legacy" => Ok(Self::Legacy),
            "full" => Ok(Self::Full),
            "end-turn" => Ok(Self::EndTurn),
            "reasoning" => Ok(Self::Reasoning),
            "plan" => Ok(Self::Plan),
            "tool-failure" => Ok(Self::ToolFailure),
            "exit-during-turn" => Ok(Self::ExitDuringTurn),
            "max-tokens" => Ok(Self::MaxTokens),
            "max-turn-requests" => Ok(Self::MaxTurnRequests),
            "refusal" => Ok(Self::Refusal),
            "cancelled" => Ok(Self::Cancelled),
            "prompt-error" => Ok(Self::PromptError),
            other => Err(format!("unknown turn script: {other}")),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelEntry {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScriptOptions {
    pub models: Vec<ModelEntry>,
    pub update_models: Vec<ModelEntry>,
    pub model_update_delay: Option<Duration>,
    pub update_session_id: Option<String>,
    pub early_model_update: bool,
    pub load_session: bool,
    pub delete_session: bool,
    pub delete_marker: Option<String>,
    pub slow_handshake: Option<Duration>,
    pub sign_in_method: Option<String>,
    pub fail_session: bool,
    pub turn_script: TurnScript,
    pub run_counter: Option<String>,
    pub strict_ready_check: bool,
}

impl ScriptOptions {
    pub fn from_args(args: impl IntoIterator<Item = String>) -> Result<Self, String> {
        let mut options = Self::default();
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                MODELS_FLAG => parse_models_arg(&mut options, args.next())?,
                UPDATE_MODELS_FLAG => {
                    parse_models_arg_into(&mut options.update_models, args.next())?;
                }
                MODEL_UPDATE_DELAY_FLAG => {
                    options.model_update_delay = Some(parse_millis_arg(args.next())?);
                }
                UPDATE_SESSION_ID_FLAG => {
                    options.update_session_id =
                        Some(parse_text_arg(UPDATE_SESSION_ID_FLAG, args.next())?);
                }
                EARLY_MODEL_UPDATE_FLAG => options.early_model_update = true,
                LOAD_SESSION_FLAG => options.load_session = true,
                DELETE_SESSION_FLAG => options.delete_session = true,
                DELETE_MARKER_FLAG => {
                    options.delete_marker = Some(parse_text_arg(DELETE_MARKER_FLAG, args.next())?);
                }
                SLOW_HANDSHAKE_FLAG => {
                    options.slow_handshake = Some(parse_millis_arg(args.next())?);
                }
                REQUIRE_SIGN_IN_FLAG => {
                    options.sign_in_method =
                        Some(parse_text_arg(REQUIRE_SIGN_IN_FLAG, args.next())?);
                }
                FAIL_SESSION_FLAG => options.fail_session = true,
                TURN_SCRIPT_FLAG => {
                    let value = parse_text_arg(TURN_SCRIPT_FLAG, args.next())?;
                    options.turn_script = TurnScript::parse(&value)?;
                }
                RUN_COUNTER_FLAG => {
                    options.run_counter = Some(parse_text_arg(RUN_COUNTER_FLAG, args.next())?);
                }
                STRICT_READY_CHECK_FLAG => options.strict_ready_check = true,
                other => return Err(format!("unknown argument: {other}")),
            }
        }
        Ok(options)
    }

    pub fn model_config_options(&self) -> Option<Vec<SessionConfigOption>> {
        Self::config_options_for(&self.models)
    }

    pub fn config_options_for(models: &[ModelEntry]) -> Option<Vec<SessionConfigOption>> {
        let current = models.first()?.id.clone();
        let choices = models
            .iter()
            .map(|model| SessionConfigSelectOption::new(model.id.clone(), model.name.clone()))
            .collect::<Vec<_>>();
        let option = SessionConfigOption::select(
            MODEL_CONFIG_ID,
            MODEL_CONFIG_NAME,
            current,
            SessionConfigSelectOptions::Ungrouped(choices),
        )
        .category(SessionConfigOptionCategory::Model);
        Some(vec![option])
    }

    pub fn update_model_config_options(&self) -> Option<Vec<SessionConfigOption>> {
        Self::config_options_for(&self.update_models)
    }
}

fn parse_models_arg(options: &mut ScriptOptions, value: Option<String>) -> Result<(), String> {
    parse_models_arg_into(&mut options.models, value)
}

fn parse_models_arg_into(
    target: &mut Vec<ModelEntry>,
    value: Option<String>,
) -> Result<(), String> {
    let value = value.ok_or_else(|| format!("missing value for {MODELS_FLAG}"))?;
    for item in value.split(',') {
        let Some((id, name)) = item.split_once('=') else {
            return Err(format!("invalid model entry: {item}"));
        };
        if id.is_empty() || name.is_empty() {
            return Err(format!("invalid model entry: {item}"));
        }
        target.push(ModelEntry {
            id: id.to_owned(),
            name: name.to_owned(),
        });
    }
    Ok(())
}

fn parse_millis_arg(value: Option<String>) -> Result<Duration, String> {
    let value = value.ok_or_else(|| format!("missing value for {SLOW_HANDSHAKE_FLAG}"))?;
    let millis = value
        .parse::<u64>()
        .map_err(|_| format!("invalid millisecond value: {value}"))?;
    Ok(Duration::from_millis(millis))
}

fn parse_text_arg(flag: &str, value: Option<String>) -> Result<String, String> {
    let Some(value) = value else {
        return Err(format!("missing value for {flag}"));
    };
    if value.is_empty() {
        return Err(format!("empty value for {flag}"));
    }
    Ok(value)
}
