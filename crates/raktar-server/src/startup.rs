mod config;
mod failures;
mod listener;
mod reports;
mod state_open;
mod stop;
mod write_access;

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use raktar_launch::read_launch_message;
use tokio::net::TcpListener;

use crate::command_task::CommandSystem;
use crate::error::EXIT_STARTUP_FAILURE;
use crate::http::{HttpServer, HttpState};
use crate::identity;
use crate::lock::{self, LockError, StateHomeLock};
use crate::logging::{self, COMPONENT};
use crate::provider_ready::ReadyCheckHandle;
use crate::runtime::RuntimeState;
use crate::timestamp::SystemClock;

use config::ServerConfig;
use failures::{fail_startup, refuse_owned};
use listener::{bind_listener, cleanup_owner_record, write_runtime_record};
use reports::send_readiness;
use state_open::open_state;
use stop::wait_for_stop;

pub(super) const UNKNOWN_IDENTITY: &str = "unknown";
const READY_CHECK_START_WAIT: Duration = Duration::from_secs(2);
const READY_CHECK_START_POLL: Duration = Duration::from_millis(5);

pub fn run() -> ExitCode {
    #[cfg(windows)]
    let server_job = raktar_win32::begin_server_job();
    if logging::init().is_err() {
        return ExitCode::from(EXIT_STARTUP_FAILURE);
    }
    logging::install_panic_hook();
    #[cfg(windows)]
    if let Err(reason) = server_job {
        logging::warn_event(UNKNOWN_IDENTITY, "server_job_failed", reason);
    }
    let (config, runtime_state) = match load_config() {
        Ok(pair) => pair,
        Err(code) => return code,
    };
    let start_folder = match server_start_folder() {
        Ok(folder) => folder,
        Err(code) => return code,
    };
    if let Err(error) = write_access::check_state_write_access(&config.home_path) {
        return fail_startup(UNKNOWN_IDENTITY, error.tag(), &error.message());
    }
    let state_lock = match lock::acquire_state_home_lock(&config.home_path) {
        Ok(state_lock) => state_lock,
        Err(LockError::Owned) => return refuse_owned(&config.home_path),
        Err(error) => return fail_startup(UNKNOWN_IDENTITY, error.tag(), error.message()),
    };
    let identity = match identity::load_or_create_environment_identity(&config.home_path) {
        Ok(identity) => identity,
        Err(error) => return fail_startup(UNKNOWN_IDENTITY, error.tag(), error.message()),
    };
    logging::info_event(
        &identity,
        "state_home_locked",
        "state home lock acquired and identity loaded",
    );
    let runtime = match build_server_runtime(&identity) {
        Ok(runtime) => runtime,
        Err(code) => return code,
    };
    runtime.block_on(run_ready_server(
        config,
        state_lock,
        identity,
        runtime_state,
        start_folder,
    ))
}

fn load_config() -> Result<(ServerConfig, RuntimeState), ExitCode> {
    let input = read_launch_message(std::io::stdin().lock())
        .map_err(|error| fail_startup(UNKNOWN_IDENTITY, error.tag(), error.message()))?;
    let (config, runtime_state) = ServerConfig::from_input(input);
    config::log_launch_input(&config);
    Ok((config, runtime_state))
}

fn server_start_folder() -> Result<PathBuf, ExitCode> {
    std::env::current_dir().map_err(|_| {
        fail_startup(
            UNKNOWN_IDENTITY,
            "start-folder-unavailable",
            "the server start folder is not available",
        )
    })
}

fn build_server_runtime(identity: &str) -> Result<tokio::runtime::Runtime, ExitCode> {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|_| {
            fail_startup(
                identity,
                "runtime-start-failed",
                "could not start the server runtime",
            )
        })
}

async fn run_ready_server(
    config: ServerConfig,
    state_lock: StateHomeLock,
    identity: String,
    runtime_state: RuntimeState,
    start_folder: PathBuf,
) -> ExitCode {
    let (http_state, mut http_server, bound_port) =
        match bind_and_spawn_http(&config, &identity, runtime_state).await {
            Ok(triple) => triple,
            Err(code) => return code,
        };
    let machine_name_task = spawn_machine_name_init(start_folder.clone());
    let (mut command_system, migration_head) =
        match open_ready_state(&config, &identity, &mut http_server).await {
            Ok(pair) => pair,
            Err(code) => return code,
        };
    finish_machine_name_init(machine_name_task, &identity).await;
    let startup = run_startup_steps(
        &config,
        &identity,
        &start_folder,
        &mut command_system,
        &http_state,
        &mut http_server,
    )
    .await;
    if let Err(code) = startup {
        return code;
    }
    finish_ready_server(
        config,
        state_lock,
        identity,
        command_system,
        http_server,
        bound_port,
        migration_head,
    )
    .await
}

async fn open_ready_state(
    config: &ServerConfig,
    identity: &str,
    http_server: &mut HttpServer,
) -> Result<(CommandSystem, i64), ExitCode> {
    match open_state(&config.home_path, identity, config.launch.emits_readiness()).await {
        Ok(pair) => Ok(pair),
        Err(code) => {
            http_server.shutdown().await;
            Err(code)
        }
    }
}

async fn run_startup_steps(
    config: &ServerConfig,
    identity: &str,
    start_folder: &Path,
    command_system: &mut CommandSystem,
    http_state: &HttpState,
    http_server: &mut HttpServer,
) -> Result<(), ExitCode> {
    if let Err(code) = prepare_startup(identity, start_folder, command_system, http_state).await {
        stop_failed_start(command_system, http_server, &config.home_path, identity).await;
        return Err(code);
    }
    if let Err(code) = send_readiness(config, identity) {
        stop_failed_start(command_system, http_server, &config.home_path, identity).await;
        return Err(code);
    }
    Ok(())
}

async fn finish_ready_server(
    config: ServerConfig,
    state_lock: StateHomeLock,
    identity: String,
    command_system: CommandSystem,
    http_server: HttpServer,
    bound_port: u16,
    migration_head: i64,
) -> ExitCode {
    let launch = config.launch;
    tracing::info!(
        component = COMPONENT,
        event = "server_ready",
        environment_identity = identity.as_str(),
        port = u64::from(bound_port),
        migration_head = migration_head,
        readiness_report = launch.emits_readiness(),
        message = "server is ready"
    );
    wait_for_stop(
        config.home_path,
        state_lock,
        identity,
        command_system,
        http_server,
        launch,
    )
    .await
}

async fn bind_and_spawn_http(
    config: &ServerConfig,
    identity: &str,
    runtime_state: RuntimeState,
) -> Result<(HttpState, HttpServer, u16), ExitCode> {
    let (listener, bound_port) = bind_listener(config, identity).await?;
    write_runtime_record(&config.home_path, identity, bound_port)?;
    let (http_state, http_server) = spawn_http(config, identity, runtime_state, listener);
    Ok((http_state, http_server, bound_port))
}

async fn prepare_startup(
    identity: &str,
    start_folder: &Path,
    command_system: &mut CommandSystem,
    http_state: &HttpState,
) -> Result<(), ExitCode> {
    record_report(identity, start_folder, command_system.handle()).await?;
    http_state.mark_ready(command_system.handle());
    let fresh_home = !has_stored_provider_rows(command_system).await;
    let ready_handle =
        command_system.start_ready_check(crate::provider_ready::ReadyCheckConfig::default());
    http_state.set_ready_check(ready_handle.clone());
    if fresh_home {
        wait_for_first_check(&ready_handle).await;
    }
    Ok(())
}

async fn record_report(
    identity: &str,
    start_folder: &Path,
    handle: crate::command_task::CommandHandle,
) -> Result<(), ExitCode> {
    match crate::startup_paths::record_startup_paths(&handle, start_folder, false).await {
        Ok(_) => Ok(()),
        Err(error) => Err(fail_startup(identity, error.tag(), error.message())),
    }
}

async fn stop_failed_start(
    command_system: &mut CommandSystem,
    http_server: &mut HttpServer,
    home_path: &Path,
    identity: &str,
) {
    http_server.shutdown().await;
    command_system.shutdown().await;
    cleanup_owner_record(home_path, identity);
}

async fn has_stored_provider_rows(command_system: &CommandSystem) -> bool {
    let store = command_system.store_handle();
    let record = store
        .read_model_row(
            raktar_core::PROVIDER_RECORD_KIND,
            raktar_core::LOCAL_PROVIDER_ID,
        )
        .await;
    if matches!(record, Ok(Some(_))) {
        return true;
    }
    let settings = store
        .read_model_row(
            raktar_core::LOCAL_AGENT_SETTINGS_KIND,
            raktar_core::LOCAL_PROVIDER_ID,
        )
        .await;
    matches!(settings, Ok(Some(_)))
}

async fn wait_for_first_check(handle: &ReadyCheckHandle) {
    let deadline = tokio::time::Instant::now() + READY_CHECK_START_WAIT;
    while handle.status().last_check_finished_ms.is_none() {
        if tokio::time::Instant::now() >= deadline {
            return;
        }
        tokio::time::sleep(READY_CHECK_START_POLL).await;
    }
}

fn spawn_machine_name_init(start_folder: PathBuf) -> tokio::task::JoinHandle<()> {
    tokio::task::spawn_blocking(move || {
        crate::profile::initialize_machine_name(&start_folder);
    })
}

async fn finish_machine_name_init(task: tokio::task::JoinHandle<()>, identity: &str) {
    if let Err(error) = task.await {
        let reason = if error.is_cancelled() {
            "machine name startup lookup was cancelled"
        } else {
            "machine name startup lookup panicked"
        };
        logging::warn_event(identity, "machine_name_init_failed", reason);
    }
}

fn spawn_http(
    config: &ServerConfig,
    identity: &str,
    runtime_state: RuntimeState,
    listener: TcpListener,
) -> (HttpState, HttpServer) {
    let http_state = HttpState::new(
        config.home_path.clone(),
        identity.to_string(),
        runtime_state,
        Arc::new(SystemClock),
    );
    let http_server = HttpServer::spawn(listener, http_state.clone());
    (http_state, http_server)
}
