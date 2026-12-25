//! Wiring from the desktop shell server process to the client connection.

use std::pin::pin;
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant, SystemTime};

use raktar_client::{
    CatalogStreamEvent, ClientError, ConnectionClient, ConnectionConfig, ConnectionState,
    ConnectionUpdate, KeepAliveTiming, StartupTokenSource, Subscription, ThreadStreamEvent,
};
use raktar_wire::{ErrorPayload, ErrorTag, StartupToken};

use crate::environment_data::EnvironmentViewData;
use crate::environment_link::EnvironmentLink;
use crate::launcher::{LauncherError, LocalServerLauncher, MigrationReport};
use crate::local_connection::LocalConnectionView;
use crate::promoting_draft_recovery::PromotingAnswer;
use crate::route_view::{CatalogData, ThreadData};
use crate::startup_secret::{StartupSecret, current_window_number};
use crate::stream_controller::{StreamAction, StreamController};
use crate::supervision::SupervisionEffect;

const TOKEN_CLOCK_MESSAGE: &str = "the startup token clock is not valid";
const TOKEN_DERIVE_MESSAGE: &str = "the startup token could not be derived";
const CLIENT_STILL_BUSY_MESSAGE: &str = "the connection client still has a running call";

/// One plain update of the catalog or thread stream for the main window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamNotice {
    Catalog {
        environment_id: Option<String>,
        data: CatalogData,
    },
    ThreadsDeleted {
        environment_id: Option<String>,
        thread_ids: Vec<String>,
    },
    Thread(Option<ThreadData>),
    Environment(EnvironmentViewData),
    ThreadLookup {
        environment_id: Option<String>,
        thread_id: String,
        answer: PromotingAnswer,
    },
}

/// Error from the shell connection wiring.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShellConnectionError {
    Launcher(LauncherError),
    Client(ClientError),
}

impl ShellConnectionError {
    pub fn tag(&self) -> &'static str {
        match self {
            Self::Launcher(error) => error.tag(),
            Self::Client(error) => error.tag(),
        }
    }

    pub fn message(&self) -> &str {
        match self {
            Self::Launcher(error) => error.message(),
            Self::Client(error) => error.message(),
        }
    }
}

impl From<LauncherError> for ShellConnectionError {
    fn from(error: LauncherError) -> Self {
        Self::Launcher(error)
    }
}

impl From<ClientError> for ShellConnectionError {
    fn from(error: ClientError) -> Self {
        Self::Client(error)
    }
}

/// Desktop shell side of the local connection. The process report drives readiness.
pub struct LocalConnectionShell {
    launcher: LocalServerLauncher,
    client: Option<Arc<ConnectionClient>>,
    updates: Option<Receiver<ConnectionUpdate>>,
    view: LocalConnectionView,
    forwarded_ready: bool,
    forwarded_address: Option<String>,
    streams: Option<StreamController>,
    catalog_subscription: Option<Subscription<CatalogStreamEvent>>,
    thread_subscription: Option<Subscription<ThreadStreamEvent>>,
    thread_lookups: std::collections::BTreeMap<String, ThreadLookup>,
    last_connection: ConnectionState,
    last_catalog: Option<(Option<String>, CatalogData)>,
    last_catalog_revision: Option<u64>,
    last_thread_revision: Option<u64>,
    last_thread: Option<ThreadData>,
    desired_thread_id: Option<String>,
    stream_notices: Vec<StreamNotice>,
    environment: Option<EnvironmentLink>,
}

impl LocalConnectionShell {
    pub fn new(launcher: LocalServerLauncher) -> Self {
        Self {
            launcher,
            client: None,
            updates: None,
            view: LocalConnectionView::initial(),
            forwarded_ready: false,
            forwarded_address: None,
            streams: None,
            catalog_subscription: None,
            thread_subscription: None,
            thread_lookups: std::collections::BTreeMap::new(),
            last_connection: ConnectionState::Connecting,
            last_catalog: None,
            last_catalog_revision: None,
            last_thread_revision: None,
            last_thread: None,
            desired_thread_id: None,
            stream_notices: Vec::new(),
            environment: Some(EnvironmentLink::new()),
        }
    }

    /// State for the GPUI view.
    pub fn view(&self) -> &LocalConnectionView {
        &self.view
    }

    pub(crate) fn client(&self) -> Option<Arc<ConnectionClient>> {
        self.client.clone()
    }

    /// Launcher of the local server process.
    pub fn launcher(&self) -> &LocalServerLauncher {
        &self.launcher
    }

    /// Whether a readiness report arrived in this app run.
    pub fn readiness_seen(&self) -> bool {
        self.launcher.readiness_seen()
    }

    /// Start the local server process.
    pub fn start(&mut self, now: Duration) -> Result<(), ShellConnectionError> {
        let effects = self.launcher.start(now)?;
        self.view = self.view.clone().apply_effects(&effects);
        self.sync_readiness()?;
        self.poll_updates();
        self.poll_streams(Instant::now());
        Ok(())
    }

    /// Poll the server process, feed readiness and collect client updates.
    pub fn step(&mut self, now: Duration) -> Result<Vec<SupervisionEffect>, ShellConnectionError> {
        let effects = self.launcher.step(now)?;
        self.view = self.view.clone().apply_effects(&effects);
        self.sync_readiness()?;
        self.poll_updates();
        self.poll_streams(Instant::now());
        Ok(effects)
    }

    /// Retry from the banner. It waits for the readiness report too.
    pub fn retry(&mut self) -> Result<(), ShellConnectionError> {
        let now = Instant::now();
        if self.last_connection == ConnectionState::Connected {
            self.apply_connection_state(ConnectionState::Connecting, now);
        }
        if let Some(client) = self.client.as_ref() {
            client.retry()?;
        }
        self.poll_updates();
        Ok(())
    }

    /// Stop the local server process and the client thread.
    pub fn quit(&mut self, now: Duration) -> Result<Vec<SupervisionEffect>, ShellConnectionError> {
        let effects = self.launcher.quit(now)?;
        self.streams = None;
        self.environment = None;
        self.catalog_subscription = None;
        self.thread_subscription = None;
        self.thread_lookups.clear();
        self.last_catalog = None;
        self.last_catalog_revision = None;
        self.last_thread_revision = None;
        self.last_thread = None;
        self.desired_thread_id = None;
        self.stream_notices.clear();
        if let Some(client) = self.client.take() {
            let client = Arc::try_unwrap(client).map_err(|_| {
                ShellConnectionError::Client(ClientError::runtime(CLIENT_STILL_BUSY_MESSAGE))
            })?;
            client.shutdown()?;
        }
        self.updates = None;
        self.forwarded_ready = false;
        self.forwarded_address = None;
        self.view = self.view.clone().apply_effects(&effects);
        Ok(effects)
    }

    /// Take the migration reports received since the previous call.
    pub fn take_migration_reports(&mut self) -> Vec<MigrationReport> {
        self.launcher.take_migration_reports()
    }

    /// Take the signal that the server process ended since the previous call.
    pub fn take_process_ended(&mut self) -> bool {
        self.launcher.take_process_ended()
    }

    /// Open one thread subscription for the route and close the old one.
    pub fn set_thread(&mut self, thread_id: Option<String>) {
        self.desired_thread_id = thread_id.clone();
        if self.streams.is_some() {
            let now = Instant::now();
            self.apply_to_controller(|controller| controller.route_changed(thread_id, now));
        }
    }

    /// Ask the server for one thread while the open route stays unchanged.
    pub fn lookup_thread(&mut self, thread_id: String, _first_message_id: Option<String>) {
        if self.thread_lookups.contains_key(&thread_id) {
            return;
        }
        let Some(client) = self.client.as_ref() else {
            return;
        };
        let environment_id = self.view.identity.clone();
        match client.subscribe_thread(&thread_id, None, false) {
            Ok(subscription) => {
                self.thread_lookups.insert(
                    thread_id,
                    ThreadLookup {
                        environment_id,
                        subscription,
                    },
                );
            }
            Err(error) if is_unknown_thread_client(&error) => {
                self.stream_notices.push(StreamNotice::ThreadLookup {
                    environment_id,
                    thread_id,
                    answer: PromotingAnswer::UnknownThread,
                });
            }
            Err(_) => {
                self.stream_notices.push(StreamNotice::ThreadLookup {
                    environment_id,
                    thread_id,
                    answer: PromotingAnswer::NoAnswerYet,
                });
            }
        }
    }

    /// Drain the plain stream updates since the previous call.
    pub fn take_stream_notices(&mut self) -> Vec<StreamNotice> {
        std::mem::take(&mut self.stream_notices)
    }

    /// Queue the current stream data for a window that opens again.
    pub fn resend_notices(&mut self) {
        if let Some((environment_id, catalog)) = self.last_catalog.clone() {
            self.stream_notices.push(StreamNotice::Catalog {
                environment_id,
                data: catalog,
            });
        }
        if let Some(thread) = self.last_thread.clone() {
            self.stream_notices.push(StreamNotice::Thread(Some(thread)));
        }
        if let Some(link) = self.environment.as_ref() {
            let view = link.current_view();
            self.stream_notices.push(StreamNotice::Environment(view));
        }
    }

    /// Drain the client update channel into the view.
    pub fn poll_updates(&mut self) {
        let old_identity = self.view.identity.clone();
        let mut pending = Vec::new();
        if let Some(receiver) = self.updates.as_ref() {
            while let Ok(update) = receiver.try_recv() {
                pending.push(update);
            }
        }
        for update in pending {
            self.view = self.view.clone().apply_update(update);
        }
        let new_identity = self.view.identity.clone();
        if crate::composer_model::changed_environment_identity(
            old_identity.as_deref(),
            new_identity.as_deref(),
        )
        .is_some()
        {
            self.reset_streams_for_identity_change();
        } else if let Some(controller) = self.streams.as_mut() {
            controller.set_identity(new_identity.as_deref());
        }
    }

    fn reset_streams_for_identity_change(&mut self) {
        if let Some(subscription) = self.catalog_subscription.take() {
            let _ = subscription.unsubscribe();
        }
        if let Some(subscription) = self.thread_subscription.take() {
            let _ = subscription.unsubscribe();
        }
        for (_, lookup) in std::mem::take(&mut self.thread_lookups) {
            let _ = lookup.subscription.unsubscribe();
        }
        self.last_catalog = None;
        self.last_catalog_revision = None;
        self.last_thread = None;
        self.last_thread_revision = None;
        self.desired_thread_id = None;
        self.stream_notices.clear();
        if let Some(link) = self.environment.as_mut() {
            link.reset_for_identity_change();
        }
        if let Some(controller) = self.streams.as_mut() {
            controller.set_identity(self.view.identity.as_deref());
        }
        if self.last_connection == ConnectionState::Connected {
            self.last_connection = ConnectionState::Connecting;
        }
        self.refresh_stream_notices();
        self.push_environment_notice();
    }

    fn sync_readiness(&mut self) -> Result<(), ShellConnectionError> {
        if self.launcher.readiness_report().is_none() {
            return self.forward_not_ready();
        }
        let Some(address) = self.launcher.local_address().map(str::to_string) else {
            return self.forward_not_ready();
        };
        self.forward_ready(&address)
    }

    fn forward_ready(&mut self, address: &str) -> Result<(), ShellConnectionError> {
        if self.view.startup_notice.is_some() {
            self.view = self.view.clone().apply_readiness(true);
        }
        if self.client.is_none() {
            self.start_client(address)?;
        }
        if !self.forwarded_ready || self.forwarded_address.as_deref() != Some(address) {
            if let Some(client) = self.client.as_ref() {
                client.set_server_ready_at(address)?;
            }
            self.forwarded_ready = true;
            self.forwarded_address = Some(address.to_string());
        }
        Ok(())
    }

    fn forward_not_ready(&mut self) -> Result<(), ShellConnectionError> {
        if self.forwarded_ready {
            if let Some(client) = self.client.as_ref() {
                client.set_server_not_ready()?;
            }
            self.forwarded_ready = false;
        }
        self.forwarded_address = None;
        Ok(())
    }

    fn start_client(&mut self, base_url: &str) -> Result<(), ShellConnectionError> {
        let secret = self.launcher.startup_secret();
        let config = ConnectionConfig {
            base_url: base_url.to_string(),
            startup_token_source: token_source(secret),
            keep_alive: KeepAliveTiming::default(),
            expected_environment_identity: None,
        };
        let (client, updates) = ConnectionClient::start(config)?;
        self.client = Some(Arc::new(client));
        self.updates = Some(updates);
        let now = Instant::now();
        let mut controller = StreamController::new();
        let mut actions = controller.start(now);
        if let Some(thread_id) = self.desired_thread_id.clone() {
            actions.extend(controller.route_changed(Some(thread_id), now));
        }
        self.streams = Some(controller);
        self.run_stream_actions(actions);
        self.refresh_stream_notices();
        Ok(())
    }

    fn poll_streams(&mut self, now: Instant) {
        self.drain_catalog_events(now);
        self.drain_thread_events(now);
        self.drain_lookup_events();
        self.poll_environment_events(now);
        let state = self.view.state;
        if self.last_connection != state {
            self.apply_connection_state(state, now);
        }
        self.apply_to_controller(|controller| controller.tick(now));
        self.tick_environment(now);
    }

    fn apply_connection_state(&mut self, state: ConnectionState, now: Instant) {
        let previous = self.last_connection;
        self.last_connection = state;
        if previous == ConnectionState::Connected && state != ConnectionState::Connected {
            self.close_catalog_subscription();
            self.close_thread_subscription();
            self.apply_to_controller(|controller| controller.connection_lost(now));
        } else if state == ConnectionState::Connected {
            self.apply_to_controller(|controller| controller.connection_ready(now));
        }
        self.change_environment_connection(previous, state, now);
    }

    fn drain_lookup_events(&mut self) {
        let ids: Vec<String> = self.thread_lookups.keys().cloned().collect();
        for thread_id in ids {
            let outcome = match self.thread_lookups.get_mut(&thread_id) {
                Some(lookup) => poll_lookup(lookup),
                None => LookupOutcome::Drop,
            };
            match outcome {
                LookupOutcome::Keep => {}
                LookupOutcome::Answer(answer) => {
                    let environment_id = self
                        .thread_lookups
                        .remove(&thread_id)
                        .map(|lookup| {
                            let env = lookup.environment_id;
                            let _ = lookup.subscription.unsubscribe();
                            env
                        })
                        .unwrap_or_else(|| self.view.identity.clone());
                    self.stream_notices.push(StreamNotice::ThreadLookup {
                        environment_id,
                        thread_id,
                        answer,
                    });
                }
                LookupOutcome::Drop => {
                    if let Some(lookup) = self.thread_lookups.remove(&thread_id) {
                        let _ = lookup.subscription.unsubscribe();
                    }
                }
            }
        }
    }

    fn poll_environment_events(&mut self, now: Instant) {
        let Some(link) = self.environment.as_mut() else {
            return;
        };
        link.poll(self.client.as_deref(), now);
        self.push_environment_notice();
    }

    fn change_environment_connection(
        &mut self,
        previous: ConnectionState,
        state: ConnectionState,
        now: Instant,
    ) {
        let Some(link) = self.environment.as_mut() else {
            return;
        };
        link.connection_changed(previous, state, self.client.as_deref(), now);
        self.push_environment_notice();
    }

    fn tick_environment(&mut self, now: Instant) {
        let Some(link) = self.environment.as_mut() else {
            return;
        };
        link.tick(self.client.as_deref(), now);
        self.push_environment_notice();
    }

    fn push_environment_notice(&mut self) {
        let Some(link) = self.environment.as_mut() else {
            return;
        };
        let Some(data) = link.take_notice() else {
            return;
        };
        self.stream_notices.push(StreamNotice::Environment(data));
    }

    fn drain_catalog_events(&mut self, now: Instant) {
        let mut events = Vec::new();
        let mut receiver_closed = false;
        let mut terminal = false;
        if let Some(subscription) = self.catalog_subscription.as_mut() {
            loop {
                match poll_subscription(subscription) {
                    Polled::Event(event) => {
                        terminal = is_terminal_catalog(&event);
                        events.push(event);
                        if terminal {
                            break;
                        }
                    }
                    Polled::Closed => {
                        receiver_closed = true;
                        break;
                    }
                    Polled::Pending => break,
                }
            }
        }
        if receiver_closed {
            events.push(CatalogStreamEvent::Closed);
        }
        if receiver_closed || terminal {
            self.catalog_subscription = None;
        }
        for event in events {
            self.apply_to_controller(|controller| controller.catalog_event(event, now));
        }
    }

    fn drain_thread_events(&mut self, now: Instant) {
        let mut events = Vec::new();
        let mut receiver_closed = false;
        let mut terminal = false;
        if let Some(subscription) = self.thread_subscription.as_mut() {
            loop {
                match poll_subscription(subscription) {
                    Polled::Event(event) => {
                        terminal = is_terminal_thread(&event);
                        events.push(event);
                        if terminal {
                            break;
                        }
                    }
                    Polled::Closed => {
                        receiver_closed = true;
                        break;
                    }
                    Polled::Pending => break,
                }
            }
        }
        if receiver_closed {
            events.push(ThreadStreamEvent::Closed);
        }
        if receiver_closed || terminal {
            self.thread_subscription = None;
        }
        for event in events {
            self.apply_to_controller(|controller| controller.thread_event(event, now));
        }
    }

    fn apply_to_controller<F>(&mut self, change: F)
    where
        F: FnOnce(&mut StreamController) -> Vec<StreamAction>,
    {
        let Some(mut controller) = self.streams.take() else {
            return;
        };
        let actions = change(&mut controller);
        self.streams = Some(controller);
        self.run_stream_actions(actions);
        self.refresh_stream_notices();
    }

    fn run_stream_actions(&mut self, actions: Vec<StreamAction>) {
        for action in actions {
            match action {
                StreamAction::SubscribeCatalog(cursor) => self.subscribe_catalog(cursor),
                StreamAction::ReloadCatalog => self.subscribe_catalog(None),
                StreamAction::CloseCatalog => self.close_catalog_subscription(),
                StreamAction::SubscribeThread {
                    thread_id,
                    cursor,
                    stream_text,
                } => self.subscribe_thread(&thread_id, cursor, stream_text),
                StreamAction::UnsubscribeThread => self.close_thread_subscription(),
            }
        }
    }

    fn subscribe_catalog(&mut self, cursor: Option<u64>) {
        self.close_catalog_subscription();
        let result = self
            .client
            .as_ref()
            .map(|client| client.subscribe_catalog(cursor));
        match result {
            Some(Ok(subscription)) => self.catalog_subscription = Some(subscription),
            Some(Err(_)) | None => self.end_catalog_stream(),
        }
    }

    fn subscribe_thread(&mut self, thread_id: &str, cursor: Option<u64>, stream_text: bool) {
        self.close_thread_subscription();
        let result = self
            .client
            .as_ref()
            .map(|client| client.subscribe_thread(thread_id, cursor, stream_text));
        match result {
            Some(Ok(subscription)) => self.thread_subscription = Some(subscription),
            Some(Err(_)) | None => self.end_thread_stream(),
        }
    }

    fn close_catalog_subscription(&mut self) {
        let Some(subscription) = self.catalog_subscription.take() else {
            return;
        };
        if subscription.unsubscribe().is_err() {
            self.end_catalog_stream();
        }
    }

    fn close_thread_subscription(&mut self) {
        let Some(subscription) = self.thread_subscription.take() else {
            return;
        };
        if subscription.unsubscribe().is_err() {
            self.end_thread_stream();
        }
    }

    fn end_catalog_stream(&mut self) {
        let now = Instant::now();
        self.apply_to_controller(|controller| {
            controller.catalog_event(CatalogStreamEvent::Closed, now)
        });
    }

    fn end_thread_stream(&mut self) {
        let now = Instant::now();
        self.apply_to_controller(|controller| {
            controller.thread_event(ThreadStreamEvent::Closed, now)
        });
    }

    fn refresh_stream_notices(&mut self) {
        let Some(controller) = self.streams.as_mut() else {
            return;
        };
        let environment_id = controller.identity().map(str::to_string);
        let deleted = controller.take_deleted_threads();
        if !deleted.is_empty() {
            self.stream_notices.push(StreamNotice::ThreadsDeleted {
                environment_id: environment_id.clone(),
                thread_ids: deleted,
            });
        }
        let revision = controller.catalog_revision();
        let catalog = if self.last_catalog_revision == Some(revision) {
            None
        } else {
            Some(controller.catalog_data())
        };
        if let Some(catalog) = catalog {
            self.last_catalog_revision = Some(revision);
            let stamped = (environment_id, catalog.clone());
            if self.last_catalog.as_ref() != Some(&stamped) {
                self.last_catalog = Some(stamped.clone());
                self.stream_notices.push(StreamNotice::Catalog {
                    environment_id: stamped.0,
                    data: stamped.1,
                });
            }
        }
        let thread_revision = controller.thread_revision();
        if self.last_thread_revision != Some(thread_revision) {
            self.last_thread_revision = Some(thread_revision);
            let thread = controller.thread_data();
            self.last_thread = thread.clone();
            self.stream_notices.push(StreamNotice::Thread(thread));
        }
    }
}

enum Polled<T> {
    Pending,
    Closed,
    Event(T),
}

struct ThreadLookup {
    environment_id: Option<String>,
    subscription: Subscription<ThreadStreamEvent>,
}

enum LookupOutcome {
    Keep,
    Answer(PromotingAnswer),
    Drop,
}

fn poll_lookup(lookup: &mut ThreadLookup) -> LookupOutcome {
    loop {
        match poll_subscription(&mut lookup.subscription) {
            Polled::Pending => return LookupOutcome::Keep,
            Polled::Closed => {
                return LookupOutcome::Answer(PromotingAnswer::NoAnswerYet);
            }
            Polled::Event(ThreadStreamEvent::Snapshot(_)) => {
                return LookupOutcome::Answer(PromotingAnswer::HasMessageOrRun);
            }
            Polled::Event(ThreadStreamEvent::Error(payload)) => {
                if is_unknown_thread_payload(&payload) {
                    return LookupOutcome::Answer(PromotingAnswer::UnknownThread);
                }
                return LookupOutcome::Answer(PromotingAnswer::NoAnswerYet);
            }
            Polled::Event(ThreadStreamEvent::Failed(error)) => {
                if is_unknown_thread_client(&error) {
                    return LookupOutcome::Answer(PromotingAnswer::UnknownThread);
                }
                return LookupOutcome::Answer(PromotingAnswer::NoAnswerYet);
            }
            Polled::Event(ThreadStreamEvent::Update(_))
            | Polled::Event(ThreadStreamEvent::Marker) => {}
            Polled::Event(ThreadStreamEvent::Closed) => {
                return LookupOutcome::Answer(PromotingAnswer::NoAnswerYet);
            }
        }
    }
}

fn is_unknown_thread_payload(payload: &ErrorPayload) -> bool {
    payload.tag == ErrorTag::NotFound
        && payload
            .details
            .as_ref()
            .and_then(|details| details.get("reason"))
            .and_then(serde_json::Value::as_str)
            == Some("unknown-thread")
}

fn is_unknown_thread_client(error: &ClientError) -> bool {
    match error.kind() {
        raktar_client::ClientErrorKind::Server(payload) => {
            is_unknown_thread_payload(payload.as_ref())
        }
        _ => false,
    }
}

fn poll_subscription<T>(subscription: &mut Subscription<T>) -> Polled<T> {
    let mut context = Context::from_waker(Waker::noop());
    let mut future = pin!(subscription.next());
    match future.as_mut().poll(&mut context) {
        Poll::Ready(Some(event)) => Polled::Event(event),
        Poll::Ready(None) => Polled::Closed,
        Poll::Pending => Polled::Pending,
    }
}

fn is_terminal_catalog(event: &CatalogStreamEvent) -> bool {
    matches!(
        event,
        CatalogStreamEvent::Error(_) | CatalogStreamEvent::Closed | CatalogStreamEvent::Failed(_)
    )
}

fn is_terminal_thread(event: &ThreadStreamEvent) -> bool {
    matches!(
        event,
        ThreadStreamEvent::Error(_) | ThreadStreamEvent::Closed | ThreadStreamEvent::Failed(_)
    )
}

fn token_source(secret: StartupSecret) -> StartupTokenSource {
    Box::new(move || {
        let clock = SystemTime::now();
        let window =
            current_window_number(clock).map_err(|_| ClientError::input(TOKEN_CLOCK_MESSAGE))?;
        let token = secret
            .startup_token(window)
            .map_err(|_| ClientError::input(TOKEN_DERIVE_MESSAGE))?;
        Ok(StartupToken::new(token))
    })
}

#[cfg(test)]
#[path = "shell_connection_tests.rs"]
mod tests;
