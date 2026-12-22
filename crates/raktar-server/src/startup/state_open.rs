use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

use raktar_store::{ErrorKind as StoreErrorKind, Store, StoreError};

use crate::command_task::CommandSystem;
use crate::error::{EXIT_INCOMPATIBLE_DATABASE, EXIT_STARTUP_FAILURE};
use crate::logging::{self, COMPONENT};
use crate::state_home;

use super::failures::fail_startup;
use super::listener::cleanup_owner_record;
use super::reports::write_migration_progress;

const MIGRATION_PROGRESS_INTERVAL: Duration = Duration::from_secs(30);

pub(super) async fn open_state(
    home_path: &Path,
    identity: &str,
    emit_reports: bool,
) -> Result<(CommandSystem, i64), ExitCode> {
    let store = match open_store_with_progress(home_path, identity, emit_reports).await {
        Ok(store) => store,
        Err(code) => {
            cleanup_owner_record(home_path, identity);
            return Err(code);
        }
    };
    let migration_head = store.schema_version();
    logging::info_event(
        identity,
        "migrations_ready",
        "state database migrations are ready",
    );
    let command_system = start_server_tasks(home_path, identity, store).await?;
    Ok((command_system, migration_head))
}

async fn start_server_tasks(
    home_path: &Path,
    identity: &str,
    store: Store,
) -> Result<CommandSystem, ExitCode> {
    let mut command_system = match CommandSystem::start(store, identity.to_string()) {
        Ok(system) => system,
        Err(error) => {
            cleanup_owner_record(home_path, identity);
            return Err(fail_startup(identity, error.tag(), error.message()));
        }
    };
    let state = match command_system.handle().decision_state().await {
        Ok(state) => state,
        Err(error) => {
            command_system.shutdown().await;
            cleanup_owner_record(home_path, identity);
            return Err(fail_startup(identity, error.tag(), error.message()));
        }
    };
    tracing::info!(
        component = COMPONENT,
        event = "state_replayed",
        environment_identity = identity,
        environment_stream_position = state.environment_stream_position(),
        message = "stored events replayed before readiness"
    );
    Ok(command_system)
}

async fn open_store_with_progress(
    home_path: &Path,
    identity: &str,
    emit_reports: bool,
) -> Result<Store, ExitCode> {
    let db_path = state_home::database_path(home_path);
    if !emit_reports {
        return Store::open(db_path).map_err(|error| store_open_failure(identity, &error));
    }
    let (started_sender, mut started_receiver) = tokio::sync::mpsc::unbounded_channel::<()>();
    let task = tokio::task::spawn_blocking(move || {
        Store::open_with_migration_start(db_path, move || {
            if started_sender.send(()).is_err() {
                // The startup task stopped listening after a database failure.
            }
        })
    });
    match await_migrations_with_progress(task, &mut started_receiver, identity).await {
        Ok(Ok(store)) => Ok(store),
        Ok(Err(error)) => Err(store_open_failure(identity, &error)),
        Err(_) => Err(fail_startup(
            identity,
            "database-task-failed",
            "state database task ended without a result",
        )),
    }
}

async fn await_migrations_with_progress(
    mut task: tokio::task::JoinHandle<Result<Store, StoreError>>,
    started: &mut tokio::sync::mpsc::UnboundedReceiver<()>,
    identity: &str,
) -> Result<Result<Store, StoreError>, tokio::task::JoinError> {
    let mut started_seen = false;
    let mut interval: Option<tokio::time::Interval> = None;
    loop {
        if let Some(progress_interval) = interval.as_mut() {
            tokio::select! {
                result = &mut task => return result,
                _ = progress_interval.tick() => {
                    if !write_migration_progress(identity) {
                        interval = None;
                    }
                }
            }
        } else if !started_seen {
            tokio::select! {
                biased;
                signal = started.recv() => {
                    started_seen = true;
                    if signal.is_some() && write_migration_progress(identity) {
                        interval = Some(tokio::time::interval_at(
                            tokio::time::Instant::now() + MIGRATION_PROGRESS_INTERVAL,
                            MIGRATION_PROGRESS_INTERVAL,
                        ));
                    }
                }
                result = &mut task => return result,
            }
        } else {
            return (&mut task).await;
        }
    }
}

fn store_open_failure(identity: &str, error: &StoreError) -> ExitCode {
    let incompatible = error.kind() == StoreErrorKind::IncompatibleSchema;
    let (tag, message, code) = if incompatible {
        (
            "incompatible-database",
            "state database migration history is incompatible with this server",
            EXIT_INCOMPATIBLE_DATABASE,
        )
    } else {
        (
            "database-open-failed",
            "could not open the state database",
            EXIT_STARTUP_FAILURE,
        )
    };
    tracing::error!(
        component = COMPONENT,
        event = "startup_failed",
        environment_identity = identity,
        error_tag = tag,
        store_error_kind = error.kind().as_str(),
        message = message
    );
    ExitCode::from(code)
}
