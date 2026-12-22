//! Client connection handle with its own Tokio runtime on one thread.

mod attempt;
mod driver;

use std::fmt;
use std::sync::atomic::AtomicU64;
use std::sync::mpsc::{Receiver, Sender};

use raktar_wire::SessionToken;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::sync::watch;
use tokio::task::JoinHandle;

use crate::commands::{CommandRequest, ConnectionSignal};
use crate::error::ClientError;
use crate::http::HttpClient;
use crate::socket::Socket;
use crate::streams::SubscriptionEntry;
use crate::supervisor::{ConnectionUpdate, KeepAliveTiming, Supervisor};

use attempt::{AttemptResult, KeptIdentity};

pub use attempt::{
    ATTEMPT_TIME_LIMIT, FIRST_LIVE_TIME_LIMIT, SESSION_START_RETRY_DELAY, StartupTokenSource,
};

const CLIENT_THREAD_NAME: &str = "raktar-client";
const THREAD_STOPPED_MESSAGE: &str = "the client thread stopped";

/// Values needed to open the local connection.
pub struct ConnectionConfig {
    pub base_url: String,
    pub startup_token_source: StartupTokenSource,
    pub keep_alive: KeepAliveTiming,
    pub expected_environment_identity: Option<String>,
}

impl fmt::Debug for ConnectionConfig {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ConnectionConfig")
            .field("base_url", &self.base_url)
            .field("startup_token_source", &"<supplied>")
            .field("keep_alive", &self.keep_alive)
            .field(
                "expected_environment_identity",
                &self.expected_environment_identity,
            )
            .finish()
    }
}

/// Handle that controls the background client connection.
pub struct ConnectionClient {
    pub(crate) controls: UnboundedSender<ClientControl>,
    pub(crate) next_subscription: AtomicU64,
    join: Option<std::thread::JoinHandle<()>>,
}

pub(crate) enum ClientControl {
    Retry,
    Shutdown,
    ServerReady(bool),
    ServerAddress { base_url: String, http: HttpClient },
    ServerReadyAt { base_url: String, http: HttpClient },
    Command(CommandRequest),
    Subscribe(SubscriptionEntry),
    Unsubscribe { id: String },
}

struct ConnectionLoop {
    base_url: String,
    startup_token_source: attempt::SharedTokenSource,
    kept_identity: KeptIdentity,
    http: HttpClient,
    updates: Sender<ConnectionUpdate>,
    controls: UnboundedReceiver<ClientControl>,
    supervisor: Supervisor,
    last_update: Option<ConnectionUpdate>,
    session: Option<SessionToken>,
    socket: Option<Socket>,
    attempt: Option<JoinHandle<AttemptResult>>,
    timing: KeepAliveTiming,
    subscriptions: Vec<SubscriptionEntry>,
    signal: watch::Sender<ConnectionSignal>,
    alive: bool,
    server_ready: bool,
}

impl ConnectionClient {
    /// Start the client connection on one background thread.
    pub fn start(
        config: ConnectionConfig,
    ) -> Result<(Self, Receiver<ConnectionUpdate>), ClientError> {
        let http = HttpClient::new(&config.base_url)?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| ClientError::runtime("could not start the client runtime"))?;
        let (control_tx, control_rx) = unbounded_channel();
        let (update_tx, update_rx) = std::sync::mpsc::channel();
        let (signal_tx, _signal_rx) = watch::channel(ConnectionSignal::initial());
        let join = std::thread::Builder::new()
            .name(CLIENT_THREAD_NAME.to_string())
            .spawn(move || {
                let connection =
                    ConnectionLoop::new(config, http, update_tx, control_rx, signal_tx);
                runtime.block_on(connection.run());
            })
            .map_err(|_| ClientError::runtime("could not start the client thread"))?;
        Ok((
            Self {
                controls: control_tx,
                next_subscription: AtomicU64::new(0),
                join: Some(join),
            },
            update_rx,
        ))
    }

    /// Ask the connection to retry now. Delay resets.
    pub fn retry(&self) -> Result<(), ClientError> {
        self.controls
            .send(ClientControl::Retry)
            .map_err(|_| ClientError::runtime(THREAD_STOPPED_MESSAGE))
    }

    /// Turn server readiness off. Use set_server_ready_at for a ready report.
    pub fn set_server_ready(&self, ready: bool) -> Result<(), ClientError> {
        if ready {
            return Ok(());
        }
        self.controls
            .send(ClientControl::ServerReady(false))
            .map_err(|_| ClientError::runtime(THREAD_STOPPED_MESSAGE))
    }

    /// Set the current address of the local server.
    pub fn set_server_address(&self, base_url: &str) -> Result<(), ClientError> {
        let http = HttpClient::new(base_url)?;
        self.controls
            .send(ClientControl::ServerAddress {
                base_url: base_url.to_string(),
                http,
            })
            .map_err(|_| ClientError::runtime(THREAD_STOPPED_MESSAGE))
    }

    /// Set the server ready with the address of its readiness report.
    pub fn set_server_ready_at(&self, base_url: &str) -> Result<(), ClientError> {
        let http = HttpClient::new(base_url)?;
        self.controls
            .send(ClientControl::ServerReadyAt {
                base_url: base_url.to_string(),
                http,
            })
            .map_err(|_| ClientError::runtime(THREAD_STOPPED_MESSAGE))
    }

    /// Stop the background thread and wait for it to exit.
    pub fn shutdown(mut self) -> Result<(), ClientError> {
        let sent = self.controls.send(ClientControl::Shutdown);
        if let Some(join) = self.join.take() {
            join.join()
                .map_err(|_| ClientError::runtime(THREAD_STOPPED_MESSAGE))?;
        }
        sent.map_err(|_| ClientError::runtime(THREAD_STOPPED_MESSAGE))
    }
}

#[cfg(test)]
#[path = "../connection_tests.rs"]
mod tests;
