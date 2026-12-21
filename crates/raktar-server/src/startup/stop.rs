use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use raktar_launch::{StopError, StopInput, read_stop_request};
use tokio::net::TcpListener;

use crate::command_task::CommandSystem;
use crate::error::EXIT_STARTUP_FAILURE;
use crate::lock::{LockFileStatus, StateHomeLock};
use crate::logging::{self, COMPONENT};
use crate::owner;
use crate::runtime::RuntimeState;

use super::listener::cleanup_owner_record;

const LOCK_CHECK_INTERVAL: Duration = Duration::from_millis(100);
const STOP_LINE_THREAD_NAME: &str = "stop-line";

pub(super) async fn wait_for_stop(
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
                component = COMPONENT,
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
