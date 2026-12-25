//! Shared HTTP server state and serving task.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex as StdMutex};

use tokio::net::TcpListener;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

use crate::command_task::CommandHandle;
use crate::logging::COMPONENT;
use crate::provider_ready::ReadyCheckHandle;
use crate::runtime::RuntimeState;
use crate::timestamp::Clock;

use super::check_in_flight::InFlightCheckRequests;
#[cfg(feature = "test-support")]
use super::file_content::FileContentHook;
use super::routes;
use super::session::{SessionHandle, SessionRegistry};
use super::socket::SocketTiming;

/// Shared state for the HTTP routes of one server process.
#[derive(Clone)]
pub struct HttpState {
    pub(super) home_path: Arc<PathBuf>,
    pub(super) environment_identity: Arc<str>,
    pub(super) runtime: Arc<RuntimeState>,
    pub(super) clock: Arc<dyn Clock>,
    pub(super) ready: Arc<AtomicBool>,
    pub(super) sessions: Arc<SessionHandle>,
    pub(super) commands: Arc<StdMutex<Option<CommandHandle>>>,
    pub(super) ready_check: Arc<StdMutex<Option<ReadyCheckHandle>>>,
    pub(super) check_in_flight: InFlightCheckRequests,
    host: Arc<StdMutex<Option<HostRuntime>>>,
    pub(super) socket_timing: SocketTiming,
    #[cfg(feature = "test-support")]
    file_content_hook: Option<FileContentHook>,
}

struct HostRuntime {
    handle: raktar_host::HostHandle,
    join: JoinHandle<()>,
}

impl HttpState {
    pub fn new(
        home_path: PathBuf,
        environment_identity: String,
        runtime: RuntimeState,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            home_path: Arc::new(home_path),
            environment_identity: Arc::from(environment_identity),
            runtime: Arc::new(runtime),
            clock,
            ready: Arc::new(AtomicBool::new(false)),
            sessions: Arc::new(SessionHandle::new(SessionRegistry::default())),
            commands: Arc::new(StdMutex::new(None)),
            ready_check: Arc::new(StdMutex::new(None)),
            check_in_flight: InFlightCheckRequests::default(),
            host: Arc::new(StdMutex::new(None)),
            socket_timing: SocketTiming::default(),
            #[cfg(feature = "test-support")]
            file_content_hook: None,
        }
    }

    pub(super) fn host_handle(&self) -> raktar_host::HostHandle {
        let mut guard = match self.host.lock() {
            Ok(guard) => guard,
            Err(poisoned) => {
                tracing::debug!(
                    component = COMPONENT,
                    event = "http_host_lock_poisoned",
                    message = "host handle lock is poisoned"
                );
                poisoned.into_inner()
            }
        };
        if let Some(runtime) = guard.as_ref() {
            return runtime.handle.clone();
        }
        let raktar_host::HostTask {
            handle,
            force: _force,
            events,
            join,
        } = raktar_host::spawn_host(raktar_host::HostConfig::default());
        drop(events);
        *guard = Some(HostRuntime {
            handle: handle.clone(),
            join,
        });
        handle
    }

    pub(super) async fn shutdown_host(&self) {
        let runtime = match self.host.lock() {
            Ok(mut guard) => guard.take(),
            Err(poisoned) => poisoned.into_inner().take(),
        };
        if let Some(HostRuntime { handle, join }) = runtime {
            drop(handle);
            if let Err(error) = join.await {
                let tag = if error.is_cancelled() {
                    "join-cancelled"
                } else {
                    "join-panic"
                };
                tracing::debug!(
                    component = COMPONENT,
                    event = "http_host_task_join_failed",
                    error_tag = tag,
                    message = "host task did not exit cleanly"
                );
            }
        }
    }

    #[cfg(feature = "test-support")]
    pub fn with_socket_timing(
        mut self,
        keep_alive: std::time::Duration,
        finish_limit: std::time::Duration,
    ) -> Self {
        self.socket_timing = SocketTiming {
            keep_alive,
            finish_limit,
        };
        self
    }

    #[cfg(feature = "test-support")]
    pub fn with_file_content_hook(mut self, hook: FileContentHook) -> Self {
        self.file_content_hook = Some(hook);
        self
    }

    #[cfg(feature = "test-support")]
    pub(super) fn file_content_hook(&self) -> Option<FileContentHook> {
        self.file_content_hook.clone()
    }

    /// Open the routes once startup and migrations have finished.
    pub fn mark_ready(&self, commands: CommandHandle) {
        match self.commands.lock() {
            Ok(mut guard) => *guard = Some(commands),
            Err(_) => {
                self.log_error(
                    "http_state_lock_failed",
                    "state-lock-poisoned",
                    "command handle lock is poisoned",
                );
                return;
            }
        }
        self.ready.store(true, Ordering::Release);
    }

    pub fn is_ready(&self) -> bool {
        self.ready.load(Ordering::Acquire)
    }

    pub fn set_ready_check(&self, handle: ReadyCheckHandle) {
        match self.ready_check.lock() {
            Ok(mut guard) => *guard = Some(handle),
            Err(_) => self.log_error(
                "http_state_lock_failed",
                "state-lock-poisoned",
                "ready check handle lock is poisoned",
            ),
        }
    }

    pub(super) fn command_handle(&self) -> Option<CommandHandle> {
        self.commands.lock().ok().and_then(|guard| guard.clone())
    }

    pub(super) fn ready_check_handle(&self) -> Option<ReadyCheckHandle> {
        self.ready_check.lock().ok().and_then(|guard| guard.clone())
    }

    fn log_error(&self, event: &'static str, error_tag: &'static str, message: &str) {
        tracing::error!(
            component = COMPONENT,
            event = event,
            environment_identity = self.environment_identity.as_ref(),
            error_tag = error_tag,
            message = message
        );
    }

    fn log_command_error(
        &self,
        event: &'static str,
        error_tag: &'static str,
        command_id: &str,
        message: &str,
    ) {
        tracing::error!(
            component = COMPONENT,
            event = event,
            environment_identity = self.environment_identity.as_ref(),
            error_tag = error_tag,
            command_id = command_id,
            message = message
        );
    }

    pub(super) fn failed(
        &self,
        error_tag: &'static str,
        id: Option<String>,
        name: &str,
    ) -> axum::response::Response {
        self.log_error(error_tag, error_tag, "the request could not be completed");
        super::respond::internal_error_response(id, name)
    }

    pub(super) fn command_failed(
        &self,
        error_tag: &'static str,
        command_id: &str,
        id: Option<String>,
        name: &str,
    ) -> axum::response::Response {
        self.log_command_error(
            "command_failed",
            error_tag,
            command_id,
            "command could not be completed",
        );
        super::respond::internal_error_response(id, name)
    }

    #[cfg(feature = "test-support")]
    pub async fn install_test_session(&self, token: &str, scopes: &[&str], expires_at: i64) {
        self.sessions
            .install_session(
                token.to_string(),
                scopes.iter().map(|scope| (*scope).to_string()).collect(),
                expires_at,
            )
            .await;
    }

    #[cfg(feature = "test-support")]
    pub async fn live_socket_binding_count(&self) -> usize {
        self.sessions.live_binding_count().await
    }

    #[cfg(feature = "test-support")]
    pub fn in_flight_check_waiter_count(&self, command_id: &str) -> usize {
        self.check_in_flight.waiter_count(command_id)
    }
}

/// Running HTTP server task with graceful shutdown.
pub struct HttpServer {
    shutdown: Option<oneshot::Sender<()>>,
    join: Option<JoinHandle<()>>,
    environment_identity: String,
    state: HttpState,
}

impl HttpServer {
    pub fn spawn(listener: TcpListener, state: HttpState) -> Self {
        let environment_identity = state.environment_identity.to_string();
        let task_identity = environment_identity.clone();
        let signal_identity = environment_identity.clone();
        let server_state = state.clone();
        let router = routes::router(state);
        let (shutdown, shutdown_rx) = oneshot::channel();
        let join = tokio::spawn(async move {
            let server = axum::serve(listener, router).with_graceful_shutdown(async move {
                if shutdown_rx.await.is_err() {
                    tracing::debug!(
                        component = COMPONENT,
                        event = "http_shutdown_signal_dropped",
                        environment_identity = signal_identity.as_str(),
                        message = "shutdown signal dropped"
                    );
                }
            });
            if server.await.is_err() {
                tracing::error!(
                    component = COMPONENT,
                    event = "http_serve_failed",
                    environment_identity = task_identity.as_str(),
                    error_tag = "http-serve-failed",
                    message = "HTTP server stopped with an error"
                );
            }
        });
        Self {
            shutdown: Some(shutdown),
            join: Some(join),
            environment_identity,
            state: server_state,
        }
    }

    pub async fn shutdown(&mut self) {
        if let Some(sender) = self.shutdown.take()
            && sender.send(()).is_err()
        {
            tracing::debug!(
                component = COMPONENT,
                event = "http_shutdown_receiver_gone",
                environment_identity = self.environment_identity.as_str(),
                message = "HTTP server task already stopped"
            );
        }
        if let Some(join) = self.join.take()
            && join.await.is_err()
        {
            tracing::warn!(
                component = COMPONENT,
                event = "http_task_join_failed",
                environment_identity = self.environment_identity.as_str(),
                message = "HTTP server task did not exit cleanly"
            );
        }
        self.state.shutdown_host().await;
    }
}
