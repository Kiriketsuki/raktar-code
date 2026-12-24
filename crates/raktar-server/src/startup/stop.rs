use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use raktar_host::{HostForceHandle, HostReply};
use raktar_launch::{StopError, StopInput, read_stop_request};

use crate::command_task::CommandSystem;
use crate::error::{EXIT_FORCED_STOP, EXIT_STARTUP_FAILURE};
use crate::http::HttpServer;
use crate::lock::{LockFileStatus, StateHomeLock};
use crate::logging::{self, COMPONENT};
use crate::owner;

use super::config::StartKind;
use super::listener::cleanup_owner_record;

const LOCK_CHECK_INTERVAL: Duration = Duration::from_millis(100);
const STOP_LINE_THREAD_NAME: &str = "stop-line";
/// Spec 01 B50: limit for the orderly stop after the desktop app ends without a stop.
const STOP_FORCE_AFTER: Duration = Duration::from_secs(5);
/// Build choice of Raktar Code: wait for the forced agent end before the server exits.
const FORCE_END_WAIT: Duration = Duration::from_millis(500);

pub(super) async fn wait_for_stop(
    home_path: PathBuf,
    state_lock: StateHomeLock,
    identity: String,
    mut command_system: CommandSystem,
    mut http_server: HttpServer,
    launch: StartKind,
) -> ExitCode {
    let mut interval = tokio::time::interval(LOCK_CHECK_INTERVAL);
    let mut shutdown = Box::pin(tokio::signal::ctrl_c());
    let mut stop_watch = StopLineWatch::new(&identity);
    let mut stop_watch_open = stop_watch.is_open();
    let mut lock_warned = false;
    loop {
        tokio::select! {
            signal = shutdown.as_mut() => {
                return stop_after_signal(
                    signal,
                    home_path.as_path(),
                    &identity,
                    launch,
                    &mut command_system,
                    &mut http_server,
                )
                .await;
            }
            event = stop_watch.receive(), if stop_watch_open => {
                stop_watch_open = false;
                let trigger = handle_stop_line(event, launch, &identity);
                if trigger != StopTrigger::Ignore {
                    return stop_after_trigger(
                        home_path,
                        identity,
                        launch,
                        trigger,
                        command_system,
                        http_server,
                    )
                    .await;
                }
            }
            _ = interval.tick() => {
                lock_warned = check_lock_file(&state_lock, &identity, lock_warned);
            }
        }
    }
}

fn check_lock_file(state_lock: &StateHomeLock, identity: &str, lock_warned: bool) -> bool {
    if lock_warned || state_lock.check_lock_file() == LockFileStatus::Held {
        return lock_warned;
    }
    logging::error_event(
        identity,
        "lock_file_changed",
        "lock-file-changed",
        "state home lock file changed; another server may share the state home",
    );
    true
}

struct StopLineWatch {
    receiver: Option<tokio::sync::mpsc::UnboundedReceiver<Result<StopInput, StopError>>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StopLineEvent {
    Stop,
    EndOfFile,
    Error(StopError),
    WatcherEnded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StopTrigger {
    Stop,
    AppEnded,
    Ignore,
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

fn handle_stop_line(event: StopLineEvent, launch: StartKind, identity: &str) -> StopTrigger {
    match event {
        StopLineEvent::EndOfFile => {
            tracing::debug!(
                component = COMPONENT,
                event = "stop_stream_closed",
                environment_identity = identity,
                message = "private launch stream closed without a stop request"
            );
        }
        StopLineEvent::Error(error) => {
            logging::error_event(identity, "stop_line_failed", error.tag(), error.message());
        }
        StopLineEvent::WatcherEnded => {
            logging::error_event(
                identity,
                "stop_line_watcher_failed",
                "stop-watcher-ended",
                "stop line watcher ended without a stop request",
            );
        }
        StopLineEvent::Stop => {}
    }
    stream_event_trigger(launch, event)
}

fn stream_event_trigger(launch: StartKind, event: StopLineEvent) -> StopTrigger {
    match event {
        StopLineEvent::Stop => StopTrigger::Stop,
        StopLineEvent::EndOfFile | StopLineEvent::Error(_) if launch == StartKind::AppLaunched => {
            StopTrigger::AppEnded
        }
        StopLineEvent::EndOfFile | StopLineEvent::Error(_) | StopLineEvent::WatcherEnded => {
            StopTrigger::Ignore
        }
    }
}

async fn stop_after_trigger(
    home_path: PathBuf,
    identity: String,
    launch: StartKind,
    trigger: StopTrigger,
    mut command_system: CommandSystem,
    mut http_server: HttpServer,
) -> ExitCode {
    if trigger == StopTrigger::AppEnded {
        tracing::info!(
            component = COMPONENT,
            event = "app_stream_ended",
            environment_identity = identity.as_str(),
            message = "the desktop app stream ended; stopping the server"
        );
    }
    // Spec 01 B33 and B34 let the desktop shell own the wait on a stop request.
    // Spec 01 B50 enforces the server limit when the desktop app ends without a stop.
    let use_limit = enforces_stop_limit(launch, trigger);
    let force_hosts = capture_force_hosts(use_limit, &command_system);
    let finished = run_stop_work(
        use_limit,
        STOP_FORCE_AFTER,
        stop_in_order(&mut http_server, &mut command_system),
    )
    .await;
    if finished {
        return finish_clean(home_path.as_path(), &identity);
    }
    force_end_agents(force_hosts, &identity).await;
    finish_forced(home_path.as_path(), &identity)
}

async fn stop_after_signal(
    signal: std::io::Result<()>,
    home_path: &Path,
    identity: &str,
    launch: StartKind,
    command_system: &mut CommandSystem,
    http_server: &mut HttpServer,
) -> ExitCode {
    let use_limit = launch == StartKind::AppLaunched;
    let force_hosts = capture_force_hosts(use_limit, command_system);
    let finished = run_stop_work(
        use_limit,
        STOP_FORCE_AFTER,
        stop_in_order(http_server, command_system),
    )
    .await;
    if !finished {
        force_end_agents(force_hosts, identity).await;
        finish_forced(home_path, identity);
    }
    finish_after_signal(signal, home_path, identity)
}

fn enforces_stop_limit(launch: StartKind, trigger: StopTrigger) -> bool {
    launch == StartKind::AppLaunched && trigger == StopTrigger::AppEnded
}

fn capture_force_hosts(use_limit: bool, command_system: &CommandSystem) -> Vec<HostForceHandle> {
    if use_limit {
        command_system.agent_hosts()
    } else {
        Vec::new()
    }
}

async fn run_stop_work<F>(use_limit: bool, limit: Duration, work: F) -> bool
where
    F: std::future::Future<Output = ()>,
{
    if use_limit {
        tokio::time::timeout(limit, work).await.is_ok()
    } else {
        work.await;
        true
    }
}

async fn stop_in_order(http_server: &mut HttpServer, command_system: &mut CommandSystem) {
    http_server.shutdown().await;
    command_system.shutdown().await;
}

async fn force_end_agents(hosts: Vec<HostForceHandle>, identity: &str) {
    let mut tasks = Vec::with_capacity(hosts.len());
    for host in hosts {
        tasks.push(tokio::spawn(async move { host.force_end_all().await }));
    }
    let collect = async {
        for task in tasks {
            match task.await {
                Ok(HostReply::Error { error }) => logging::error_event(
                    identity,
                    "agent_force_end_failed",
                    error.tag().as_str(),
                    error.message(),
                ),
                Ok(_) => {}
                Err(_) => logging::error_event(
                    identity,
                    "agent_force_end_failed",
                    "force-end-task-failed",
                    "agent process force end task failed",
                ),
            }
        }
    };
    if tokio::time::timeout(FORCE_END_WAIT, collect).await.is_err() {
        logging::error_event(
            identity,
            "agent_force_end_timeout",
            "force-end-timeout",
            "agent process force end reached its time limit",
        );
    }
}

fn finish_forced(home_path: &Path, identity: &str) -> ! {
    logging::error_event(
        identity,
        "server_stop_forced",
        "stop-timeout",
        "the server stopped by force after the stop limit",
    );
    if let Err(error) = owner::remove_owner_runtime_record(home_path) {
        logging::error_event(identity, "shutdown_failed", error.tag(), error.message());
    }
    std::process::exit(i32::from(EXIT_FORCED_STOP));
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

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{
        StartKind, StopLineEvent, StopTrigger, enforces_stop_limit, run_stop_work,
        stream_event_trigger,
    };
    use raktar_launch::StopError;

    const YIELD_TICKS: usize = 8;

    #[test]
    fn app_launched_stream_end_and_read_error_stop_the_server() {
        for event in [
            StopLineEvent::EndOfFile,
            StopLineEvent::Error(StopError::ReadFailed),
        ] {
            assert_eq!(
                stream_event_trigger(StartKind::AppLaunched, event),
                StopTrigger::AppEnded
            );
        }
        assert_eq!(
            stream_event_trigger(StartKind::AppLaunched, StopLineEvent::Stop),
            StopTrigger::Stop
        );
        assert_eq!(
            stream_event_trigger(StartKind::AppLaunched, StopLineEvent::WatcherEnded),
            StopTrigger::Ignore
        );
    }

    #[test]
    fn manual_start_stream_end_and_read_error_keep_the_server_running() {
        let events = [
            StopLineEvent::EndOfFile,
            StopLineEvent::Error(StopError::ReadFailed),
            StopLineEvent::Error(StopError::TooLarge),
            StopLineEvent::WatcherEnded,
        ];
        for event in events {
            assert_eq!(
                stream_event_trigger(StartKind::Manual, event),
                StopTrigger::Ignore
            );
        }
        assert_eq!(
            stream_event_trigger(StartKind::Manual, StopLineEvent::Stop),
            StopTrigger::Stop
        );
    }

    #[tokio::test]
    async fn b33_orderly_stop_waits_past_b50_limit_without_forcing_exit() {
        assert!(!enforces_stop_limit(
            StartKind::AppLaunched,
            StopTrigger::Stop
        ));
        assert!(!enforces_stop_limit(StartKind::Manual, StopTrigger::Stop));
        let (release_tx, release_rx) = tokio::sync::oneshot::channel::<()>();
        let use_limit = enforces_stop_limit(StartKind::AppLaunched, StopTrigger::Stop);
        let task = tokio::spawn(run_stop_work(use_limit, Duration::ZERO, async move {
            let _ = release_rx.await;
        }));
        for _ in 0..YIELD_TICKS {
            tokio::task::yield_now().await;
        }
        assert!(!task.is_finished());
        release_tx.send(()).expect("release orderly stop gate");
        let finished = task.await.expect("orderly stop task joins");
        assert!(finished);
    }

    #[tokio::test]
    async fn b50_app_end_forces_stop_after_limit() {
        assert!(enforces_stop_limit(
            StartKind::AppLaunched,
            StopTrigger::AppEnded
        ));
        assert!(!enforces_stop_limit(
            StartKind::Manual,
            StopTrigger::AppEnded
        ));
        let (_hold_tx, hold_rx) = tokio::sync::oneshot::channel::<()>();
        let use_limit = enforces_stop_limit(StartKind::AppLaunched, StopTrigger::AppEnded);
        let finished = run_stop_work(use_limit, Duration::ZERO, async move {
            let _ = hold_rx.await;
        })
        .await;
        assert!(!finished);
    }
}
