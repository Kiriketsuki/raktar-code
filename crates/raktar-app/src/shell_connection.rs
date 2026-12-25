//! Wiring from the desktop shell server process to the client connection.

use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use raktar_client::{
    CatalogStreamEvent, ClientError, ConnectionClient, ConnectionConfig, ConnectionState,
    ConnectionUpdate, KeepAliveTiming, ProfileStamp, SnapshotStamp, Subscription,
    ThreadStreamEvent,
};

use crate::environment_data::EnvironmentViewData;
use crate::environment_link::EnvironmentLink;
use crate::launcher::{LauncherError, LocalServerLauncher, MigrationReport};
use crate::local_connection::LocalConnectionView;
use crate::promoting_draft_recovery::PromotingAnswer;
use crate::route_view::{CatalogData, ThreadData};
use crate::stream_controller::{StreamAction, StreamController};
use crate::supervision::SupervisionEffect;

#[path = "shell_connection_helpers.rs"]
mod helpers;

use helpers::{
    LookupOutcome, Polled, ThreadLookup, is_terminal_catalog, is_terminal_thread,
    is_unknown_thread_client, poll_lookup, poll_subscription, token_source,
};

const CLIENT_STILL_BUSY_MESSAGE: &str = "the connection client still has a running call";
const UNSUBSCRIBE_FAILED_LOG_EVENT: &str = "stream_unsubscribe_failed";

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
    last_connected_address: Option<String>,
    pending_address_confirmation: bool,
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
    last_profile_generation: u64,
    identity_changed: bool,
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
            last_connected_address: None,
            pending_address_confirmation: false,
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
            last_profile_generation: 0,
            identity_changed: false,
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

    /// Stored arrival time, server version and migration head of the last catalog snapshot.
    pub fn catalog_stamp(&self) -> Option<&SnapshotStamp> {
        self.streams
            .as_ref()
            .and_then(StreamController::catalog_stamp)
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
        self.last_connected_address = None;
        self.pending_address_confirmation = false;
        self.last_profile_generation = 0;
        self.view = self.view.clone().apply_effects(&effects);
        Ok(effects)
    }

    /// Take the signal that the server identity changed since the previous check.
    pub fn take_identity_changed(&mut self) -> bool {
        std::mem::take(&mut self.identity_changed)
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

    /// Whether the shell identity matches an expected window identity.
    pub(crate) fn identity_matches(&self, expected: Option<&str>) -> bool {
        if self.pending_address_confirmation {
            return false;
        }
        let Some(expected) = crate::thread_data::non_empty_identity(expected) else {
            return false;
        };
        crate::thread_data::non_empty_identity(self.view.identity.as_deref()) == Some(expected)
    }

    /// Ask the server for one thread while the open route stays unchanged.
    pub fn lookup_thread(&mut self, thread_id: String, _first_message_id: Option<String>) {
        if self.thread_lookups.contains_key(&thread_id) {
            return;
        }
        if self.view.state != ConnectionState::Connected {
            let env = self.view.identity.clone();
            self.push_lookup_notice(env, thread_id, PromotingAnswer::NoAnswerYet);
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
                self.push_lookup_notice(environment_id, thread_id, PromotingAnswer::UnknownThread);
            }
            Err(_) => {
                self.push_lookup_notice(environment_id, thread_id, PromotingAnswer::NoAnswerYet);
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
        let mut saw_connected = false;
        for update in pending {
            saw_connected |= update.state == ConnectionState::Connected;
            self.view = self.view.clone().apply_update(update);
        }
        if saw_connected && self.view.state == ConnectionState::Connected {
            self.pending_address_confirmation = false;
            self.last_connected_address = self.forwarded_address.clone();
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
        self.sync_client_profile();
    }

    fn reset_streams_for_identity_change(&mut self) {
        self.identity_changed = true;
        unsubscribe_slot(&mut self.catalog_subscription, "catalog");
        unsubscribe_slot(&mut self.thread_subscription, "thread");
        self.close_thread_lookups();
        self.last_catalog = None;
        self.last_catalog_revision = None;
        self.last_thread = None;
        self.last_thread_revision = None;
        self.desired_thread_id = None;
        self.last_profile_generation = 0;
        self.stream_notices.clear();
        if let Some(link) = self.environment.as_mut() {
            link.reset_for_identity_change();
        }
        if let Some(controller) = self.streams.as_mut() {
            controller.set_identity(self.view.identity.as_deref());
            if self.view.state != ConnectionState::Connected {
                controller.connection_lost(Instant::now());
            }
        }
        if self.last_connection == ConnectionState::Connected {
            self.last_connection = ConnectionState::Connecting;
        }
        self.refresh_stream_notices();
        self.push_environment_notice();
    }

    fn sync_client_profile(&mut self) {
        let Some(client) = self.client.as_ref() else {
            return;
        };
        let (generation, stamp) = client.profile_stamp_with_generation();
        if generation == self.last_profile_generation {
            return;
        }
        self.last_profile_generation = generation;
        if let Some(controller) = self.streams.as_mut() {
            controller.set_profile(stamp);
        }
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
            if self
                .last_connected_address
                .as_deref()
                .is_some_and(|old| old != address)
            {
                self.poll_updates();
                self.pending_address_confirmation = true;
            }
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
        self.last_profile_generation = 0;
        let now = Instant::now();
        let mut controller = StreamController::new_disconnected();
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
        self.poll_environment_events(now);
        self.drain_catalog_events(now);
        self.drain_thread_events(now);
        self.drain_lookup_events();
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
            self.close_thread_lookups();
            self.apply_to_controller(|controller| controller.connection_lost(now));
        } else if state == ConnectionState::Connected {
            self.sync_client_profile();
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
                        .remove_thread_lookup(&thread_id)
                        .unwrap_or_else(|| self.view.identity.clone());
                    self.push_lookup_notice(environment_id, thread_id, answer);
                }
                LookupOutcome::Drop => {
                    let _ = self.remove_thread_lookup(&thread_id);
                }
            }
        }
    }

    fn close_thread_lookups(&mut self) {
        for (_, lookup) in std::mem::take(&mut self.thread_lookups) {
            if let Err(error) = lookup.subscription.unsubscribe() {
                log_unsubscribe_error("thread_lookup", &error);
            }
        }
    }

    fn remove_thread_lookup(&mut self, thread_id: &str) -> Option<Option<String>> {
        let lookup = self.thread_lookups.remove(thread_id)?;
        if let Err(error) = lookup.subscription.unsubscribe() {
            log_unsubscribe_error("thread_lookup", &error);
        }
        Some(lookup.environment_id)
    }

    fn push_lookup_notice(
        &mut self,
        environment_id: Option<String>,
        thread_id: String,
        answer: PromotingAnswer,
    ) {
        self.stream_notices.push(StreamNotice::ThreadLookup {
            environment_id,
            thread_id,
            answer,
        });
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
        if let EnvironmentViewData::Live(parts) = &data
            && data.environment_identity().is_none_or(|id| {
                crate::thread_data::thread_data_fits_identity(
                    self.view.identity.as_deref(),
                    Some(id),
                )
            })
            && let Some(controller) = self.streams.as_mut()
        {
            let stamp = ProfileStamp::from_environment_profile(&parts.environment_profile);
            controller.set_profile(stamp);
        }
        self.stream_notices.push(StreamNotice::Environment(data));
    }

    fn drain_catalog_events(&mut self, now: Instant) {
        let (events, delivery_profile) = drain_subscription(
            &mut self.catalog_subscription,
            is_terminal_catalog,
            CatalogStreamEvent::Closed,
        );
        if events.is_empty() {
            return;
        }
        for event in events {
            self.apply_to_controller(|controller| {
                controller.catalog_event_with_profile(event, delivery_profile.as_ref(), now)
            });
        }
        self.sync_client_profile();
    }

    fn drain_thread_events(&mut self, now: Instant) {
        let (events, _) = drain_subscription(
            &mut self.thread_subscription,
            is_terminal_thread,
            ThreadStreamEvent::Closed,
        );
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
        if self.view.state != ConnectionState::Connected {
            return;
        }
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
        let rev = controller.catalog_revision();
        if self.last_catalog_revision != Some(rev) {
            self.last_catalog_revision = Some(rev);
            let stamped = (environment_id, controller.catalog_data());
            if self.last_catalog.as_ref() != Some(&stamped) {
                let (env, data) = stamped.clone();
                self.last_catalog = Some(stamped);
                self.stream_notices.push(StreamNotice::Catalog {
                    environment_id: env,
                    data,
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
#[cfg(test)]
#[path = "shell_connection_tests.rs"]
mod tests;

fn drain_subscription<T>(
    slot: &mut Option<Subscription<T>>,
    is_terminal: fn(&T) -> bool,
    closed: T,
) -> (Vec<T>, Option<ProfileStamp>) {
    let (mut events, mut closed_rx, mut term, mut profile) = (Vec::new(), false, false, None);
    if let Some(sub) = slot.as_mut() {
        while !term {
            match poll_subscription(sub) {
                Polled::Event(event) => {
                    term = is_terminal(&event);
                    events.push(event);
                }
                Polled::Closed => {
                    closed_rx = true;
                    break;
                }
                Polled::Pending => break,
            }
        }
        profile = (!events.is_empty()).then(|| sub.profile_stamp()).flatten();
    }
    if closed_rx {
        events.push(closed);
    }
    if closed_rx || term {
        *slot = None;
    }
    (events, profile)
}

fn unsubscribe_slot<T>(slot: &mut Option<Subscription<T>>, stream: &str) {
    if let Some(subscription) = slot.take()
        && let Err(error) = subscription.unsubscribe()
    {
        log_unsubscribe_error(stream, &error);
    }
}

fn log_unsubscribe_error(stream: &str, error: &ClientError) {
    crate::app_log_writer::log_event(
        UNSUBSCRIBE_FAILED_LOG_EVENT,
        &[("stream", stream), ("tag", error.tag())],
    );
}
