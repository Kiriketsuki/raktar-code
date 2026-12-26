#[path = "options_parse.rs"]
mod parse;

use std::time::Duration;

use agent_client_protocol::v1::schema::{
    PermissionOptionKind, SessionConfigOption, SessionConfigOptionCategory,
    SessionConfigSelectOption, SessionConfigSelectOptions, SessionMode, SessionModeState, ToolKind,
};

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
    StreamTwoBlocks,
    OpenItems,
    FileChange,
    RealShape,
    PlanA84,
    PlanEmpty,
    PlanRemoved,
    PlanFourRemoved,
    PlanFourThenEmpty,
    PlanFourThenCancelled,
    PlanFirstCancelled,
    PlanCompletedThenEmpty,
    BreakTransport,
    OverlongLine,
    TwoApprovals,
    HoldTextWithPlanAndTool,
    StreamTwoThoughtBlocks,
    CancelledThenExit,
    CancelledSilent,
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
            "stream-two-blocks" => Ok(Self::StreamTwoBlocks),
            "open-items" => Ok(Self::OpenItems),
            "file-change" => Ok(Self::FileChange),
            "real-shape" => Ok(Self::RealShape),
            "plan-a84" => Ok(Self::PlanA84),
            "plan-empty" => Ok(Self::PlanEmpty),
            "plan-removed" => Ok(Self::PlanRemoved),
            "plan-four-removed" => Ok(Self::PlanFourRemoved),
            "plan-four-then-empty" => Ok(Self::PlanFourThenEmpty),
            "plan-four-then-cancelled" => Ok(Self::PlanFourThenCancelled),
            "plan-first-cancelled" => Ok(Self::PlanFirstCancelled),
            "plan-completed-then-empty" => Ok(Self::PlanCompletedThenEmpty),
            other => Self::parse_extra(other),
        }
    }

    fn parse_extra(value: &str) -> Result<Self, String> {
        match value {
            "break-transport" => Ok(Self::BreakTransport),
            "overlong-line" => Ok(Self::OverlongLine),
            "two-approvals" => Ok(Self::TwoApprovals),
            "hold-text-with-plan-and-tool" => Ok(Self::HoldTextWithPlanAndTool),
            "stream-two-thought-blocks" => Ok(Self::StreamTwoThoughtBlocks),
            "cancelled-then-exit" => Ok(Self::CancelledThenExit),
            "cancelled-silent" => Ok(Self::CancelledSilent),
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
    pub fail_load_runs: Option<usize>,
    pub load_error_message: Option<String>,
    pub exit_on_load: bool,
    pub load_counter: Option<String>,
    pub exit_on_load_count: Option<usize>,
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
    pub prompt_pid_log: Option<String>,
    pub hang_first_set_config: bool,
    pub fail_set_config: bool,
    pub fail_set_config_on: Option<usize>,
    pub fail_set_config_runs: Option<usize>,
    pub exit_on_set_config: Option<usize>,
    pub exit_on_set_config_runs: Option<usize>,
    pub set_config_arrived: Option<String>,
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
    pub log_env_name: Option<String>,
    pub log_env_file: Option<String>,
    pub close_arrived_file: Option<String>,
    pub close_wait_for: Option<String>,
    pub close_wait_count: Option<usize>,
    pub close_replied_file: Option<String>,
    pub ask_permission_on_close: bool,
    pub prompt_error_message: Option<String>,
    pub prompt_error_code: Option<i32>,
    pub prompt_error_data: Option<String>,
    pub stream_parts: usize,
    pub stream_part_bytes: usize,
    pub stream_first_block: bool,
    pub stream_second_wait_for: Option<String>,
    pub stream_end_wait_for: Option<String>,
    pub permission_outcome_file: Option<String>,
    pub second_wait_for: Option<String>,
    pub by_hand: Option<String>,
    pub by_hand_growth: Option<Duration>,
    pub fail_stderr: Vec<String>,
    pub fail_stderr_file: Option<String>,
    pub fail_exit_code: Option<i32>,
    pub(crate) stderr_flood_bytes: Option<usize>,
    pub(crate) stderr_on_prompt_file: Option<String>,
    pub(crate) stderr_on_load_file: Option<String>,
    pub(crate) initialize_version_2: bool,
    pub(crate) fork_session: bool,
    pub(crate) new_session_pid_log: Option<String>,
    pub(crate) disconnect_marker: Option<String>,
    pub(crate) handshake_arrived: Option<String>,
    pub(crate) session_call_arrived: Option<String>,
    pub(crate) session_call_wait_for: Option<String>,
    pub(crate) set_mode_arrived: Option<String>,
    pub(crate) prompt_arrived: Option<String>,
    pub(crate) raw_permission_tool_call_file: Option<String>,
}

impl ScriptOptions {
    pub fn from_args(args: impl IntoIterator<Item = String>) -> Result<Self, String> {
        let mut options = Self::default();
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            parse::apply_arg(&mut options, &arg, &mut args)?;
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

#[cfg(test)]
mod tests {
    use super::{ScriptOptions, TurnScript};

    fn parse(args: &[&str]) -> Result<ScriptOptions, String> {
        ScriptOptions::from_args(args.iter().map(|arg| (*arg).to_owned()))
    }

    #[test]
    fn parses_prompt_pid_log_flag() {
        let options = parse(&["--prompt-pid-log", "pid.log"]).unwrap();
        assert_eq!(options.prompt_pid_log.as_deref(), Some("pid.log"));
    }

    #[test]
    fn parses_set_config_sync_flags() {
        let options = parse(&[
            "--set-config-arrived",
            "arrived.flag",
            "--set-config-wait-for",
            "go.flag",
        ])
        .unwrap();
        assert_eq!(options.set_config_arrived.as_deref(), Some("arrived.flag"));
        assert_eq!(options.set_config_wait_for.as_deref(), Some("go.flag"));
    }

    #[test]
    fn parses_log_env_flags() {
        let options = parse(&["--log-env-name", "TEST_VAR", "--log-env-file", "env.log"]).unwrap();
        assert_eq!(options.log_env_name.as_deref(), Some("TEST_VAR"));
        assert_eq!(options.log_env_file.as_deref(), Some("env.log"));
    }

    #[test]
    fn parses_stream_two_blocks_flags() {
        let options = parse(&[
            "--turn-script",
            "stream-two-blocks",
            "--stream-second-wait-for",
            "second.flag",
            "--stream-end-wait-for",
            "end.flag",
        ])
        .unwrap();
        assert_eq!(options.turn_script, super::TurnScript::StreamTwoBlocks);
        assert_eq!(
            options.stream_second_wait_for.as_deref(),
            Some("second.flag")
        );
        assert_eq!(options.stream_end_wait_for.as_deref(), Some("end.flag"));
    }

    #[test]
    fn rejects_missing_or_empty_values_for_new_flags() {
        for flag in [
            "--prompt-pid-log",
            "--set-config-arrived",
            "--set-config-wait-for",
            "--log-env-name",
            "--log-env-file",
            "--stream-second-wait-for",
            "--stream-end-wait-for",
        ] {
            assert!(parse(&[flag]).is_err(), "{flag} must require a value");
            assert!(parse(&[flag, ""]).is_err(), "{flag} must reject empty text");
        }
    }

    #[test]
    fn from_args_parses_file_change_turn_script() {
        let args = [
            "--turn-script",
            "file-change",
            "--tool-call-title",
            "Update src/report.rs",
            "--tool-call-locations",
            "src/report.rs",
        ]
        .into_iter()
        .map(str::to_owned);

        let options = ScriptOptions::from_args(args).expect("parse file-change options");

        assert_eq!(options.turn_script, TurnScript::FileChange);
        assert_eq!(
            options.tool_call_title.as_deref(),
            Some("Update src/report.rs")
        );
        assert_eq!(options.tool_call_locations, vec!["src/report.rs"]);
    }

    #[test]
    fn parses_load_counter_and_exit_on_load_count_flags() {
        let options = parse(&["--load-counter", "loads.log", "--exit-on-load-count", "2"]).unwrap();
        assert_eq!(options.load_counter.as_deref(), Some("loads.log"));
        assert_eq!(options.exit_on_load_count, Some(2));
    }

    #[test]
    fn rejects_invalid_load_counter_and_exit_on_load_count_values() {
        for flag in ["--load-counter", "--exit-on-load-count"] {
            assert!(parse(&[flag]).is_err(), "{flag} must require a value");
            assert!(parse(&[flag, ""]).is_err(), "{flag} must reject empty text");
        }
        assert!(
            parse(&["--exit-on-load-count", "0"]).is_err(),
            "--exit-on-load-count must reject zero"
        );
        assert!(
            parse(&["--exit-on-load-count", "-1"]).is_err(),
            "--exit-on-load-count must reject negative values"
        );
    }

    #[test]
    fn parses_stderr_script_flags() {
        let options = parse(&[
            "--fail-stderr",
            "first",
            "--fail-stderr",
            "second",
            "--fail-stderr-file",
            "error.txt",
            "--fail-exit-code",
            "42",
            "--stderr-flood-bytes",
            "4096",
            "--stderr-on-prompt-file",
            "prompt.err",
            "--stderr-on-load-file",
            "load.err",
        ])
        .unwrap();
        assert_eq!(options.fail_stderr, vec!["first", "second"]);
        assert_eq!(options.fail_stderr_file.as_deref(), Some("error.txt"));
        assert_eq!(options.fail_exit_code, Some(42));
        assert_eq!(options.stderr_flood_bytes, Some(4096));
        assert_eq!(options.stderr_on_prompt_file.as_deref(), Some("prompt.err"));
        assert_eq!(options.stderr_on_load_file.as_deref(), Some("load.err"));
    }

    #[test]
    fn parses_negative_and_zero_fail_exit_code() {
        assert_eq!(
            parse(&["--fail-exit-code", "0"]).unwrap().fail_exit_code,
            Some(0)
        );
        assert_eq!(
            parse(&["--fail-exit-code", "-2"]).unwrap().fail_exit_code,
            Some(-2)
        );
        assert_eq!(
            parse(&["--stderr-flood-bytes", "0"])
                .unwrap()
                .stderr_flood_bytes,
            Some(0)
        );
    }

    #[test]
    fn rejects_invalid_stderr_script_values() {
        for flag in [
            "--fail-stderr",
            "--fail-stderr-file",
            "--fail-exit-code",
            "--stderr-flood-bytes",
            "--stderr-on-prompt-file",
            "--stderr-on-load-file",
            "--token",
            "--password",
        ] {
            assert!(parse(&[flag]).is_err(), "{flag} must require a value");
            assert!(parse(&[flag, ""]).is_err(), "{flag} must reject empty text");
        }
        assert!(parse(&["--stderr-flood-bytes", "-1"]).is_err());
        assert!(parse(&["--stderr-flood-bytes", "abc"]).is_err());
        assert!(parse(&["--fail-exit-code", "bad"]).is_err());
        assert!(parse(&["--token="]).is_err());
        assert!(parse(&["--password="]).is_err());
    }

    #[test]
    fn accepts_passthrough_secret_flags() {
        assert!(parse(&["--token=val"]).is_ok());
        assert!(parse(&["--token", "val"]).is_ok());
        assert!(parse(&["--password=val"]).is_ok());
        assert!(parse(&["--password", "val"]).is_ok());
    }

    #[test]
    fn parses_extra_open_step_flags() {
        let options = parse(&[
            "--initialize-version-2",
            "--fork-session",
            "--new-session-pid-log",
            "new-pids.log",
            "--disconnect-marker",
            "eof.flag",
            "--handshake-arrived",
            "hs.arr",
            "--session-call-arrived",
            "sc.arr",
            "--session-call-wait-for",
            "sc.go",
            "--set-mode-arrived",
            "mode.arr",
            "--prompt-arrived",
            "prompt.arr",
            "--raw-permission-tool-call-file",
            "perm.json",
            "--turn-script",
            "cancelled-then-exit",
        ])
        .unwrap();
        assert!(options.initialize_version_2);
        assert!(options.fork_session);
        assert_eq!(options.new_session_pid_log.as_deref(), Some("new-pids.log"));
        assert_eq!(options.disconnect_marker.as_deref(), Some("eof.flag"));
        assert_eq!(options.handshake_arrived.as_deref(), Some("hs.arr"));
        assert_eq!(options.session_call_arrived.as_deref(), Some("sc.arr"));
        assert_eq!(options.session_call_wait_for.as_deref(), Some("sc.go"));
        assert_eq!(options.set_mode_arrived.as_deref(), Some("mode.arr"));
        assert_eq!(options.prompt_arrived.as_deref(), Some("prompt.arr"));
        assert_eq!(
            options.raw_permission_tool_call_file.as_deref(),
            Some("perm.json")
        );
        assert_eq!(options.turn_script, TurnScript::CancelledThenExit);
        let thought = parse(&["--turn-script", "stream-two-thought-blocks"]).unwrap();
        assert_eq!(thought.turn_script, TurnScript::StreamTwoThoughtBlocks);
    }
}
