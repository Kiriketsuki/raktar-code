use std::path::PathBuf;

use raktar_core::{
    AgentModel, AgentModelOptions, AgentModels, ProviderCheckResult, cut_utf16, trim_white_space,
};
use raktar_host::{EnvironmentVariable, HostError, HostErrorTag, resolve_executable};
use raktar_launch::home_folder_from_env;
use raktar_messages::LocalAgentSettings;
use raktar_provider_acp::{AcpConnection, AcpError, AcpOptions, ModelList};

use super::config::{AGENT_VERSION_MAX_CHARS, CONNECTION_CLOSE_TIMEOUT, ReadyCheckConfig};
use crate::host_link::{
    HostLink, HostProcess, ScrubConfig, environment_variables, log_agent_start_error_output,
};

const RESOLVE_TASK_FAILED_MESSAGE: &str = "the executable check did not finish";
const CURRENT_FOLDER_FAILED_MESSAGE: &str = "the server working folder is not available";
const PROCESS_START_FAILED_MESSAGE: &str = "the agent process could not start";
const READY_CHECK_STOP_GRACE_MS: u64 = 0;
const CAUSE_CHECK_FAILED: &str = "check-failed";
const CAUSE_TIMEOUT: &str = "timeout";
const CAUSE_SIGN_IN_REQUIRED: &str = "sign-in-required";
const CAUSE_DETECTION_ERROR: &str = "detection-error";

struct ResolvedExecutable {
    program: String,
    working_folder: String,
    environment: Vec<EnvironmentVariable>,
}

struct ReadySession {
    session_id: String,
    agent_version: Option<String>,
    models: ModelList,
}

pub(crate) async fn run_provider_check(
    links: HostLink,
    settings: LocalAgentSettings,
    config: &ReadyCheckConfig,
) -> ProviderCheckResult {
    if !settings.enabled {
        return ProviderCheckResult::Disabled;
    }
    let executable = trim_white_space(&settings.executable).to_string();
    if executable.is_empty() {
        return ProviderCheckResult::NotConfigured;
    }
    let environment = environment_variables(&settings.environment);
    let resolved =
        match resolve_executable_async(&executable, &environment, config.check_timeout).await {
            Ok(resolved) => resolved,
            Err(result) => return result,
        };
    let mut process = match start_check_process(&links, &settings, &resolved).await {
        Ok(process) => process,
        Err(result) => return result,
    };
    let result = run_exchange(&mut process, &resolved.working_folder, config).await;
    maybe_log_check_error_output(&process, &result);
    process.stop().await;
    result
}

async fn start_check_process(
    links: &HostLink,
    settings: &LocalAgentSettings,
    resolved: &ResolvedExecutable,
) -> Result<HostProcess, ProviderCheckResult> {
    let request = raktar_host::StartProcess {
        program: resolved.program.clone(),
        arguments: settings.arguments.clone(),
        environment: resolved.environment.clone(),
        remove_environment: Vec::new(),
        working_folder: resolved.working_folder.clone(),
    };
    let scrub = launch_scrub_config(settings);
    HostProcess::start_with_scrub(links, request, READY_CHECK_STOP_GRACE_MS, scrub)
        .await
        .map_err(|message| ProviderCheckResult::DetectionError {
            message: if message.is_empty() {
                PROCESS_START_FAILED_MESSAGE.to_string()
            } else {
                message
            },
        })
}

fn launch_scrub_config(settings: &LocalAgentSettings) -> ScrubConfig {
    let home = home_folder_from_env(|name| std::env::var_os(name)).ok();
    let home_text = home.as_deref().and_then(|path| path.to_str());
    ScrubConfig::from_launch(&settings.environment, &settings.arguments, home_text)
}

fn ready_check_failure_cause(result: &ProviderCheckResult) -> Option<&'static str> {
    match result {
        ProviderCheckResult::CheckFailed => Some(CAUSE_CHECK_FAILED),
        ProviderCheckResult::Timeout => Some(CAUSE_TIMEOUT),
        ProviderCheckResult::SignInRequired { .. } => Some(CAUSE_SIGN_IN_REQUIRED),
        ProviderCheckResult::DetectionError { .. } => Some(CAUSE_DETECTION_ERROR),
        _ => None,
    }
}

fn maybe_log_check_error_output(process: &HostProcess, result: &ProviderCheckResult) {
    if let Some(cause) = ready_check_failure_cause(result)
        && let Some(excerpt) = process.take_error_output_excerpt()
    {
        log_agent_start_error_output(
            raktar_core::LOCAL_PROVIDER_ID,
            cause,
            process.exit_code().flatten(),
            &excerpt,
        );
    }
}

async fn resolve_executable_async(
    executable: &str,
    environment: &[EnvironmentVariable],
    limit: std::time::Duration,
) -> Result<ResolvedExecutable, ProviderCheckResult> {
    let current_folder = match std::env::current_dir() {
        Ok(folder) => folder,
        Err(_) => {
            return Err(ProviderCheckResult::DetectionError {
                message: CURRENT_FOLDER_FAILED_MESSAGE.to_string(),
            });
        }
    };
    let home = home_folder_from_env(|name| std::env::var_os(name))
        .unwrap_or_else(|_| current_folder.clone());
    let path_value = host_path_value();
    let executable = executable.to_string();
    let resolved_environment = environment.to_vec();
    let task_environment = resolved_environment.clone();
    let current_for_task = current_folder.clone();
    let task = tokio::task::spawn_blocking(move || {
        resolve_executable(
            &executable,
            &path_value,
            &task_environment,
            &home,
            &current_for_task,
        )
    });
    let resolved = match tokio::time::timeout(limit, task).await {
        Ok(Ok(result)) => result,
        Ok(Err(_)) => {
            return Err(ProviderCheckResult::DetectionError {
                message: RESOLVE_TASK_FAILED_MESSAGE.to_string(),
            });
        }
        Err(_) => return Err(ProviderCheckResult::Timeout),
    };
    match resolved {
        Ok(path) => Ok(ResolvedExecutable {
            program: path.to_string_lossy().into_owned(),
            working_folder: current_folder.to_string_lossy().into_owned(),
            environment: resolved_environment,
        }),
        Err(error) => Err(detection_result_from_host(&error)),
    }
}

fn detection_result_from_host(error: &HostError) -> ProviderCheckResult {
    match error.tag() {
        HostErrorTag::ExecutableEmpty => ProviderCheckResult::NotConfigured,
        HostErrorTag::ExecutableNotFound => ProviderCheckResult::NotFound,
        _ => ProviderCheckResult::DetectionError {
            message: error.message().to_string(),
        },
    }
}

fn host_path_value() -> String {
    std::env::var_os("PATH")
        .or_else(|| std::env::var_os("Path"))
        .map(|value| value.to_string_lossy().into_owned())
        .unwrap_or_default()
}

struct ReadyConnection<'a> {
    process: &'a mut HostProcess,
    connection: Option<AcpConnection>,
}

impl<'a> ReadyConnection<'a> {
    fn new(process: &'a mut HostProcess, connection: AcpConnection) -> Self {
        Self {
            process,
            connection: Some(connection),
        }
    }

    async fn close(mut self) {
        self.process.begin_stop();
        if let Some(connection) = self.connection.take() {
            close_connection(connection).await;
        }
    }
}

impl Drop for ReadyConnection<'_> {
    fn drop(&mut self) {
        if self.connection.is_some() {
            self.process.begin_stop();
        }
    }
}

async fn run_exchange(
    process: &mut HostProcess,
    working_folder: &str,
    config: &ReadyCheckConfig,
) -> ProviderCheckResult {
    let Some((writer, reader)) = process.take_io() else {
        return ProviderCheckResult::CheckFailed;
    };
    let connection = match AcpConnection::open(writer, reader, acp_options(config)).await {
        Ok(connection) => connection,
        Err(error) => return exchange_error_result(&error),
    };
    let mut ready = ReadyConnection::new(process, connection);
    let result = match ready.connection.as_mut() {
        Some(connection) => run_ready_session(connection, working_folder, config).await,
        None => ProviderCheckResult::CheckFailed,
    };
    ready.close().await;
    result
}

async fn run_ready_session(
    connection: &mut AcpConnection,
    working_folder: &str,
    config: &ReadyCheckConfig,
) -> ProviderCheckResult {
    let timed = tokio::time::timeout(
        config.check_timeout,
        open_ready_session(connection, working_folder, config),
    )
    .await;
    match timed {
        Err(_) => ProviderCheckResult::Timeout,
        Ok(Err(AcpError::SignInRequired { methods })) => {
            ProviderCheckResult::SignInRequired { methods }
        }
        Ok(Err(error)) => exchange_error_result(&error),
        Ok(Ok(session)) => {
            // Spec 06 B47: the time to delete the test session is outside the 60 seconds.
            delete_test_session(connection, &session.session_id).await;
            ProviderCheckResult::CheckSuccess {
                agent_version: session.agent_version,
                models: Some(agent_models(session.models)),
            }
        }
    }
}

fn exchange_error_result(error: &AcpError) -> ProviderCheckResult {
    match error {
        AcpError::InitializeTimeout | AcpError::SessionNewTimeout => ProviderCheckResult::Timeout,
        other => {
            tracing::debug!(
                component = crate::logging::COMPONENT,
                event = "provider_check_exchange_failed",
                error_tag = other.tag(),
                message = "ready check exchange failed"
            );
            ProviderCheckResult::CheckFailed
        }
    }
}

fn acp_options(config: &ReadyCheckConfig) -> AcpOptions {
    AcpOptions {
        initialize_timeout: config.check_timeout,
        new_session_timeout: config.check_timeout,
        delete_timeout: config.session_delete_limit,
        ..AcpOptions::default()
    }
}

async fn open_ready_session(
    connection: &mut AcpConnection,
    working_folder: &str,
    config: &ReadyCheckConfig,
) -> Result<ReadySession, AcpError> {
    let initialized = connection.initialize().await?;
    let session = connection
        .open_session(&PathBuf::from(working_folder))
        .await?;
    let session_id = session.native_conversation_id.clone();
    let models = connection
        .wait_for_model_update(config.model_update_wait)
        .await;
    Ok(ReadySession {
        session_id,
        agent_version: normalize_agent_version(initialized.agent.version.as_deref()),
        models,
    })
}

async fn delete_test_session(connection: &AcpConnection, session_id: &str) {
    if let Err(error) = connection.delete_session(session_id).await {
        tracing::debug!(
            component = crate::logging::COMPONENT,
            event = "provider_check_delete_failed",
            error_tag = error.tag(),
            message = "ready check test session delete failed"
        );
    }
}

async fn close_connection(connection: AcpConnection) {
    // The blocking task owns the connection and its driver thread until the thread ends.
    // When the limit passes, this call returns and the caller still stops the agent process.
    // Stopping the process closes its pipes, so the driver thread ends under that task.
    let joined = tokio::task::spawn_blocking(move || connection.close());
    match tokio::time::timeout(CONNECTION_CLOSE_TIMEOUT, joined).await {
        Ok(Ok(Ok(()))) => {}
        Ok(Ok(Err(error))) => {
            tracing::debug!(
                component = crate::logging::COMPONENT,
                event = "provider_check_close_failed",
                error_tag = error.tag(),
                message = "ready check connection close failed"
            );
        }
        Ok(Err(_)) => {
            tracing::debug!(
                component = crate::logging::COMPONENT,
                event = "provider_check_close_task_failed",
                message = "ready check close task did not finish"
            );
        }
        Err(_) => {
            tracing::debug!(
                component = crate::logging::COMPONENT,
                event = "provider_check_close_timeout",
                message = "ready check connection close timed out"
            );
        }
    }
}

fn normalize_agent_version(version: Option<&str>) -> Option<String> {
    let version = version?;
    let trimmed = trim_white_space(version);
    if trimmed.is_empty() {
        return None;
    }
    Some(cut_utf16(trimmed, AGENT_VERSION_MAX_CHARS).to_string())
}

fn agent_models(models: ModelList) -> AgentModels {
    let options = models
        .models
        .into_iter()
        .map(|model| AgentModel {
            id: model.id,
            name: model.name,
        })
        .collect();
    AgentModels::ModelChoice {
        current_value: models.current,
        options: AgentModelOptions::Flat(options),
    }
}
