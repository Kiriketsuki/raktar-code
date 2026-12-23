use std::path::PathBuf;

use raktar_core::{
    AgentModel, AgentModelOptions, AgentModels, ProviderCheckResult, cut_utf16, trim_white_space,
};
use raktar_host::{EnvironmentVariable, HostError, HostErrorTag, resolve_executable};
use raktar_messages::LocalAgentSettings;
use raktar_provider_acp::{AcpConnection, AcpError, AcpOptions, ModelList};

use super::config::{AGENT_VERSION_MAX_CHARS, ReadyCheckConfig};
use super::host_link::{HostLink, HostProcess, environment_variables};

const RESOLVE_TASK_FAILED_MESSAGE: &str = "the executable check did not finish";
const CURRENT_FOLDER_FAILED_MESSAGE: &str = "the server working folder is not available";
const PROCESS_START_FAILED_MESSAGE: &str = "the agent process could not start";

struct ResolvedExecutable {
    program: String,
    working_folder: String,
    environment: Vec<EnvironmentVariable>,
}

struct ExchangeOutput {
    agent_version: Option<String>,
    models: AgentModels,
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
    let request = raktar_host::StartProcess {
        program: resolved.program,
        arguments: settings.arguments.clone(),
        environment: resolved.environment,
        remove_environment: Vec::new(),
        working_folder: resolved.working_folder.clone(),
    };
    let mut process = match HostProcess::start(&links, request).await {
        Ok(process) => process,
        Err(message) => {
            return ProviderCheckResult::DetectionError {
                message: if message.is_empty() {
                    PROCESS_START_FAILED_MESSAGE.to_string()
                } else {
                    message
                },
            };
        }
    };
    let result = run_exchange(&mut process, &resolved.working_folder, config).await;
    process.stop().await;
    result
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
    let home = home_folder().unwrap_or_else(|| current_folder.clone());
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

fn home_folder() -> Option<PathBuf> {
    #[cfg(windows)]
    let variable = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"));
    #[cfg(not(windows))]
    let variable = std::env::var_os("HOME");
    variable.map(PathBuf::from)
}

fn host_path_value() -> String {
    std::env::var_os("PATH")
        .or_else(|| std::env::var_os("Path"))
        .map(|value| value.to_string_lossy().into_owned())
        .unwrap_or_default()
}

async fn run_exchange(
    process: &mut HostProcess,
    working_folder: &str,
    config: &ReadyCheckConfig,
) -> ProviderCheckResult {
    let Some((writer, reader)) = process.take_io() else {
        return ProviderCheckResult::CheckFailed;
    };
    let exchange = agent_exchange(writer, reader, working_folder, config);
    match tokio::time::timeout(config.check_timeout, exchange).await {
        Err(_) => ProviderCheckResult::Timeout,
        Ok(Ok(output)) => ProviderCheckResult::CheckSuccess {
            agent_version: output.agent_version,
            models: Some(output.models),
        },
        Ok(Err(AcpError::SignInRequired { methods })) => {
            ProviderCheckResult::SignInRequired { methods }
        }
        Ok(Err(error)) => exchange_error_result(&error),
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

async fn agent_exchange(
    writer: super::host_link::HostInputWriter,
    reader: super::host_link::HostOutputReader,
    working_folder: &str,
    config: &ReadyCheckConfig,
) -> Result<ExchangeOutput, AcpError> {
    let options = acp_options(config);
    let mut connection = AcpConnection::open(writer, reader, options).await?;
    let result = exchange_on_connection(&mut connection, working_folder, config).await;
    close_connection(connection).await;
    result
}

fn acp_options(config: &ReadyCheckConfig) -> AcpOptions {
    AcpOptions {
        initialize_timeout: config.check_timeout,
        new_session_timeout: config.check_timeout,
        delete_timeout: config.session_delete_limit,
        ..AcpOptions::default()
    }
}

async fn exchange_on_connection(
    connection: &mut AcpConnection,
    working_folder: &str,
    config: &ReadyCheckConfig,
) -> Result<ExchangeOutput, AcpError> {
    let initialized = connection.initialize().await?;
    let session = connection
        .open_session(&PathBuf::from(working_folder))
        .await?;
    let session_id = session.native_conversation_id.clone();
    let initial_count = session.models.models.len();
    let mut models = session.models;
    if initial_count <= 1 {
        models = connection
            .wait_for_model_update(initial_count, config.model_update_wait)
            .await;
    }
    delete_test_session(connection, &session_id).await;
    Ok(ExchangeOutput {
        agent_version: normalize_agent_version(initialized.agent.version.as_deref()),
        models: agent_models(models),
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
    let joined = tokio::task::spawn_blocking(move || connection.close()).await;
    match joined {
        Ok(Ok(())) => {}
        Ok(Err(error)) => {
            tracing::debug!(
                component = crate::logging::COMPONENT,
                event = "provider_check_close_failed",
                error_tag = error.tag(),
                message = "ready check connection close failed"
            );
        }
        Err(_) => {
            tracing::debug!(
                component = crate::logging::COMPONENT,
                event = "provider_check_close_task_failed",
                message = "ready check close task did not finish"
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
