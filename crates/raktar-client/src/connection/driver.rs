//! Event loop of the client connection thread.

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::sync::Arc;
use std::sync::mpsc::Sender;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use raktar_wire::{
    ENVIRONMENT_STREAM, Envelope, EnvelopeKind, EnvironmentPart, EnvironmentUpdate,
    SubscribeRequest,
};
use serde_json::{Map, Value};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::sync::watch;
use tokio::task::JoinHandle;

use crate::catalog_view::ProfileStamp;
use crate::commands::{CommandRequest, ConnectionSignal, SEND_MESSAGE_TIME_LIMIT, run_command};
use crate::error::ClientError;
use crate::failure::FailureReason;
use crate::http::HttpClient;
use crate::read_call::{ReadRequest, run_read};
use crate::socket::{Socket, SocketMessage};
use crate::streams::{
    StreamTarget, SubscriptionEntry, close_all_subscriptions, close_sink, route_envelope,
    take_subscription,
};
use crate::supervisor::{ConnectionState, ConnectionUpdate, Supervisor, SupervisorEffect};

use super::attempt::{AttemptResult, AttemptTiming, SharedTokenSource, spawn_attempt};
use super::{ClientControl, ConnectionConfig, ConnectionLoop, ProfileStampState};

const SOCKET_CLOSED_MESSAGE: &str = "the socket closed";
const ATTEMPT_STOPPED_MESSAGE: &str = "the connection attempt stopped";
const PING_TIME_LIMIT_MESSAGE: &str = "the socket ping reached its time limit";
const SOCKET_WRITE_TIME_LIMIT_MESSAGE: &str = "the socket write reached its time limit";
const ENVIRONMENT_PROFILE_FIELD: &str = "environment_profile";

enum LoopEvent {
    Control(Option<ClientControl>),
    AttemptFinished(Box<Result<AttemptResult, tokio::task::JoinError>>),
    Frame(Result<SocketMessage, ClientError>),
    Deadline,
}

impl ConnectionLoop {
    pub(super) fn new(
        config: ConnectionConfig,
        attempt_timing: AttemptTiming,
        http: HttpClient,
        updates: Sender<ConnectionUpdate>,
        controls: UnboundedReceiver<ClientControl>,
        signal: watch::Sender<ConnectionSignal>,
        profile_stamp: watch::Sender<ProfileStampState>,
    ) -> Self {
        let ConnectionConfig {
            base_url,
            startup_token_source,
            keep_alive: timing,
            expected_environment_identity,
        } = config;
        let startup_token_source: SharedTokenSource = Arc::from(startup_token_source);
        let kept_identity = Arc::new(std::sync::Mutex::new(expected_environment_identity.clone()));
        Self {
            base_url,
            startup_token_source,
            kept_identity,
            http,
            updates,
            controls,
            supervisor: Supervisor::start_with_timing(timing)
                .with_identity(expected_environment_identity)
                .with_server_ready(false),
            last_update: None,
            session: None,
            socket: None,
            attempt: None,
            timing,
            attempt_timing,
            subscriptions: Vec::new(),
            signal,
            profile_stamp,
            alive: true,
            server_ready: false,
        }
    }

    pub(super) async fn run(mut self) {
        self.publish();
        if self.alive && self.server_ready {
            self.attempt = Some(spawn_attempt(
                &self.http,
                &self.base_url,
                Arc::clone(&self.startup_token_source),
                None,
                Arc::clone(&self.kept_identity),
                self.attempt_timing,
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
                LoopEvent::Control(control) => self.on_control(control).await,
                LoopEvent::AttemptFinished(result) => self.on_attempt_finished(*result).await,
                LoopEvent::Frame(result) => self.on_frame(result),
                LoopEvent::Deadline => self.on_deadline().await,
            }
        }
    }

    fn publish(&mut self) {
        self.publish_signal(None, None);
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

    fn publish_signal(
        &mut self,
        next_address_generation: Option<u64>,
        next_attempt_failure: Option<Option<ClientError>>,
    ) {
        let ready = self.supervisor.state() == ConnectionState::Connected
            && self.socket.is_some()
            && self.session.is_some();
        let target = ready.then(|| self.session.clone()).flatten();
        let failure = (self.supervisor.state() == ConnectionState::Failed)
            .then(|| self.supervisor.update().failure)
            .flatten();
        let current = self.signal.borrow().clone();
        let address_generation = next_address_generation.unwrap_or(current.address_generation);
        let address_unconfirmed =
            !ready && (next_address_generation.is_some() || current.address_unconfirmed);
        let attempt_failure =
            next_attempt_failure.unwrap_or_else(|| current.attempt_failure.clone());
        if current.ready == ready
            && current.address_generation == address_generation
            && current.address_unconfirmed == address_unconfirmed
            && current.target == target
            && current.attempt_failure == attempt_failure
            && current.failure == failure
        {
            return;
        }
        let next = ConnectionSignal {
            ready,
            generation: current.generation.saturating_add(1),
            address_generation,
            address_unconfirmed,
            target,
            attempt_failure,
            failure,
        };
        let _ = self.signal.send_replace(next);
    }

    async fn on_control(&mut self, control: Option<ClientControl>) {
        match control {
            Some(ClientControl::Retry) => self.on_retry(),
            Some(ClientControl::ServerNotReady) => self.on_server_ready(false),
            Some(ClientControl::ServerAddress {
                base_url,
                http,
                address_generation: addr_gen,
            }) => self.on_server_address(base_url, http, addr_gen),
            Some(ClientControl::ServerReadyAt {
                base_url,
                http,
                address_generation: addr_gen,
            }) => self.on_server_ready_at(base_url, http, addr_gen),
            Some(ClientControl::Shutdown) | None => self.alive = false,
            Some(ClientControl::Command(request)) => self.on_command(request),
            Some(ClientControl::Read(request)) => self.on_read(request),
            Some(ClientControl::Subscribe(entry)) => self.on_subscribe(entry).await,
            Some(ClientControl::Unsubscribe { id }) => self.on_unsubscribe(&id).await,
        }
    }

    fn bound_identity(&self, expected: Option<String>) -> Option<String> {
        expected
            .or_else(|| self.session.as_ref().map(|target| target.identity.clone()))
            .or_else(|| self.supervisor.update().identity)
    }

    fn on_command(&mut self, request: CommandRequest) {
        let bound_identity = self.bound_identity(request.expected_identity.clone());
        let start = self.signal.borrow().address_generation;
        let signals = self.signal.subscribe();
        let limit = SEND_MESSAGE_TIME_LIMIT;
        tokio::spawn(run_command(request, bound_identity, signals, limit, start));
    }

    fn on_read(&mut self, request: ReadRequest) {
        let bound_identity = self.bound_identity(request.expected_identity.clone());
        let start = self.signal.borrow().address_generation;
        let signals = self.signal.subscribe();
        tokio::spawn(run_read(request, bound_identity, signals, start));
    }

    pub(super) async fn on_subscribe(&mut self, entry: SubscriptionEntry) {
        if self.socket.is_none() {
            let is_thread = matches!(entry.target, StreamTarget::Thread { .. });
            if is_thread || self.supervisor.state() == ConnectionState::Failed || !self.alive {
                close_sink(entry.sink);
                return;
            }
            self.subscriptions.push(entry);
            return;
        }
        let id = entry.id.clone();
        let name = entry.stream_name();
        let request = entry.request();
        entry.set_profile_stamp(self.current_profile_stamp());
        self.subscriptions.push(entry);
        let result = self.socket_subscribe(&id, name, &request).await;
        if let Err(error) = result {
            self.drop_socket_and_subscriptions(error);
            self.publish();
        }
    }

    pub(super) async fn on_unsubscribe(&mut self, id: &str) {
        let Some(entry) = take_subscription(&mut self.subscriptions, id) else {
            return;
        };
        let name = entry.stream_name();
        let payload = Value::Object(Map::new());
        let Ok(envelope) = Envelope::new(
            EnvelopeKind::Unsubscribe,
            Some(id.to_string()),
            name,
            payload,
        ) else {
            return;
        };
        let result = self.socket_send(&envelope).await;
        if let Err(error) = result {
            self.drop_socket_and_subscriptions(error);
            self.publish();
        }
    }

    fn drop_socket_and_subscriptions(&mut self, error: ClientError) {
        self.socket = None;
        self.set_profile_stamp(None);
        close_all_subscriptions(&mut self.subscriptions);
        self.drop_socket(error);
    }

    fn current_profile_stamp(&self) -> Option<ProfileStamp> {
        self.profile_stamp.borrow().1.clone()
    }

    fn set_profile_stamp(&self, stamp: Option<ProfileStamp>) {
        let next_generation = self.profile_stamp.borrow().0.wrapping_add(1);
        self.profile_stamp.send_replace((next_generation, stamp));
    }

    fn update_live_profile_stamp(&self, stamp: Option<ProfileStamp>) {
        self.set_profile_stamp(stamp.clone());
        for entry in &self.subscriptions {
            entry.set_profile_stamp(stamp.clone());
        }
    }

    fn reset_connection(&mut self, clear_session: bool) {
        if let Some(handle) = self.attempt.take() {
            handle.abort();
        }
        self.socket = None;
        if clear_session {
            self.session = None;
        }
        self.set_profile_stamp(None);
        close_all_subscriptions(&mut self.subscriptions);
    }

    fn on_retry(&mut self) {
        let previous = self.supervisor.state();
        let (next, effect) = self.supervisor.clone().on_manual_retry(Instant::now());
        self.supervisor = next;
        if effect == SupervisorEffect::StartAttempt {
            self.reset_connection(previous == ConnectionState::Failed);
            self.start_attempt();
        }
        self.publish();
    }

    fn start_attempt(&mut self) {
        if !self.server_ready {
            return;
        }
        self.attempt = Some(spawn_attempt(
            &self.http,
            &self.base_url,
            Arc::clone(&self.startup_token_source),
            self.session.clone(),
            Arc::clone(&self.kept_identity),
            self.attempt_timing,
        ));
        self.publish_signal(None, Some(None));
    }

    fn on_server_ready(&mut self, ready: bool) {
        if self.server_ready == ready {
            return;
        }
        self.server_ready = ready;
        let (next, effect) = self.supervisor.clone().on_server_ready(ready);
        self.supervisor = next;
        if !ready {
            self.reset_connection(true);
            self.publish();
            return;
        }
        if effect == SupervisorEffect::StartAttempt {
            self.reset_connection(false);
            self.start_attempt();
        }
        self.publish();
    }

    fn on_server_address(&mut self, base_url: String, http: HttpClient, address_generation: u64) {
        if self.base_url == base_url {
            return;
        }
        self.base_url = base_url;
        self.http = http;
        self.kept_identity = Arc::new(std::sync::Mutex::new(None));
        self.reset_connection(true);
        self.supervisor = self
            .supervisor
            .clone()
            .on_address_change_with_generation(address_generation);
        self.publish_signal(Some(address_generation), Some(None));
        if self.server_ready {
            self.start_attempt();
        }
        self.publish();
    }

    fn on_server_ready_at(&mut self, base_url: String, http: HttpClient, address_generation: u64) {
        self.on_server_address(base_url, http, address_generation);
        self.on_server_ready(true);
    }

    async fn on_attempt_finished(&mut self, result: Result<AttemptResult, tokio::task::JoinError>) {
        self.attempt = None;
        let attempt_failure = match result {
            Ok(Ok(ready)) => {
                self.session = Some(ready.target);
                self.socket = Some(ready.socket);
                self.set_profile_stamp(ready.profile_stamp);
                self.supervisor = self.supervisor.clone().on_connected(Instant::now());
                self.send_subscription_frames().await;
                Some(None)
            }
            other => {
                let error = match other {
                    Ok(Err(error)) => error,
                    _ => ClientError::runtime(ATTEMPT_STOPPED_MESSAGE),
                };
                self.fail_attempt(error.clone());
                close_all_subscriptions(&mut self.subscriptions);
                Some(Some(error))
            }
        };
        self.refresh_identity();
        self.publish_signal(None, attempt_failure);
        self.publish();
    }

    fn refresh_identity(&mut self) {
        let identity = match self.kept_identity.lock() {
            Ok(kept) => kept.clone(),
            // The attempt reports a poisoned lock as its own error. Keep the last identity.
            Err(_) => None,
        };
        if let Some(identity) = identity {
            self.supervisor = self.supervisor.clone().with_identity(Some(identity));
        }
    }

    async fn send_subscription_frames(&mut self) {
        let current_profile = self.current_profile_stamp();
        for entry in &self.subscriptions {
            entry.set_profile_stamp(current_profile.clone());
        }
        let frames: Vec<(String, &'static str, SubscribeRequest)> = self
            .subscriptions
            .iter()
            .map(|entry| (entry.id.clone(), entry.stream_name(), entry.request()))
            .collect();
        for (id, name, request) in frames {
            if self.socket.is_none() {
                return;
            }
            let result = self.socket_subscribe(&id, name, &request).await;
            if let Err(error) = result {
                self.drop_socket_and_subscriptions(error);
                return;
            }
        }
    }

    async fn socket_subscribe(
        &mut self,
        id: &str,
        name: &'static str,
        request: &SubscribeRequest,
    ) -> Result<(), ClientError> {
        let Some(socket) = self.socket.as_mut() else {
            return Ok(());
        };
        let timed =
            tokio::time::timeout(self.timing.ping_guard, socket.subscribe(id, name, request));
        timed
            .await
            .unwrap_or_else(|_| Err(write_limit_error(SOCKET_WRITE_TIME_LIMIT_MESSAGE)))
    }

    async fn socket_send(&mut self, envelope: &Envelope) -> Result<(), ClientError> {
        let Some(socket) = self.socket.as_mut() else {
            return Ok(());
        };
        let timed = tokio::time::timeout(self.timing.ping_guard, socket.send(envelope));
        timed
            .await
            .unwrap_or_else(|_| Err(write_limit_error(SOCKET_WRITE_TIME_LIMIT_MESSAGE)))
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
            Ok(SocketMessage::Envelope(envelope)) => {
                self.supervisor = self.supervisor.clone().on_frame(Instant::now());
                if let Some(next_stamp) = profile_stamp_from_envelope(&envelope) {
                    self.update_live_profile_stamp(next_stamp);
                }
                route_envelope(&mut self.subscriptions, envelope);
            }
            Ok(SocketMessage::Ping) | Ok(SocketMessage::Pong) => {
                self.supervisor = self.supervisor.clone().on_frame(Instant::now());
            }
            Ok(SocketMessage::Close) => {
                self.socket = None;
                self.drop_socket_and_subscriptions(ClientError::transport(
                    FailureReason::ConnectionBreak,
                    SOCKET_CLOSED_MESSAGE,
                ));
            }
            Err(error) => {
                self.drop_socket_and_subscriptions(error);
            }
        }
        self.publish();
    }

    fn drop_socket(&mut self, error: ClientError) {
        let sup = self.supervisor.clone();
        self.supervisor = sup.on_drop(Instant::now(), error, system_random());
    }

    pub(super) async fn on_deadline(&mut self) {
        let previous = self.supervisor.state();
        let (next, effect) = self
            .supervisor
            .clone()
            .on_tick(Instant::now(), system_random());
        self.supervisor = next;
        match effect {
            SupervisorEffect::SendPing => self.send_ping().await,
            SupervisorEffect::StartAttempt if self.attempt.is_none() && self.server_ready => {
                self.start_attempt()
            }
            _ => {}
        }
        if previous == ConnectionState::Connected
            && self.supervisor.state() != ConnectionState::Connected
        {
            self.socket = None;
            self.set_profile_stamp(None);
            close_all_subscriptions(&mut self.subscriptions);
        }
        self.publish();
    }

    async fn send_ping(&mut self) {
        let Some(socket) = self.socket.as_mut() else {
            return;
        };
        let result = tokio::time::timeout(self.timing.ping_guard, socket.send_ping())
            .await
            .unwrap_or_else(|_| Err(write_limit_error(PING_TIME_LIMIT_MESSAGE)));
        if let Err(error) = result {
            self.socket = None;
            self.drop_socket_and_subscriptions(error);
        }
    }
}

fn write_limit_error(message: &'static str) -> ClientError {
    ClientError::transport(FailureReason::TimeLimit, message)
}

fn profile_stamp_from_envelope(envelope: &Envelope) -> Option<Option<ProfileStamp>> {
    if envelope.name != ENVIRONMENT_STREAM {
        return None;
    }
    match envelope.kind {
        EnvelopeKind::Snapshot => {
            let profile = envelope.payload.get(ENVIRONMENT_PROFILE_FIELD)?;
            Some(ProfileStamp::from_environment_profile(profile))
        }
        EnvelopeKind::Update => {
            let update =
                serde_json::from_value::<EnvironmentUpdate>(envelope.payload.clone()).ok()?;
            (update.part == EnvironmentPart::EnvironmentProfile)
                .then(|| ProfileStamp::from_environment_profile(&update.value))
        }
        _ => None,
    }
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
