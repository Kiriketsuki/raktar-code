use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use raktar_launch::{
    LaunchInput, LaunchMessage, MigrationProgressReport, ReadinessReport, StopError, StopInput,
    read_launch_message, read_stop_request, write_migration_progress_report,
    write_readiness_report,
};
use raktar_store::{ErrorKind as StoreErrorKind, Store, StoreError};
use tokio::net::TcpListener;

use crate::command_task::CommandSystem;
use crate::error::{EXIT_INCOMPATIBLE_DATABASE, EXIT_OWNED_STATE_HOME, EXIT_STARTUP_FAILURE};
use crate::identity;
use crate::lock::{self, LockError, LockFileStatus, StateHomeLock};
use crate::logging::{self, COMPONENT};
use crate::owner::{self, OwnerRuntimeRecord};
use crate::runtime::RuntimeState;
use crate::state_home;

const DEFAULT_BIND_HOST: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
const DEFAULT_PORT: u16 = 0;
const LOCK_CHECK_INTERVAL: Duration = Duration::from_millis(100);
const UNKNOWN_IDENTITY: &str = "unknown";
const STOP_LINE_THREAD_NAME: &str = "stop-line";
const MIGRATION_PROGRESS_INTERVAL: Duration = Duration::from_secs(30);

struct ServerConfig {
    home_path: PathBuf,
    bind_host: IpAddr,
    port: u16,
    emit_readiness: bool,
}

impl ServerConfig {
    fn from_input(input: LaunchInput) -> (Self, RuntimeState) {
        match input {
            LaunchInput::Message(LaunchMessage {
                home_path,
                bind_host,
                port,
                startup_secret,
                ..
            }) => (
                Self {
                    home_path,
                    bind_host,
                    port,
                    emit_readiness: true,
                },
                RuntimeState::new(startup_secret),
            ),
            LaunchInput::Missing => (
                Self {
                    home_path: state_home::default_state_home(),
                    bind_host: DEFAULT_BIND_HOST,
                    port: DEFAULT_PORT,
                    emit_readiness: false,
                },
                RuntimeState::without_startup_secret(),
            ),
        }
    }
}

pub fn run() -> ExitCode {
    if logging::init().is_err() {
        return ExitCode::from(EXIT_STARTUP_FAILURE);
    }
    let input = match read_launch_message(std::io::stdin().lock()) {
        Ok(input) => input,
        Err(error) => return fail_startup(UNKNOWN_IDENTITY, error.tag(), error.message()),
    };
    let (config, runtime_state) = ServerConfig::from_input(input);
    log_launch_input(&config);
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

fn log_launch_input(config: &ServerConfig) {
    if config.emit_readiness {
        logging::info_event(
            UNKNOWN_IDENTITY,
            "launch_received",
            "local launch message accepted",
        );
    } else {
        logging::warn_event(
            UNKNOWN_IDENTITY,
            "launch_missing",
            "local launch stream missing, using defaults without readiness report",
        );
    }
}

fn fail_startup(identity: &str, tag: &'static str, message: &str) -> ExitCode {
    logging::error_event(identity, "startup_failed", tag, message);
    ExitCode::from(EXIT_STARTUP_FAILURE)
}

fn refuse_owned(state_home: &Path) -> ExitCode {
    let owner = owner::read_owner_runtime_record(state_home).ok().flatten();
    let message = owned_home_message(owner.as_ref());
    match owner.as_ref() {
        Some(record) => {
            let version = match &record.server_version {
                Some(text) => text.as_str(),
                None => "",
            };
            let service_manager = record.service_manager == Some(true);
            tracing::error!(
                component = COMPONENT,
                event = "startup_failed",
                environment_identity = UNKNOWN_IDENTITY,
                error_tag = "owned-state-home",
                owner_process_id = record.process_id,
                owner_port = u64::from(record.port),
                owner_server_version = version,
                owner_service_manager = service_manager,
                message = message.as_str()
            );
        }
        None => {
            tracing::error!(
                component = COMPONENT,
                event = "startup_failed",
                environment_identity = UNKNOWN_IDENTITY,
                error_tag = "owned-state-home",
                message = message.as_str()
            );
        }
    }
    ExitCode::from(EXIT_OWNED_STATE_HOME)
}

fn owned_home_message(record: Option<&OwnerRuntimeRecord>) -> String {
    let Some(record) = record else {
        return "state home is owned by another server".to_string();
    };
    let mut parts = vec![
        format!("process {}", record.process_id),
        format!("port {}", record.port),
    ];
    if let Some(version) = &record.server_version {
        parts.push(format!("version {version}"));
    }
    if record.service_manager == Some(true) {
        parts.push("service manager".to_string());
    }
    format!("state home is owned by {}", parts.join(", "))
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
    let (mut command_system, migration_head) =
        match open_state(&config.home_path, &identity, config.emit_readiness).await {
            Ok(pair) => pair,
            Err(code) => return code,
        };
    if let Err(code) = send_readiness(&config, &identity) {
        command_system.shutdown().await;
        cleanup_owner_record(&config.home_path, &identity);
        return code;
    }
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
        listener,
        command_system,
        runtime_state,
    )
    .await
}

async fn open_state(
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

async fn bind_listener(
    config: &ServerConfig,
    identity: &str,
) -> Result<(TcpListener, u16), ExitCode> {
    let address = SocketAddr::new(config.bind_host, config.port);
    let listener = match TcpListener::bind(address).await {
        Ok(listener) => listener,
        Err(_) => {
            return Err(fail_startup(
                identity,
                "listener-bind-failed",
                "could not bind the server listener",
            ));
        }
    };
    let bound_port = match listener.local_addr() {
        Ok(address) => address.port(),
        Err(_) => {
            return Err(fail_startup(
                identity,
                "listener-address-failed",
                "could not read the bound listener address",
            ));
        }
    };
    Ok((listener, bound_port))
}

fn write_runtime_record(home_path: &Path, identity: &str, port: u16) -> Result<(), ExitCode> {
    let record = match OwnerRuntimeRecord::current(std::process::id(), port) {
        Ok(record) => record,
        Err(error) => return Err(fail_startup(identity, error.tag(), error.message())),
    };
    match owner::write_owner_runtime_record(home_path, &record) {
        Ok(()) => Ok(()),
        Err(error) => Err(fail_startup(identity, error.tag(), error.message())),
    }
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

fn write_migration_progress(identity: &str) -> bool {
    let report = MigrationProgressReport::migrating(crate::PROTOCOL_VERSION);
    let stdout = std::io::stdout();
    match write_migration_progress_report(stdout.lock(), &report) {
        Ok(()) => true,
        Err(error) => {
            logging::error_event(
                identity,
                "migration_progress_failed",
                error.tag(),
                error.message(),
            );
            false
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

fn send_readiness(config: &ServerConfig, identity: &str) -> Result<(), ExitCode> {
    if !config.emit_readiness {
        return Ok(());
    }
    let report = ReadinessReport::ready(crate::PROTOCOL_VERSION);
    let stdout = std::io::stdout();
    if let Err(error) = write_readiness_report(stdout.lock(), &report) {
        return Err(fail_startup(identity, error.tag(), error.message()));
    }
    Ok(())
}

fn cleanup_owner_record(home_path: &Path, identity: &str) {
    if let Err(error) = owner::remove_owner_runtime_record(home_path) {
        logging::error_event(identity, "cleanup_failed", error.tag(), error.message());
    }
}

async fn wait_for_stop(
    home_path: PathBuf,
    state_lock: StateHomeLock,
    identity: String,
    listener: TcpListener,
    mut command_system: CommandSystem,
    _runtime_state: RuntimeState,
) -> ExitCode {
    // HTTP serving lands in build step 2. This step holds the bound listener open.
    let _listener = listener;
    let mut interval = tokio::time::interval(LOCK_CHECK_INTERVAL);
    let mut shutdown = Box::pin(tokio::signal::ctrl_c());
    let mut stop_watch = StopLineWatch::new(&identity);
    let mut stop_watch_open = stop_watch.is_open();
    let mut lock_warned = false;
    loop {
        tokio::select! {
            signal = shutdown.as_mut() => {
                command_system.shutdown().await;
                return finish_after_signal(signal, home_path.as_path(), &identity);
            }
            event = stop_watch.receive(), if stop_watch_open => {
                stop_watch_open = false;
                if handle_stop_line(event, &identity) {
                    command_system.shutdown().await;
                    return finish_clean(home_path.as_path(), &identity);
                }
            }
            _ = interval.tick() => {
                if !lock_warned && state_lock.check_lock_file() != LockFileStatus::Held {
                    lock_warned = true;
                    logging::error_event(
                        &identity,
                        "lock_file_changed",
                        "lock-file-changed",
                        "state home lock file changed; another server may share the state home",
                    );
                }
            }
        }
    }
}

struct StopLineWatch {
    receiver: Option<tokio::sync::mpsc::UnboundedReceiver<Result<StopInput, StopError>>>,
}

enum StopLineEvent {
    Stop,
    EndOfFile,
    Error(StopError),
    WatcherEnded,
}

impl StopLineWatch {
    fn new(identity: &str) -> Self {
        let (sender, receiver) = tokio::sync::mpsc::unbounded_channel();
        let spawned = std::thread::Builder::new()
            .name(STOP_LINE_THREAD_NAME.to_string())
            .spawn(move || {
                let stdin = std::io::stdin();
                let mut reader = stdin.lock();
                let result = read_stop_request(&mut reader);
                if sender.send(result).is_err() {
                    // The server may already exit on a signal, so a closed receiver is fine.
                }
            });
        match spawned {
            Ok(_) => Self {
                receiver: Some(receiver),
            },
            Err(_) => {
                logging::error_event(
                    identity,
                    "stop_line_watcher_failed",
                    "thread-spawn-failed",
                    "could not start the stop line watcher",
                );
                Self { receiver: None }
            }
        }
    }

    fn is_open(&self) -> bool {
        self.receiver.is_some()
    }

    async fn receive(&mut self) -> StopLineEvent {
        let Some(receiver) = self.receiver.as_mut() else {
            return std::future::pending().await;
        };
        match receiver.recv().await {
            Some(Ok(StopInput::Stop)) => StopLineEvent::Stop,
            Some(Ok(StopInput::EndOfFile)) => StopLineEvent::EndOfFile,
            Some(Err(error)) => StopLineEvent::Error(error),
            None => StopLineEvent::WatcherEnded,
        }
    }
}

fn handle_stop_line(event: StopLineEvent, identity: &str) -> bool {
    match event {
        StopLineEvent::Stop => true,
        StopLineEvent::EndOfFile => {
            tracing::debug!(
                component = logging::COMPONENT,
                event = "stop_stream_closed",
                environment_identity = identity,
                message = "private launch stream closed without a stop request"
            );
            false
        }
        StopLineEvent::Error(error) => {
            logging::error_event(identity, "stop_line_failed", error.tag(), error.message());
            false
        }
        StopLineEvent::WatcherEnded => {
            logging::error_event(
                identity,
                "stop_line_watcher_failed",
                "stop-watcher-ended",
                "stop line watcher ended without a stop request",
            );
            false
        }
    }
}

fn finish_after_signal(signal: std::io::Result<()>, home_path: &Path, identity: &str) -> ExitCode {
    match signal {
        Ok(()) => finish_clean(home_path, identity),
        Err(_) => {
            logging::error_event(
                identity,
                "shutdown_signal_failed",
                "signal-listener-failed",
                "could not listen for a stop signal",
            );
            cleanup_owner_record(home_path, identity);
            ExitCode::from(EXIT_STARTUP_FAILURE)
        }
    }
}

fn finish_clean(home_path: &Path, identity: &str) -> ExitCode {
    match owner::remove_owner_runtime_record(home_path) {
        Ok(()) => {
            logging::info_event(identity, "server_stopped", "server stopped");
            ExitCode::SUCCESS
        }
        Err(error) => {
            logging::error_event(identity, "shutdown_failed", error.tag(), error.message());
            ExitCode::from(EXIT_STARTUP_FAILURE)
        }
    }
}
