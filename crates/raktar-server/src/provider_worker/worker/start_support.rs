use std::path::Path;

use raktar_core::trim_white_space;
use raktar_host::resolve_executable;
use raktar_launch::home_folder_from_env;
use raktar_messages::{ConfiguredProviderRecord, FailureItem};
use raktar_provider_acp::{AcpError, AcpOptions, PermissionMode};

use super::super::config::ProviderWorkerConfig;
use super::start_retry::{acp_failure, is_fatal_connection_error};
use super::state::failure;
use super::{
    MSG_EXECUTABLE_EMPTY, MSG_FOLDER_MISSING, MSG_RESOLVE_FAILED, MSG_RESOLVE_TIMEOUT,
    TAG_AGENT_START_FAILED, TAG_CONVERSATION_OPEN_FAILED, TAG_CONVERSATION_RESUME_FAILED,
};
use crate::host_link::environment_variables;

#[derive(Clone, Copy)]
pub(super) enum StartStepKind {
    OpenConversation,
    ResumeConversation,
}

impl StartStepKind {
    fn tag(self) -> &'static str {
        match self {
            Self::OpenConversation => TAG_CONVERSATION_OPEN_FAILED,
            Self::ResumeConversation => TAG_CONVERSATION_RESUME_FAILED,
        }
    }

    fn step_message(self) -> &'static str {
        match self {
            Self::OpenConversation => "The agent could not open a conversation.",
            Self::ResumeConversation => "The agent could not resume a conversation.",
        }
    }
}

pub(super) fn failed_start(
    step: StartStepKind,
    error: &AcpError,
    exit: Option<Option<i32>>,
) -> FailureItem {
    let Some(exit_code) = exit else {
        return acp_failure(error);
    };
    let (code, ending) = match exit_code {
        Some(code) => (
            Some(code.to_string()),
            format!("The agent process ended with exit code {code}."),
        ),
        None => (None, "The agent process ended by a signal.".to_string()),
    };
    if !uses_exit_code(error) {
        let base = acp_failure(error);
        return FailureItem {
            tag: base.tag,
            code,
            message: format!("{} {}", base.message, ending),
        };
    }
    FailureItem {
        tag: step.tag().to_string(),
        code,
        message: format!(
            "{} Check the agent installation and try again. {}",
            step.step_message(),
            ending
        ),
    }
}

fn uses_exit_code(error: &AcpError) -> bool {
    is_fatal_connection_error(error)
}

pub(super) fn check_folder(folder: &str) -> Result<(), String> {
    let path = Path::new(folder);
    if !folder.trim().is_empty() && path.is_absolute() && path.is_dir() {
        return Ok(());
    }
    Err(format!("{MSG_FOLDER_MISSING}{folder}"))
}

pub(super) async fn resolve_agent_program(
    provider: &ConfiguredProviderRecord,
    config: &ProviderWorkerConfig,
) -> Result<String, FailureItem> {
    let executable = trim_white_space(&provider.executable).to_string();
    if executable.is_empty() {
        return Err(failure(TAG_AGENT_START_FAILED, MSG_EXECUTABLE_EMPTY));
    }
    let current = match std::env::current_dir() {
        Ok(current) => current,
        Err(_) => {
            return Err(failure(
                TAG_AGENT_START_FAILED,
                "The server working folder is not available.",
            ));
        }
    };
    let home =
        home_folder_from_env(|name| std::env::var_os(name)).unwrap_or_else(|_| current.clone());
    let path_value = host_path_value();
    let environment = environment_variables(&provider.environment);
    let task_current = current.clone();
    let task = tokio::task::spawn_blocking(move || {
        resolve_executable(&executable, &path_value, &environment, &home, &task_current)
    });
    let resolved = match tokio::time::timeout(config.resolve_timeout, task).await {
        Err(_) => return Err(failure(TAG_AGENT_START_FAILED, MSG_RESOLVE_TIMEOUT)),
        Ok(Err(_)) => return Err(failure(TAG_AGENT_START_FAILED, MSG_RESOLVE_FAILED)),
        Ok(Ok(result)) => result,
    };
    match resolved {
        Ok(path) => Ok(path.to_string_lossy().into_owned()),
        Err(error) => Err(failure(TAG_AGENT_START_FAILED, error.message())),
    }
}

fn host_path_value() -> String {
    std::env::var_os("PATH")
        .or_else(|| std::env::var_os("Path"))
        .map(|value| value.to_string_lossy().into_owned())
        .unwrap_or_default()
}

pub(super) fn acp_options(config: &ProviderWorkerConfig, program: String) -> AcpOptions {
    AcpOptions {
        initialize_timeout: config.startup_timeout,
        new_session_timeout: config.startup_timeout,
        load_session_timeout: config.startup_timeout,
        resume_session_timeout: config.startup_timeout,
        close_session_timeout: config.close_session_timeout,
        stop_confirmation_timeout: config.stop_confirmation_timeout,
        agent_program: Some(program),
        ..AcpOptions::default()
    }
}

pub(super) fn can_open_new_after_load_error(error: &AcpError) -> bool {
    matches!(
        error,
        AcpError::ReactivationUnsupported
            | AcpError::ProtocolError
            | AcpError::RejectedRequest
            | AcpError::SignInRequired { .. }
    )
}

const LOAD_ERR_SESSION_LOAD_TIMEOUT: &str = "agent did not answer session load in time";
const LOAD_ERR_SESSION_RESUME_TIMEOUT: &str = "agent did not answer session resume in time";
const LOAD_ERR_SIGN_IN_REQUIRED: &str = "agent requires sign-in";
const LOAD_ERR_REACTIVATION_UNSUPPORTED: &str =
    "agent supports neither session load nor session resume";
const LOAD_ERR_REJECTED: &str = "agent rejected the request";
const LOAD_ERR_MALFORMED_FRAME: &str = "agent sent a malformed frame";
const LOAD_ERR_TRANSPORT_CLOSED: &str = "agent connection closed";
const LOAD_ERR_FALLBACK: &str = "conversation load failed";

pub(super) fn load_error_log_text(error: &AcpError) -> &'static str {
    match error {
        AcpError::SessionLoadTimeout => LOAD_ERR_SESSION_LOAD_TIMEOUT,
        AcpError::SessionResumeTimeout => LOAD_ERR_SESSION_RESUME_TIMEOUT,
        AcpError::SignInRequired { .. } => LOAD_ERR_SIGN_IN_REQUIRED,
        AcpError::ReactivationUnsupported => LOAD_ERR_REACTIVATION_UNSUPPORTED,
        AcpError::RejectedRequest | AcpError::ProtocolError => LOAD_ERR_REJECTED,
        AcpError::MalformedFrame => LOAD_ERR_MALFORMED_FRAME,
        AcpError::TransportClosed => LOAD_ERR_TRANSPORT_CLOSED,
        _ => LOAD_ERR_FALLBACK,
    }
}

pub(super) fn map_permission_mode(mode: raktar_messages::PermissionMode) -> PermissionMode {
    match mode {
        raktar_messages::PermissionMode::AskFirst => PermissionMode::AskFirst,
        raktar_messages::PermissionMode::AcceptEdits => PermissionMode::AcceptEdits,
        raktar_messages::PermissionMode::RoutineActions => PermissionMode::RoutineActions,
        raktar_messages::PermissionMode::Unrestricted => PermissionMode::Unrestricted,
    }
}

pub(super) fn map_work_style(style: raktar_messages::WorkStyle) -> raktar_provider_acp::WorkStyle {
    match style {
        raktar_messages::WorkStyle::Normal => raktar_provider_acp::WorkStyle::Normal,
        raktar_messages::WorkStyle::PlanOnly => raktar_provider_acp::WorkStyle::PlanOnly,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_start_keeps_acp_words_when_exit_code_is_present() {
        let error = AcpError::SignInRequired {
            methods: vec!["device".to_string()],
        };
        let item = failed_start(StartStepKind::OpenConversation, &error, Some(Some(1)));
        assert_eq!(item.tag, "sign-in-required");
        assert!(item.message.contains("sign-in"));
        assert_eq!(item.code.as_deref(), Some("1"));
    }

    #[test]
    fn failed_start_uses_step_words_for_a_broken_connection() {
        let item = failed_start(
            StartStepKind::OpenConversation,
            &AcpError::TransportClosed,
            Some(Some(7)),
        );
        assert_eq!(item.tag, "conversation-open-failed");
        assert!(item.message.contains("open a conversation"));
        assert_eq!(item.code.as_deref(), Some("7"));
    }

    #[test]
    fn load_error_log_text_returns_fixed_words_for_each_error_kind() {
        assert_eq!(
            load_error_log_text(&AcpError::RejectedRequest),
            LOAD_ERR_REJECTED
        );
        assert_eq!(
            load_error_log_text(&AcpError::SessionLoadTimeout),
            LOAD_ERR_SESSION_LOAD_TIMEOUT
        );
        assert_eq!(
            load_error_log_text(&AcpError::SessionResumeTimeout),
            LOAD_ERR_SESSION_RESUME_TIMEOUT
        );
        assert_eq!(
            load_error_log_text(&AcpError::TransportClosed),
            LOAD_ERR_TRANSPORT_CLOSED
        );
    }
}
