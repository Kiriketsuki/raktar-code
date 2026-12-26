//! Client connection handle with its own Tokio runtime on one thread.

mod attempt;
mod driver;

use std::fmt;
use std::sync::atomic::AtomicU64;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};

use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::sync::watch;
use tokio::task::JoinHandle;

use crate::catalog_view::ProfileStamp;
use crate::commands::{CommandRequest, ConnectionSignal, SessionTarget};
use crate::error::ClientError;
use crate::http::HttpClient;
use crate::identity_client::IdentityClient;
use crate::read_call::ReadRequest;
use crate::socket::Socket;
use crate::streams::SubscriptionEntry;
use crate::supervisor::{ConnectionUpdate, KeepAliveTiming, Supervisor};

use attempt::{AttemptResult, KeptIdentity};

pub use attempt::{
    ATTEMPT_TIME_LIMIT, AttemptTiming, FIRST_LIVE_TIME_LIMIT, SESSION_START_RETRY_DELAY,
    StartupTokenSource,
};

const CLIENT_THREAD_NAME: &str = "raktar-client";
const THREAD_STOPPED_MESSAGE: &str = "the client thread stopped";

pub(super) type ProfileStampState = (u64, Option<ProfileStamp>);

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
    address_state: Mutex<(String, u64)>,
    profile_stamp: watch::Receiver<ProfileStampState>,
    join: Option<std::thread::JoinHandle<()>>,
}

pub(crate) enum ClientControl {
    Retry,
    Shutdown,
    ServerNotReady,
    ServerAddress {
        base_url: String,
        http: HttpClient,
        address_generation: u64,
    },
    ServerReadyAt {
        base_url: String,
        http: HttpClient,
        address_generation: u64,
    },
    Command(CommandRequest),
    Read(ReadRequest),
    Subscribe(SubscriptionEntry),
    Unsubscribe {
        id: String,
    },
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
    session: Option<SessionTarget>,
    socket: Option<Socket>,
    attempt: Option<JoinHandle<AttemptResult>>,
    timing: KeepAliveTiming,
    attempt_timing: AttemptTiming,
    subscriptions: Vec<SubscriptionEntry>,
    signal: watch::Sender<ConnectionSignal>,
    profile_stamp: watch::Sender<ProfileStampState>,
    alive: bool,
    server_ready: bool,
}

impl ConnectionClient {
    /// Start the client connection on one background thread.
    pub fn start(
        config: ConnectionConfig,
    ) -> Result<(Self, Receiver<ConnectionUpdate>), ClientError> {
        Self::start_with_attempt_timing(config, AttemptTiming::default())
    }

    /// Start the client connection with given attempt intervals.
    pub fn start_with_attempt_timing(
        config: ConnectionConfig,
        attempt_timing: AttemptTiming,
    ) -> Result<(Self, Receiver<ConnectionUpdate>), ClientError> {
        let http = HttpClient::new(&config.base_url)?;
        let initial_base_url = config.base_url.clone();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| ClientError::runtime("could not start the client runtime"))?;
        let (control_tx, control_rx) = unbounded_channel();
        let (update_tx, update_rx) = std::sync::mpsc::channel();
        let (signal_tx, _signal_rx) = watch::channel(ConnectionSignal::initial());
        let (profile_tx, profile_rx) = watch::channel((0, None));
        let join = std::thread::Builder::new()
            .name(CLIENT_THREAD_NAME.to_string())
            .spawn(move || {
                let connection = ConnectionLoop::new(
                    config,
                    attempt_timing,
                    http,
                    update_tx,
                    control_rx,
                    signal_tx,
                    profile_tx,
                );
                runtime.block_on(connection.run());
            })
            .map_err(|_| ClientError::runtime("could not start the client thread"))?;
        Ok((
            Self {
                controls: control_tx,
                next_subscription: AtomicU64::new(0),
                address_state: Mutex::new((initial_base_url, 0)),
                profile_stamp: profile_rx,
                join: Some(join),
            },
            update_rx,
        ))
    }

    /// Server version and migration head of the live environment profile.
    pub fn profile_stamp(&self) -> Option<ProfileStamp> {
        self.profile_stamp.borrow().1.clone()
    }

    /// Monotonic update generation and live environment profile stamp.
    pub fn profile_stamp_with_generation(&self) -> (u64, Option<ProfileStamp>) {
        self.profile_stamp.borrow().clone()
    }

    /// Ask the connection to retry now. Delay resets.
    pub fn retry(&self) -> Result<(), ClientError> {
        self.controls
            .send(ClientControl::Retry)
            .map_err(|_| ClientError::runtime(THREAD_STOPPED_MESSAGE))
    }

    /// Turn server readiness off.
    pub fn set_server_not_ready(&self) -> Result<(), ClientError> {
        self.controls
            .send(ClientControl::ServerNotReady)
            .map_err(|_| ClientError::runtime(THREAD_STOPPED_MESSAGE))
    }

    /// Current address generation incremented on every address change.
    pub fn address_generation(&self) -> u64 {
        self.address_state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .1
    }

    /// Return a client handle that checks the expected identity before each send.
    pub fn for_identity(self: &Arc<Self>, expected_identity: impl Into<String>) -> IdentityClient {
        IdentityClient::new(Arc::clone(self), expected_identity.into())
    }

    fn next_address_generation(&self, base_url: &str) -> u64 {
        let mut state = self
            .address_state
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if state.0 != base_url {
            state.1 = state.1.saturating_add(1);
            state.0 = base_url.to_string();
        }
        state.1
    }

    /// Set the current address of the local server.
    pub fn set_server_address(&self, base_url: &str) -> Result<(), ClientError> {
        let http = HttpClient::new(base_url)?;
        let address_generation = self.next_address_generation(base_url);
        self.controls
            .send(ClientControl::ServerAddress {
                base_url: base_url.to_string(),
                http,
                address_generation,
            })
            .map_err(|_| ClientError::runtime(THREAD_STOPPED_MESSAGE))
    }

    /// Set the server ready at the loopback address of the local server.
    pub fn set_server_ready_at(&self, base_url: &str) -> Result<(), ClientError> {
        let http = HttpClient::new(base_url)?;
        let address_generation = self.next_address_generation(base_url);
        self.controls
            .send(ClientControl::ServerReadyAt {
                base_url: base_url.to_string(),
                http,
                address_generation,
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
