//! Client connection handle with its own Tokio runtime on one thread.

use std::collections::hash_map::RandomState;
use std::fmt;
use std::future::Future;
use std::hash::{BuildHasher, Hasher};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use raktar_wire::{ErrorTag, SessionToken, StartupToken};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::task::JoinHandle;

use crate::error::{ClientError, ClientErrorKind};
use crate::http::HttpClient;
use crate::socket::{Socket, SocketMessage};
use crate::supervisor::{
    ConnectionState, ConnectionUpdate, KeepAliveTiming, Supervisor, SupervisorEffect,
};

const CLIENT_THREAD_NAME: &str = "raktar-client";
const SOCKET_CLOSED_MESSAGE: &str = "the socket closed";
const ATTEMPT_STOPPED_MESSAGE: &str = "the connection attempt stopped";
const THREAD_STOPPED_MESSAGE: &str = "the client thread stopped";
const TIME_LIMIT_MESSAGE: &str = "the attempt reached its time limit";
const PING_TIME_LIMIT_MESSAGE: &str = "the socket ping reached its time limit";
/// Time limit of one local connection attempt. Spec 14 B74.
pub const ATTEMPT_TIME_LIMIT: std::time::Duration = std::time::Duration::from_secs(15);
/// Wait between session start retries while the server answers unavailable.
pub const SESSION_START_RETRY_DELAY: std::time::Duration = std::time::Duration::from_millis(500);

/// Supplies a fresh startup token for each session start.
pub type StartupTokenSource = Box<dyn Fn() -> StartupToken + Send + Sync + 'static>;

/// Values needed to open the local connection.
pub struct ConnectionConfig {
    pub base_url: String,
    pub startup_token_source: StartupTokenSource,
    pub keep_alive: KeepAliveTiming,
}

impl fmt::Debug for ConnectionConfig {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ConnectionConfig")
            .field("base_url", &self.base_url)
            .field("startup_token_source", &"<supplied>")
            .field("keep_alive", &self.keep_alive)
            .finish()
    }
}

/// Handle that controls the background client connection.
pub struct ConnectionClient {
    controls: UnboundedSender<ClientControl>,
    join: Option<std::thread::JoinHandle<()>>,
}

enum ClientControl {
    Retry,
    Shutdown,
}

type AttemptResult = Result<ReadyConnection, ClientError>;

struct ReadyConnection {
    socket: Socket,
    session: SessionToken,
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
        let startup_token_source: Arc<dyn Fn() -> StartupToken + Send + Sync> =
            Arc::from(config.startup_token_source);
        let join = std::thread::Builder::new()
            .name(CLIENT_THREAD_NAME.to_string())
            .spawn(move || {
                let connection = ConnectionLoop::new(
                    config.base_url,
                    startup_token_source,
                    http,
                    update_tx,
                    control_rx,
                    config.keep_alive,
                );
                runtime.block_on(connection.run());
            })
            .map_err(|_| ClientError::runtime("could not start the client thread"))?;
        Ok((
            Self {
                controls: control_tx,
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

struct ConnectionLoop {
    base_url: String,
    startup_token_source: Arc<dyn Fn() -> StartupToken + Send + Sync>,
    http: HttpClient,
    updates: Sender<ConnectionUpdate>,
    controls: UnboundedReceiver<ClientControl>,
    supervisor: Supervisor,
    last_update: Option<ConnectionUpdate>,
    session: Option<SessionToken>,
    socket: Option<Socket>,
    attempt: Option<JoinHandle<AttemptResult>>,
    timing: KeepAliveTiming,
    alive: bool,
}

impl ConnectionLoop {
    fn new(
        base_url: String,
        startup_token_source: Arc<dyn Fn() -> StartupToken + Send + Sync>,
        http: HttpClient,
        updates: Sender<ConnectionUpdate>,
        controls: UnboundedReceiver<ClientControl>,
        timing: KeepAliveTiming,
    ) -> Self {
        Self {
            base_url,
            startup_token_source,
            http,
            updates,
            controls,
            supervisor: Supervisor::start_with_timing(timing),
            last_update: None,
            session: None,
            socket: None,
            attempt: None,
            timing,
            alive: true,
        }
    }

    async fn run(mut self) {
        self.publish();
        if self.alive {
            self.attempt = Some(spawn_attempt(
                &self.http,
                &self.base_url,
                Arc::clone(&self.startup_token_source),
                None,
            ));
        }
        while self.alive {
            let deadline = self
                .supervisor
                .next_deadline()
                .map(tokio::time::Instant::from_std);
            let event = next_event(
                &mut self.attempt,
                &mut self.socket,
                &mut self.controls,
                deadline,
            )
            .await;
            match event {
                LoopEvent::Control(control) => self.on_control(control),
                LoopEvent::AttemptFinished(result) => self.on_attempt_finished(*result),
                LoopEvent::Frame(result) => self.on_frame(result),
                LoopEvent::Deadline => self.on_deadline().await,
            }
        }
    }

    fn publish(&mut self) {
        let update = self.supervisor.update();
        if self.last_update.as_ref() == Some(&update) {
            return;
        }
        if self.updates.send(update.clone()).is_err() {
            self.alive = false;
            return;
        }
        self.last_update = Some(update);
    }

    fn on_control(&mut self, control: Option<ClientControl>) {
        match control {
            Some(ClientControl::Retry) => self.on_retry(),
            Some(ClientControl::Shutdown) | None => self.alive = false,
        }
    }

    fn on_retry(&mut self) {
        let previous = self.supervisor.state();
        let (next, effect) = self.supervisor.clone().on_manual_retry(Instant::now());
        if effect != SupervisorEffect::StartAttempt {
            return;
        }
        if let Some(handle) = self.attempt.take() {
            handle.abort();
        }
        self.socket = None;
        if previous == ConnectionState::Failed {
            self.session = None;
        }
        self.supervisor = next;
        self.start_attempt();
        self.publish();
    }

    fn start_attempt(&mut self) {
        self.attempt = Some(spawn_attempt(
            &self.http,
            &self.base_url,
            Arc::clone(&self.startup_token_source),
            self.session.clone(),
        ));
    }

    fn on_attempt_finished(&mut self, result: Result<AttemptResult, tokio::task::JoinError>) {
        self.attempt = None;
        match result {
            Ok(Ok(ready)) => {
                self.session = Some(ready.session);
                self.socket = Some(ready.socket);
                self.supervisor = self.supervisor.clone().on_connected(Instant::now());
            }
            Ok(Err(error)) => self.fail_attempt(error),
            Err(_) => self.fail_attempt(ClientError::runtime(ATTEMPT_STOPPED_MESSAGE)),
        }
        self.publish();
    }

    fn fail_attempt(&mut self, error: ClientError) {
        let (next, _) =
            self.supervisor
                .clone()
                .on_attempt_failed(Instant::now(), error, system_random());
        self.supervisor = next;
    }

    fn on_frame(&mut self, result: Result<SocketMessage, ClientError>) {
        match result {
            Ok(SocketMessage::Envelope(_)) | Ok(SocketMessage::Ping) | Ok(SocketMessage::Pong) => {
                self.supervisor = self.supervisor.clone().on_frame(Instant::now());
            }
            Ok(SocketMessage::Close) => {
                self.socket = None;
                self.drop_socket(ClientError::transport(SOCKET_CLOSED_MESSAGE));
            }
            Err(error) => {
                self.socket = None;
                self.drop_socket(error);
            }
        }
        self.publish();
    }

    fn drop_socket(&mut self, error: ClientError) {
        self.supervisor = self
            .supervisor
            .clone()
            .on_drop(Instant::now(), error, system_random());
    }

    async fn on_deadline(&mut self) {
        let previous = self.supervisor.state();
        let (next, effect) = self
            .supervisor
            .clone()
            .on_tick(Instant::now(), system_random());
        self.supervisor = next;
        match effect {
            SupervisorEffect::SendPing => self.send_ping().await,
            SupervisorEffect::StartAttempt if self.attempt.is_none() => self.start_attempt(),
            _ => {}
        }
        if previous == ConnectionState::Connected
            && self.supervisor.state() != ConnectionState::Connected
        {
            // The idle close shuts the socket before the next attempt.
            self.socket = None;
        }
        self.publish();
    }

    async fn send_ping(&mut self) {
        let result = match self.socket.as_mut() {
            Some(socket) => {
                match tokio::time::timeout(self.timing.ping_guard, socket.send_ping()).await {
                    Ok(result) => result,
                    Err(_) => Err(ClientError::transport(PING_TIME_LIMIT_MESSAGE)),
                }
            }
            None => return,
        };
        if let Err(error) = result {
            self.socket = None;
            self.drop_socket(error);
        }
    }
}

enum LoopEvent {
    Control(Option<ClientControl>),
    AttemptFinished(Box<Result<AttemptResult, tokio::task::JoinError>>),
    Frame(Result<SocketMessage, ClientError>),
    Deadline,
}

async fn next_event(
    attempt: &mut Option<JoinHandle<AttemptResult>>,
    socket: &mut Option<Socket>,
    controls: &mut UnboundedReceiver<ClientControl>,
    deadline: Option<tokio::time::Instant>,
) -> LoopEvent {
    let attempt_future = async {
        match attempt.as_mut() {
            Some(handle) => LoopEvent::AttemptFinished(Box::new(handle.await)),
            None => std::future::pending().await,
        }
    };
    let frame_future = async {
        match socket.as_mut() {
            Some(socket) => LoopEvent::Frame(socket.next_message().await),
            None => std::future::pending().await,
        }
    };
    let deadline_future = async {
        match deadline {
            Some(at) => {
                tokio::time::sleep_until(at).await;
                LoopEvent::Deadline
            }
            None => std::future::pending().await,
        }
    };
    tokio::select! {
        event = attempt_future => event,
        event = frame_future => event,
        event = deadline_future => event,
        control = controls.recv() => LoopEvent::Control(control),
    }
}

fn spawn_attempt(
    http: &HttpClient,
    base_url: &str,
    startup_token_source: Arc<dyn Fn() -> StartupToken + Send + Sync>,
    session: Option<SessionToken>,
) -> JoinHandle<AttemptResult> {
    tokio::spawn(attempt_connection(
        http.clone(),
        base_url.to_string(),
        startup_token_source,
        session,
    ))
}

async fn attempt_connection(
    http: HttpClient,
    base_url: String,
    startup_token_source: Arc<dyn Fn() -> StartupToken + Send + Sync>,
    session: Option<SessionToken>,
) -> AttemptResult {
    let limit = AttemptLimit::start();
    let setup = setup_connection(http, base_url, startup_token_source, session);
    match limit.run(setup).await {
        Ok(result) => result,
        Err(_) => Err(ClientError::transport(TIME_LIMIT_MESSAGE)),
    }
}

/// One time limit for the whole attempt. A later issue can extend it.
struct AttemptLimit {
    deadline: tokio::time::Instant,
}

impl AttemptLimit {
    fn start() -> Self {
        let now = tokio::time::Instant::now();
        let deadline = now.checked_add(ATTEMPT_TIME_LIMIT).unwrap_or(now);
        Self { deadline }
    }

    async fn run<F: Future>(&self, future: F) -> Result<F::Output, tokio::time::error::Elapsed> {
        tokio::time::timeout_at(self.deadline, future).await
    }
}

async fn setup_connection(
    http: HttpClient,
    base_url: String,
    startup_token_source: Arc<dyn Fn() -> StartupToken + Send + Sync>,
    session: Option<SessionToken>,
) -> AttemptResult {
    let session = match session {
        Some(token) => token,
        None => start_session_with_retry(&http, &startup_token_source).await?,
    };
    let pass = http.request_pass(&session).await?.pass;
    let socket = Socket::open(&base_url, &pass).await?;
    Ok(ReadyConnection { socket, session })
}

async fn start_session_with_retry(
    http: &HttpClient,
    startup_token_source: &Arc<dyn Fn() -> StartupToken + Send + Sync>,
) -> Result<SessionToken, ClientError> {
    loop {
        let startup_token = startup_token_source();
        match http.start_session(&startup_token).await {
            Ok(reply) => return Ok(reply.session_token),
            Err(error) if is_unavailable(&error) => {
                tokio::time::sleep(SESSION_START_RETRY_DELAY).await;
            }
            Err(error) => return Err(error),
        }
    }
}

fn is_unavailable(error: &ClientError) -> bool {
    matches!(
        error.kind(),
        ClientErrorKind::Server(payload) if payload.tag == ErrorTag::Unavailable
    )
}

// Backoff jitter needs spread, not secrecy.
// A local hash of time and process id avoids a new dependency and a stored seed.
fn system_random() -> u64 {
    let mut hasher = RandomState::new().build_hasher();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.subsec_nanos())
        .unwrap_or(0);
    hasher.write_u64(u64::from(nanos));
    hasher.write_u64(u64::from(std::process::id()));
    hasher.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::supervisor::KeepAliveTiming;
    use raktar_wire::ConnectionPass;
    use std::time::Duration;

    const TEST_PING_AFTER: Duration = Duration::from_millis(10);
    const TEST_IDLE_CLOSE: Duration = Duration::from_secs(5);
    const TEST_PING_GUARD: Duration = Duration::from_millis(100);
    const TEST_DEADLINE_MARGIN: Duration = Duration::from_millis(500);

    #[test]
    fn n2_a_blocked_ping_write_drops_the_socket_within_the_ping_guard() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        runtime.block_on(async {
            let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
                .await
                .expect("bind listener");
            let port = listener.local_addr().expect("local addr").port();
            let server = tokio::spawn(async move {
                let Ok((stream, _)) = listener.accept().await else {
                    return;
                };
                let ws = tokio_tungstenite::accept_async(stream)
                    .await
                    .expect("accept websocket");
                let _hold = ws;
                std::future::pending::<()>().await;
            });
            let base_url = format!("http://127.0.0.1:{port}");
            let pass = ConnectionPass::new("pass");
            let mut socket = Socket::open(&base_url, &pass).await.expect("open socket");
            socket.fill_send_buffer();
            let timing = KeepAliveTiming {
                ping_after: TEST_PING_AFTER,
                idle_close: TEST_IDLE_CLOSE,
                ping_guard: TEST_PING_GUARD,
            };
            let (_control_tx, control_rx) = unbounded_channel();
            let (update_tx, update_rx) = std::sync::mpsc::channel();
            let http = HttpClient::new(&base_url).expect("http client");
            let mut connection = ConnectionLoop {
                base_url,
                startup_token_source: Arc::new(|| StartupToken::new("token")),
                http,
                updates: update_tx,
                controls: control_rx,
                supervisor: Supervisor::start_with_timing(timing).on_connected(Instant::now()),
                last_update: None,
                session: None,
                socket: Some(socket),
                attempt: None,
                timing,
                alive: true,
            };
            tokio::time::sleep(TEST_PING_AFTER + Duration::from_millis(20)).await;
            let started = Instant::now();
            let finished = tokio::time::timeout(
                TEST_PING_GUARD + TEST_DEADLINE_MARGIN,
                connection.on_deadline(),
            )
            .await;
            let elapsed = started.elapsed();
            assert!(
                finished.is_ok(),
                "blocked ping write did not end within the limit"
            );
            assert!(
                elapsed >= TEST_PING_GUARD.saturating_sub(Duration::from_millis(20)),
                "ping write ended before the guard: {elapsed:?}"
            );
            assert_eq!(connection.supervisor.state(), ConnectionState::Reconnecting);
            assert!(connection.socket.is_none());
            let update = update_rx
                .recv_timeout(Duration::from_millis(100))
                .expect("state update");
            assert_eq!(update.state, ConnectionState::Reconnecting);
            assert!(update.failure.is_some());
            server.abort();
        });
    }
}
