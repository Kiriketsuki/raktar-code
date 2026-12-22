mod config;
mod failures;
mod listener;
mod reports;
mod state_open;
mod stop;
mod write_access;

use std::process::ExitCode;
use std::sync::Arc;

use raktar_launch::read_launch_message;
use tokio::net::TcpListener;

use crate::error::EXIT_STARTUP_FAILURE;
use crate::http::{HttpServer, HttpState};
use crate::identity;
use crate::lock::{self, LockError, StateHomeLock};
use crate::logging::{self, COMPONENT};
use crate::runtime::RuntimeState;
use crate::timestamp::SystemClock;

use config::ServerConfig;
use failures::{fail_startup, refuse_owned};
use listener::{bind_listener, cleanup_owner_record, write_runtime_record};
use reports::send_readiness;
use state_open::open_state;
use stop::wait_for_stop;

pub(super) const UNKNOWN_IDENTITY: &str = "unknown";

pub fn run() -> ExitCode {
    if logging::init().is_err() {
        return ExitCode::from(EXIT_STARTUP_FAILURE);
    }
    let input = match read_launch_message(std::io::stdin().lock()) {
        Ok(input) => input,
        Err(error) => return fail_startup(UNKNOWN_IDENTITY, error.tag(), error.message()),
    };
    let (config, runtime_state) = ServerConfig::from_input(input);
    config::log_launch_input(&config);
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
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(_) => {
            return fail_startup(
                &identity,
                "runtime-start-failed",
                "could not start the server runtime",
            );
        }
    };
    runtime.block_on(run_ready_server(
        config,
        state_lock,
        identity,
        runtime_state,
    ))
}

async fn run_ready_server(
    config: ServerConfig,
    state_lock: StateHomeLock,
    identity: String,
    runtime_state: RuntimeState,
) -> ExitCode {
    let (listener, bound_port) = match bind_listener(&config, &identity).await {
        Ok(pair) => pair,
        Err(code) => return code,
    };
    if let Err(code) = write_runtime_record(&config.home_path, &identity, bound_port) {
        return code;
    }
    let (http_state, mut http_server) = spawn_http(&config, &identity, runtime_state, listener);
    let (mut command_system, migration_head) =
        match open_state(&config.home_path, &identity, config.emit_readiness).await {
            Ok(pair) => pair,
            Err(code) => {
                http_server.shutdown().await;
                return code;
            }
        };
    http_state.mark_ready(command_system.handle());
    if let Err(code) = send_readiness(&config, &identity) {
        http_server.shutdown().await;
        command_system.shutdown().await;
        cleanup_owner_record(&config.home_path, &identity);
        return code;
    }
    let ready_config = crate::provider_ready::ReadyCheckConfig {
        always_run_initial_check: false,
        ..crate::provider_ready::ReadyCheckConfig::default()
    };
    command_system.start_ready_check(ready_config);
    tracing::info!(
        component = COMPONENT,
        event = "server_ready",
        environment_identity = identity.as_str(),
        port = u64::from(bound_port),
        migration_head = migration_head,
        readiness_report = config.emit_readiness,
        message = "server is ready"
    );
    wait_for_stop(
        config.home_path,
        state_lock,
        identity,
        command_system,
        http_server,
    )
    .await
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
