use std::time::Duration;

use agent_client_protocol::v1::schema::{
    PermissionOptionKind, SessionConfigOption, SessionConfigOptionCategory,
    SessionConfigSelectOption, SessionConfigSelectOptions, SessionMode, SessionModeState, ToolKind,
};

const MODELS_FLAG: &str = "--models";
const UPDATE_MODELS_FLAG: &str = "--update-models";
const MODEL_UPDATE_DELAY_FLAG: &str = "--model-update-delay-ms";
const UPDATE_SESSION_ID_FLAG: &str = "--update-session-id";
const EARLY_MODEL_UPDATE_FLAG: &str = "--early-model-update";
const LOAD_SESSION_FLAG: &str = "--load-session";
const DELETE_SESSION_FLAG: &str = "--delete-session";
const DELETE_MARKER_FLAG: &str = "--delete-marker";
const DELETE_DELAY_FLAG: &str = "--delete-delay-ms";
const SLOW_HANDSHAKE_FLAG: &str = "--slow-handshake-ms";
const HANDSHAKE_WAIT_FOR_FLAG: &str = "--handshake-wait-for";
const REQUIRE_SIGN_IN_FLAG: &str = "--require-sign-in";
const EXIT_ON_SIGN_IN_FLAG: &str = "--exit-on-sign-in";
const FAIL_SESSION_FLAG: &str = "--fail-session";
const TURN_SCRIPT_FLAG: &str = "--turn-script";
const RUN_COUNTER_FLAG: &str = "--run-counter";
const PID_FILE_FLAG: &str = "--pid-file";
const CHILD_PID_FILE_FLAG: &str = "--child-pid-file";
const STRICT_READY_CHECK_FLAG: &str = "--strict-ready-check";
const RESUME_SESSION_FLAG: &str = "--resume-session";
const CLOSE_SESSION_FLAG: &str = "--close-session";
const CLOSE_SESSION_DELAY_FLAG: &str = "--close-session-delay-ms";
const REQUEST_LOG_FLAG: &str = "--request-log";
const FAIL_LOAD_FLAG: &str = "--fail-load";
const LOAD_ERROR_MESSAGE_FLAG: &str = "--load-error-message";
const EXIT_ON_LOAD_FLAG: &str = "--exit-on-load";
const SESSION_ID_FLAG: &str = "--session-id";
const IGNORE_CANCEL_FLAG: &str = "--ignore-cancel";
const IGNORE_STOP_FLAG: &str = "--ignore-stop";
const PERMISSION_KIND_FLAG: &str = "--permission-kind";
const PERMISSION_OPTIONS_FLAG: &str = "--permission-options";
const PERMISSION_LOCATIONS_FLAG: &str = "--permission-locations";
const PERMISSION_DIFF_PATHS_FLAG: &str = "--permission-diff-paths";
const PERMISSION_INPUT_PATHS_FLAG: &str = "--permission-input-paths";
const PERMISSION_INPUT_JSON_FLAG: &str = "--permission-input-json";
const PERMISSION_EARLIER_PATHS_FLAG: &str = "--permission-earlier-paths";
const PERMISSION_ID_ONLY_FLAG: &str = "--permission-id-only";
const PERMISSION_BLANK_LOCATION_FLAG: &str = "--permission-blank-location";
const PERMISSION_NUL_LOCATION_FLAG: &str = "--permission-nul-location";
const PERMISSION_UNKNOWN_CONTENT_FLAG: &str = "--permission-unknown-content";
const RAW_EARLY_UPDATE_FLAG: &str = "--raw-early-update";
const RAW_PERMISSION_TOOL_CALL_FLAG: &str = "--raw-permission-tool-call";
const TOOL_CALL_KIND_FLAG: &str = "--tool-call-kind";
const TOOL_CALL_NO_KIND_FLAG: &str = "--tool-call-no-kind";
const TOOL_CALL_TITLE_FLAG: &str = "--tool-call-title";
const TOOL_CALL_LOCATIONS_FLAG: &str = "--tool-call-locations";
const EARLIER_UNKNOWN_CONTENT_FLAG: &str = "--earlier-unknown-content";
const REQUIRE_ENV_FLAG: &str = "--require-env";
const EXIT_ON_PROMPT_FLAG: &str = "--exit-on-prompt";
const PROMPT_DELAY_FLAG: &str = "--prompt-delay-ms";
const PROMPT_WAIT_FOR_FLAG: &str = "--prompt-wait-for";
const PROMPT_COUNTER_FLAG: &str = "--prompt-counter";
const HANG_FIRST_SET_CONFIG_FLAG: &str = "--hang-first-set-config";
const FAIL_SET_CONFIG_FLAG: &str = "--fail-set-config";
const FAIL_SET_CONFIG_ON_FLAG: &str = "--fail-set-config-on";
const FAIL_SET_CONFIG_RUNS_FLAG: &str = "--fail-set-config-runs";
const EXIT_ON_SET_CONFIG_FLAG: &str = "--exit-on-set-config";
const EXIT_ON_SET_CONFIG_RUNS_FLAG: &str = "--exit-on-set-config-runs";
const SET_CONFIG_WAIT_FOR_FLAG: &str = "--set-config-wait-for";
const MODES_FLAG: &str = "--modes";
const FAIL_SET_MODE_FLAG: &str = "--fail-set-mode";
const FAIL_SET_MODE_ON_FLAG: &str = "--fail-set-mode-on";
const FAIL_SET_MODE_RUNS_FLAG: &str = "--fail-set-mode-runs";
const EXIT_ON_SET_MODE_FLAG: &str = "--exit-on-set-mode";
const EXIT_ON_SET_MODE_RUNS_FLAG: &str = "--exit-on-set-mode-runs";
const SET_MODE_WAIT_FOR_FLAG: &str = "--set-mode-wait-for";
const REMOVE_MODEL_ON_PROMPT_FLAG: &str = "--remove-model-on-prompt";
const PLAN_GATE_DIR_FLAG: &str = "--plan-gate-dir";
const CLOSE_ARRIVED_FILE_FLAG: &str = "--close-arrived-file";
const CLOSE_WAIT_FOR_FLAG: &str = "--close-wait-for";
const CLOSE_REPLIED_FILE_FLAG: &str = "--close-replied-file";
const PROMPT_ERROR_MESSAGE_FLAG: &str = "--prompt-error-message";
const PROMPT_ERROR_CODE_FLAG: &str = "--prompt-error-code";
const PROMPT_ERROR_DATA_FLAG: &str = "--prompt-error-data";
const STREAM_PARTS_FLAG: &str = "--stream-parts";
const STREAM_PART_BYTES_FLAG: &str = "--stream-part-bytes";
const STREAM_FIRST_BLOCK_FLAG: &str = "--stream-first-block";
const PERMISSION_OUTCOME_FILE_FLAG: &str = "--permission-outcome-file";
const BY_HAND_FLAG_PREFIX: &str = "--by-hand=";
const BY_HAND_GROWTH_FLAG: &str = "--by-hand-growth-ms";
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
    WaitCancel,
    ExitPermission,
    AnswerThenExit,
    AskThenEnd,
    StreamText,
    OpenItems,
    RealShape,
    PlanA84,
    PlanEmpty,
    PlanRemoved,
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
            "wait-cancel" => Ok(Self::WaitCancel),
            "exit-permission" => Ok(Self::ExitPermission),
            "answer-then-exit" => Ok(Self::AnswerThenExit),
            "ask-then-end" => Ok(Self::AskThenEnd),
            "stream-text" => Ok(Self::StreamText),
            "open-items" => Ok(Self::OpenItems),
            "real-shape" => Ok(Self::RealShape),
            "plan-a84" => Ok(Self::PlanA84),
            "plan-empty" => Ok(Self::PlanEmpty),
            "plan-removed" => Ok(Self::PlanRemoved),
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
    pub delete_delay: Option<Duration>,
    pub slow_handshake: Option<Duration>,
    pub handshake_wait_for: Option<String>,
    pub sign_in_method: Option<String>,
    pub exit_on_sign_in: Option<i32>,
    pub fail_session: bool,
    pub turn_script: TurnScript,
    pub run_counter: Option<String>,
    pub pid_file: Option<String>,
    pub child_pid_file: Option<String>,
    pub strict_ready_check: bool,
    pub resume_session: bool,
    pub close_session: bool,
    pub close_session_delay: Option<Duration>,
    pub request_log: Option<String>,
    pub fail_load: bool,
    pub load_error_message: Option<String>,
    pub exit_on_load: bool,
    pub session_id: Option<String>,
    pub ignore_cancel: bool,
    pub ignore_stop: bool,
    pub permission_kind: Option<ToolKind>,
    pub permission_options: Option<Vec<PermissionOptionKind>>,
    pub permission_locations: Vec<String>,
    pub permission_diff_paths: Vec<String>,
    pub permission_input_paths: Vec<String>,
    pub permission_input_json: Option<String>,
    pub permission_earlier_paths: Vec<String>,
    pub permission_id_only: bool,
    pub permission_blank_location: bool,
    pub permission_nul_location: bool,
    pub permission_unknown_content: bool,
    pub raw_early_updates: Vec<String>,
    pub raw_permission_tool_call: Option<String>,
    pub tool_call_kind: Option<ToolKind>,
    pub tool_call_no_kind: bool,
    pub tool_call_title: Option<String>,
    pub tool_call_locations: Vec<String>,
    pub earlier_unknown_content: bool,
    pub require_env: Vec<(String, String)>,
    pub exit_on_prompt: Option<usize>,
    pub prompt_delay: Option<Duration>,
    pub prompt_wait_for: Option<String>,
    pub prompt_counter: Option<String>,
    pub hang_first_set_config: bool,
    pub fail_set_config: bool,
    pub fail_set_config_on: Option<usize>,
    pub fail_set_config_runs: Option<usize>,
    pub exit_on_set_config: Option<usize>,
    pub exit_on_set_config_runs: Option<usize>,
    pub set_config_wait_for: Option<String>,
    pub modes: Option<(String, Vec<(String, String)>)>,
    pub fail_set_mode: bool,
    pub fail_set_mode_on: Option<usize>,
    pub fail_set_mode_runs: Option<usize>,
    pub exit_on_set_mode: Option<usize>,
    pub exit_on_set_mode_runs: Option<usize>,
    pub set_mode_wait_for: Option<String>,
    pub remove_model_on_prompt: Vec<ModelEntry>,
    pub plan_gate_dir: Option<String>,
    pub close_arrived_file: Option<String>,
    pub close_wait_for: Option<String>,
    pub close_replied_file: Option<String>,
    pub prompt_error_message: Option<String>,
    pub prompt_error_code: Option<i32>,
    pub prompt_error_data: Option<String>,
    pub stream_parts: usize,
    pub stream_part_bytes: usize,
    pub stream_first_block: bool,
    pub permission_outcome_file: Option<String>,
    pub by_hand: Option<String>,
    pub by_hand_growth: Option<Duration>,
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
                DELETE_DELAY_FLAG => {
                    options.delete_delay = Some(parse_millis_arg(args.next())?);
                }
                SLOW_HANDSHAKE_FLAG => {
                    options.slow_handshake = Some(parse_millis_arg(args.next())?);
                }
                HANDSHAKE_WAIT_FOR_FLAG => {
                    options.handshake_wait_for =
                        Some(parse_text_arg(HANDSHAKE_WAIT_FOR_FLAG, args.next())?);
                }
                REQUIRE_SIGN_IN_FLAG => {
                    options.sign_in_method =
                        Some(parse_text_arg(REQUIRE_SIGN_IN_FLAG, args.next())?);
                }
                EXIT_ON_SIGN_IN_FLAG => {
                    options.exit_on_sign_in =
                        Some(parse_i32_arg(EXIT_ON_SIGN_IN_FLAG, args.next())?);
                }
                FAIL_SESSION_FLAG => options.fail_session = true,
                TURN_SCRIPT_FLAG => {
                    let value = parse_text_arg(TURN_SCRIPT_FLAG, args.next())?;
                    options.turn_script = TurnScript::parse(&value)?;
                }
                RUN_COUNTER_FLAG => {
                    options.run_counter = Some(parse_text_arg(RUN_COUNTER_FLAG, args.next())?);
                }
                PID_FILE_FLAG => {
                    options.pid_file = Some(parse_text_arg(PID_FILE_FLAG, args.next())?);
                }
                CHILD_PID_FILE_FLAG => {
                    options.child_pid_file =
                        Some(parse_text_arg(CHILD_PID_FILE_FLAG, args.next())?);
                }
                STRICT_READY_CHECK_FLAG => options.strict_ready_check = true,
                RESUME_SESSION_FLAG => options.resume_session = true,
                CLOSE_SESSION_FLAG => options.close_session = true,
                CLOSE_SESSION_DELAY_FLAG => {
                    options.close_session_delay = Some(parse_millis_arg(args.next())?);
                }
                REQUEST_LOG_FLAG => {
                    options.request_log = Some(parse_text_arg(REQUEST_LOG_FLAG, args.next())?);
                }
                FAIL_LOAD_FLAG => options.fail_load = true,
                LOAD_ERROR_MESSAGE_FLAG => {
                    options.load_error_message =
                        Some(parse_text_arg(LOAD_ERROR_MESSAGE_FLAG, args.next())?);
                }
                EXIT_ON_LOAD_FLAG => options.exit_on_load = true,
                SESSION_ID_FLAG => {
                    options.session_id = Some(parse_text_arg(SESSION_ID_FLAG, args.next())?);
                }
                IGNORE_CANCEL_FLAG => options.ignore_cancel = true,
                IGNORE_STOP_FLAG => options.ignore_stop = true,
                PERMISSION_KIND_FLAG => {
                    let value = parse_text_arg(PERMISSION_KIND_FLAG, args.next())?;
                    options.permission_kind = Some(parse_tool_kind(&value)?);
                }
                PERMISSION_OPTIONS_FLAG => {
                    let value = parse_text_arg(PERMISSION_OPTIONS_FLAG, args.next())?;
                    options.permission_options = Some(parse_permission_options(&value)?);
                }
                PERMISSION_LOCATIONS_FLAG => {
                    let value = parse_text_arg(PERMISSION_LOCATIONS_FLAG, args.next())?;
                    options.permission_locations = parse_locations(&value);
                }
                PERMISSION_DIFF_PATHS_FLAG => {
                    let value = parse_text_arg(PERMISSION_DIFF_PATHS_FLAG, args.next())?;
                    options.permission_diff_paths = parse_locations(&value);
                }
                PERMISSION_INPUT_PATHS_FLAG => {
                    let value = parse_text_arg(PERMISSION_INPUT_PATHS_FLAG, args.next())?;
                    options.permission_input_paths = parse_locations(&value);
                }
                PERMISSION_INPUT_JSON_FLAG => {
                    options.permission_input_json =
                        Some(parse_text_arg(PERMISSION_INPUT_JSON_FLAG, args.next())?);
                }
                PERMISSION_EARLIER_PATHS_FLAG => {
                    let value = parse_text_arg(PERMISSION_EARLIER_PATHS_FLAG, args.next())?;
                    options.permission_earlier_paths = parse_locations(&value);
                }
                PERMISSION_ID_ONLY_FLAG => options.permission_id_only = true,
                PERMISSION_BLANK_LOCATION_FLAG => options.permission_blank_location = true,
                PERMISSION_NUL_LOCATION_FLAG => options.permission_nul_location = true,
                PERMISSION_UNKNOWN_CONTENT_FLAG => options.permission_unknown_content = true,
                RAW_EARLY_UPDATE_FLAG => {
                    let value = parse_text_arg(RAW_EARLY_UPDATE_FLAG, args.next())?;
                    options.raw_early_updates.push(value);
                }
                RAW_PERMISSION_TOOL_CALL_FLAG => {
                    options.raw_permission_tool_call =
                        Some(parse_text_arg(RAW_PERMISSION_TOOL_CALL_FLAG, args.next())?);
                }
                TOOL_CALL_KIND_FLAG => {
                    let value = parse_text_arg(TOOL_CALL_KIND_FLAG, args.next())?;
                    options.tool_call_kind = Some(parse_tool_kind(&value)?);
                }
                TOOL_CALL_NO_KIND_FLAG => options.tool_call_no_kind = true,
                TOOL_CALL_TITLE_FLAG => {
                    options.tool_call_title =
                        Some(parse_text_arg(TOOL_CALL_TITLE_FLAG, args.next())?);
                }
                TOOL_CALL_LOCATIONS_FLAG => {
                    let value = parse_text_arg(TOOL_CALL_LOCATIONS_FLAG, args.next())?;
                    options.tool_call_locations = parse_locations(&value);
                }
                EARLIER_UNKNOWN_CONTENT_FLAG => options.earlier_unknown_content = true,
                REQUIRE_ENV_FLAG => {
                    let value = parse_text_arg(REQUIRE_ENV_FLAG, args.next())?;
                    options.require_env.push(parse_env_pair(&value)?);
                }
                EXIT_ON_PROMPT_FLAG => {
                    let value = parse_text_arg(EXIT_ON_PROMPT_FLAG, args.next())?;
                    let count = value
                        .parse::<usize>()
                        .map_err(|_| format!("invalid prompt count: {value}"))?;
                    if count == 0 {
                        return Err("prompt count must be positive".to_string());
                    }
                    options.exit_on_prompt = Some(count);
                }
                PROMPT_DELAY_FLAG => {
                    options.prompt_delay = Some(parse_millis_arg(args.next())?);
                }
                PROMPT_WAIT_FOR_FLAG => {
                    options.prompt_wait_for =
                        Some(parse_text_arg(PROMPT_WAIT_FOR_FLAG, args.next())?);
                }
                PROMPT_COUNTER_FLAG => {
                    options.prompt_counter =
                        Some(parse_text_arg(PROMPT_COUNTER_FLAG, args.next())?);
                }
                HANG_FIRST_SET_CONFIG_FLAG => options.hang_first_set_config = true,
                FAIL_SET_CONFIG_FLAG => options.fail_set_config = true,
                FAIL_SET_CONFIG_ON_FLAG => {
                    options.fail_set_config_on =
                        Some(parse_count_arg(FAIL_SET_CONFIG_ON_FLAG, args.next())?);
                }
                EXIT_ON_SET_CONFIG_FLAG => {
                    options.exit_on_set_config =
                        Some(parse_count_arg(EXIT_ON_SET_CONFIG_FLAG, args.next())?);
                }
                CLOSE_ARRIVED_FILE_FLAG => {
                    options.close_arrived_file =
                        Some(parse_text_arg(CLOSE_ARRIVED_FILE_FLAG, args.next())?);
                }
                CLOSE_WAIT_FOR_FLAG => {
                    options.close_wait_for =
                        Some(parse_text_arg(CLOSE_WAIT_FOR_FLAG, args.next())?);
                }
                CLOSE_REPLIED_FILE_FLAG => {
                    options.close_replied_file =
                        Some(parse_text_arg(CLOSE_REPLIED_FILE_FLAG, args.next())?);
                }
                PROMPT_ERROR_MESSAGE_FLAG => {
                    options.prompt_error_message =
                        Some(parse_text_arg(PROMPT_ERROR_MESSAGE_FLAG, args.next())?);
                }
                PROMPT_ERROR_CODE_FLAG => {
                    options.prompt_error_code =
                        Some(parse_i32_arg(PROMPT_ERROR_CODE_FLAG, args.next())?);
                }
                PROMPT_ERROR_DATA_FLAG => {
                    options.prompt_error_data =
                        Some(parse_text_arg(PROMPT_ERROR_DATA_FLAG, args.next())?);
                }
                STREAM_PARTS_FLAG => {
                    options.stream_parts = parse_count_arg(STREAM_PARTS_FLAG, args.next())?;
                }
                STREAM_PART_BYTES_FLAG => {
                    options.stream_part_bytes =
                        parse_count_arg(STREAM_PART_BYTES_FLAG, args.next())?;
                }
                STREAM_FIRST_BLOCK_FLAG => options.stream_first_block = true,
                PERMISSION_OUTCOME_FILE_FLAG => {
                    options.permission_outcome_file =
                        Some(parse_text_arg(PERMISSION_OUTCOME_FILE_FLAG, args.next())?);
                }
                BY_HAND_GROWTH_FLAG => {
                    options.by_hand_growth =
                        Some(parse_millis_for_flag(BY_HAND_GROWTH_FLAG, args.next())?);
                }
                _ if arg.starts_with(BY_HAND_FLAG_PREFIX) => {
                    options.by_hand = Some(parse_by_hand_arg(&arg)?);
                }
                other => {
                    if !apply_setup_flag(&mut options, other, &mut args)? {
                        return Err(format!("unknown argument: {other}"));
                    }
                }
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

    pub fn session_modes(&self) -> Option<SessionModeState> {
        let (current, entries) = self.modes.as_ref()?;
        let available = entries
            .iter()
            .map(|(id, name)| SessionMode::new(id.clone(), name.clone()))
            .collect();
        Some(SessionModeState::new(current.clone(), available))
    }

    pub fn permission_option_list(
        &self,
        default: Vec<PermissionOptionKind>,
    ) -> Vec<PermissionOptionKind> {
        self.permission_options.clone().unwrap_or(default)
    }

    pub async fn sleep_before_close_session(&self) {
        if let Some(delay) = self.close_session_delay {
            tokio::time::sleep(delay).await;
        }
    }

    #[cfg(unix)]
    pub fn install_ignore_stop_handler(
        &self,
    ) -> Result<Option<tokio::signal::unix::Signal>, std::io::Error> {
        if !self.ignore_stop {
            return Ok(None);
        }
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).map(Some)
    }
}

fn parse_tool_kind(value: &str) -> Result<ToolKind, String> {
    match value {
        "read" => Ok(ToolKind::Read),
        "edit" => Ok(ToolKind::Edit),
        "delete" => Ok(ToolKind::Delete),
        "move" => Ok(ToolKind::Move),
        "search" => Ok(ToolKind::Search),
        "execute" => Ok(ToolKind::Execute),
        "think" => Ok(ToolKind::Think),
        "switch-mode" => Ok(ToolKind::SwitchMode),
        "fetch" => Ok(ToolKind::Fetch),
        "other" => Ok(ToolKind::Other),
        other => Err(format!("unknown tool kind: {other}")),
    }
}

fn parse_permission_options(value: &str) -> Result<Vec<PermissionOptionKind>, String> {
    if value == "none" {
        return Ok(Vec::new());
    }
    let mut kinds = Vec::new();
    for item in value.split(',') {
        let kind = match item {
            "allow-once" => PermissionOptionKind::AllowOnce,
            "allow-always" => PermissionOptionKind::AllowAlways,
            "reject-once" => PermissionOptionKind::RejectOnce,
            "reject-always" => PermissionOptionKind::RejectAlways,
            other => return Err(format!("unknown permission option: {other}")),
        };
        kinds.push(kind);
    }
    Ok(kinds)
}

fn parse_locations(value: &str) -> Vec<String> {
    value
        .split('|')
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(str::to_owned)
        .collect()
}

fn parse_env_pair(value: &str) -> Result<(String, String), String> {
    let Some((name, expected)) = value.split_once('=') else {
        return Err(format!("invalid environment check: {value}"));
    };
    if name.is_empty() {
        return Err(format!("invalid environment check: {value}"));
    }
    Ok((name.to_owned(), expected.to_owned()))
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

fn parse_i32_arg(flag: &str, value: Option<String>) -> Result<i32, String> {
    let value = parse_text_arg(flag, value)?;
    value
        .parse::<i32>()
        .map_err(|_| format!("invalid integer value: {value}"))
}

fn parse_count_arg(flag: &str, value: Option<String>) -> Result<usize, String> {
    let value = value.ok_or_else(|| format!("missing value for {flag}"))?;
    value
        .parse::<usize>()
        .map_err(|_| format!("invalid count value: {value}"))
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

fn parse_by_hand_arg(arg: &str) -> Result<String, String> {
    let Some(folder) = arg.strip_prefix(BY_HAND_FLAG_PREFIX) else {
        return Err(format!("unknown argument: {arg}"));
    };
    if folder.trim().is_empty() {
        return Err(format!("empty value for {BY_HAND_FLAG_PREFIX}"));
    }
    Ok(folder.to_owned())
}

fn parse_millis_for_flag(flag: &str, value: Option<String>) -> Result<Duration, String> {
    let value = parse_text_arg(flag, value)?;
    let millis = value
        .parse::<u64>()
        .map_err(|_| format!("invalid millisecond value: {value}"))?;
    Ok(Duration::from_millis(millis))
}

fn apply_setup_flag(
    options: &mut ScriptOptions,
    flag: &str,
    args: &mut impl Iterator<Item = String>,
) -> Result<bool, String> {
    if apply_config_flag(options, flag, args)? || apply_mode_flag(options, flag, args)? {
        return Ok(true);
    }
    match flag {
        REMOVE_MODEL_ON_PROMPT_FLAG => {
            parse_models_arg_into(&mut options.remove_model_on_prompt, args.next())?;
            Ok(true)
        }
        PLAN_GATE_DIR_FLAG => {
            options.plan_gate_dir = Some(parse_text_arg(PLAN_GATE_DIR_FLAG, args.next())?);
            Ok(true)
        }
        _ => Ok(false),
    }
}

fn apply_config_flag(
    options: &mut ScriptOptions,
    flag: &str,
    args: &mut impl Iterator<Item = String>,
) -> Result<bool, String> {
    match flag {
        FAIL_SET_CONFIG_RUNS_FLAG => {
            let value = parse_count_arg(FAIL_SET_CONFIG_RUNS_FLAG, args.next())?;
            options.fail_set_config_runs = Some(value);
            Ok(true)
        }
        EXIT_ON_SET_CONFIG_RUNS_FLAG => {
            let value = parse_count_arg(EXIT_ON_SET_CONFIG_RUNS_FLAG, args.next())?;
            options.exit_on_set_config_runs = Some(value);
            Ok(true)
        }
        SET_CONFIG_WAIT_FOR_FLAG => {
            let value = parse_text_arg(SET_CONFIG_WAIT_FOR_FLAG, args.next())?;
            options.set_config_wait_for = Some(value);
            Ok(true)
        }
        _ => Ok(false),
    }
}

fn apply_mode_flag(
    options: &mut ScriptOptions,
    flag: &str,
    args: &mut impl Iterator<Item = String>,
) -> Result<bool, String> {
    match flag {
        MODES_FLAG => {
            options.modes = Some(parse_modes_arg(args.next())?);
            Ok(true)
        }
        FAIL_SET_MODE_FLAG => {
            options.fail_set_mode = true;
            Ok(true)
        }
        FAIL_SET_MODE_ON_FLAG => {
            options.fail_set_mode_on = Some(parse_count_arg(FAIL_SET_MODE_ON_FLAG, args.next())?);
            Ok(true)
        }
        FAIL_SET_MODE_RUNS_FLAG => {
            let value = parse_count_arg(FAIL_SET_MODE_RUNS_FLAG, args.next())?;
            options.fail_set_mode_runs = Some(value);
            Ok(true)
        }
        EXIT_ON_SET_MODE_FLAG => {
            options.exit_on_set_mode = Some(parse_count_arg(EXIT_ON_SET_MODE_FLAG, args.next())?);
            Ok(true)
        }
        EXIT_ON_SET_MODE_RUNS_FLAG => {
            let value = parse_count_arg(EXIT_ON_SET_MODE_RUNS_FLAG, args.next())?;
            options.exit_on_set_mode_runs = Some(value);
            Ok(true)
        }
        SET_MODE_WAIT_FOR_FLAG => {
            options.set_mode_wait_for = Some(parse_text_arg(SET_MODE_WAIT_FOR_FLAG, args.next())?);
            Ok(true)
        }
        _ => Ok(false),
    }
}

fn parse_modes_arg(value: Option<String>) -> Result<(String, Vec<(String, String)>), String> {
    let value = parse_text_arg(MODES_FLAG, value)?;
    let Some((current, list)) = value.split_once(':') else {
        return Err(format!("invalid modes value: {value}"));
    };
    if current.is_empty() || list.is_empty() {
        return Err(format!("invalid modes value: {value}"));
    }
    let mut entries = Vec::new();
    for item in list.split(',') {
        let Some((id, name)) = item.split_once('=') else {
            return Err(format!("invalid mode entry: {item}"));
        };
        if id.is_empty() || name.is_empty() {
            return Err(format!("invalid mode entry: {item}"));
        }
        entries.push((id.to_owned(), name.to_owned()));
    }
    Ok((current.to_owned(), entries))
}
