//! Stream, lookup, and environment polling helpers for the local shell connection.

use std::time::Instant;

use raktar_client::{
    CatalogStreamEvent, ClientError, ConnectionState, ProfileStamp, Subscription, ThreadStreamEvent,
};

use super::helpers::{LookupOutcome, Polled, poll_lookup, poll_subscription};
use super::{
    LocalConnectionShell, StreamAction, StreamNotice, UNSUBSCRIBE_FAILED_LOG_EVENT,
    is_terminal_catalog, is_terminal_thread,
};
use crate::environment_data::EnvironmentViewData;
use crate::promoting_draft_recovery::PromotingAnswer;
use crate::stream_controller::StreamController;

impl LocalConnectionShell {
    pub(super) fn poll_streams(&mut self, now: Instant) {
        self.poll_environment_events(now);
        self.drain_catalog_events(now);
        self.drain_thread_events(now);
        self.drain_lookup_events();
        let state = self.effective_connection_state();
        if self.last_connection != state {
            self.apply_connection_state(state, now);
        }
        self.apply_to_controller(|controller| controller.tick(now));
        self.tick_environment(now);
    }

    pub(super) fn apply_connection_state(&mut self, state: ConnectionState, now: Instant) {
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

    pub(super) fn close_thread_lookups(&mut self) {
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

    pub(super) fn push_lookup_notice(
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

    pub(super) fn push_environment_notice(&mut self) {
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

    pub(super) fn apply_to_controller<F>(&mut self, change: F)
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

    pub(super) fn run_stream_actions(&mut self, actions: Vec<StreamAction>) {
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
        if self.view.state != ConnectionState::Connected || self.pending_address_confirmation {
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

    pub(super) fn refresh_stream_notices(&mut self) {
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

pub(super) fn drain_subscription<T>(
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

pub(super) fn unsubscribe_slot<T>(slot: &mut Option<Subscription<T>>, stream: &str) {
    if let Some(subscription) = slot.take()
        && let Err(error) = subscription.unsubscribe()
    {
        log_unsubscribe_error(stream, &error);
    }
}

pub(super) fn log_unsubscribe_error(stream: &str, error: &ClientError) {
    crate::app_log_writer::log_event(
        UNSUBSCRIBE_FAILED_LOG_EVENT,
        &[("stream", stream), ("tag", error.tag())],
    );
}
