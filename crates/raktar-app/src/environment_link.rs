//! Client wiring for the environment profile stream of spec 02 B148 to B166.

use std::pin::pin;
use std::task::{Context, Poll, Waker};
use std::time::Instant;

use raktar_client::{ConnectionClient, ConnectionState, EnvironmentStreamEvent, Subscription};

use crate::environment_data::{
    EnvironmentAction, EnvironmentDataController, EnvironmentEvent, EnvironmentLog,
    EnvironmentViewData, SubscriptionToken,
};

pub(crate) struct EnvironmentLink {
    controller: EnvironmentDataController,
    subscription: Option<(SubscriptionToken, Subscription<EnvironmentStreamEvent>)>,
    last_revision: u64,
}

impl EnvironmentLink {
    pub(crate) fn new() -> Self {
        Self {
            controller: EnvironmentDataController::new(),
            subscription: None,
            last_revision: 0,
        }
    }

    pub fn connection_changed(
        &mut self,
        previous: ConnectionState,
        state: ConnectionState,
        client: Option<&ConnectionClient>,
        now: Instant,
    ) {
        if previous == ConnectionState::Connected && state != ConnectionState::Connected {
            self.subscription = None;
            self.apply(EnvironmentEvent::ConnectionLost, client, now);
        } else if state == ConnectionState::Connected {
            self.apply(EnvironmentEvent::Connected, client, now);
        }
    }

    pub fn tick(&mut self, client: Option<&ConnectionClient>, now: Instant) {
        let controller = std::mem::take(&mut self.controller);
        let (controller, actions) = controller.tick(now);
        self.controller = controller;
        self.run_actions(actions, client, now);
    }

    pub fn poll(&mut self, client: Option<&ConnectionClient>, now: Instant) {
        let mut events = Vec::new();
        let mut receiver_closed = false;
        let mut terminal = false;
        if let Some((token, subscription)) = self.subscription.as_mut() {
            let token = *token;
            loop {
                match poll_subscription(subscription) {
                    Polled::Event(event) => {
                        terminal = is_terminal(&event);
                        events.push(map_event(token, event));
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
        if terminal {
            self.subscription = None;
        } else if receiver_closed && let Some((token, _)) = self.subscription.take() {
            events.push(EnvironmentEvent::Closed(token));
        }
        for event in events {
            self.apply(event, client, now);
        }
    }

    pub fn take_notice(&mut self) -> Option<EnvironmentViewData> {
        let revision = self.controller.revision();
        if revision == self.last_revision {
            return None;
        }
        self.last_revision = revision;
        Some(self.controller.view().clone())
    }

    pub fn current_view(&self) -> EnvironmentViewData {
        self.controller.view().clone()
    }

    /// Drop the active subscription and cached environment data on identity change.
    pub fn reset_for_identity_change(&mut self) {
        if let Some((_, subscription)) = self.subscription.take()
            && let Err(error) = subscription.unsubscribe()
        {
            crate::app_log_writer::log_event(
                "stream_unsubscribe_failed",
                &[("stream", "environment"), ("tag", error.tag())],
            );
        }
        self.controller.reset_for_identity_change();
    }

    fn apply(&mut self, event: EnvironmentEvent, client: Option<&ConnectionClient>, now: Instant) {
        let controller = std::mem::take(&mut self.controller);
        let (controller, actions) = controller.apply(event, now);
        self.controller = controller;
        self.run_actions(actions, client, now);
    }

    fn run_actions(
        &mut self,
        actions: Vec<EnvironmentAction>,
        client: Option<&ConnectionClient>,
        now: Instant,
    ) {
        for action in actions {
            match action {
                EnvironmentAction::Subscribe(token) => self.subscribe(token, client, now),
                EnvironmentAction::Log(log) => write_log(&log),
            }
        }
    }

    fn subscribe(
        &mut self,
        token: SubscriptionToken,
        client: Option<&ConnectionClient>,
        now: Instant,
    ) {
        self.subscription = None;
        match client.map(|client| client.subscribe_environment()) {
            Some(Ok(subscription)) => self.subscription = Some((token, subscription)),
            Some(Err(_)) | None => self.apply(EnvironmentEvent::Closed(token), client, now),
        }
    }
}

enum Polled<T> {
    Pending,
    Closed,
    Event(T),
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

fn map_event(token: SubscriptionToken, event: EnvironmentStreamEvent) -> EnvironmentEvent {
    match event {
        EnvironmentStreamEvent::Snapshot(snapshot) => EnvironmentEvent::Snapshot(token, snapshot),
        EnvironmentStreamEvent::Update(update) => EnvironmentEvent::Update(token, update),
        EnvironmentStreamEvent::Error(payload) => EnvironmentEvent::Error(token, payload),
        EnvironmentStreamEvent::Closed => EnvironmentEvent::Closed(token),
        EnvironmentStreamEvent::Failed(error) => EnvironmentEvent::Failed(token, error),
    }
}

fn is_terminal(event: &EnvironmentStreamEvent) -> bool {
    matches!(
        event,
        EnvironmentStreamEvent::Error(_)
            | EnvironmentStreamEvent::Closed
            | EnvironmentStreamEvent::Failed(_)
    )
}

fn write_log(log: &EnvironmentLog) {
    match log.action.as_deref() {
        Some(action) => {
            crate::app_log_writer::log_event(log.event, &[("action", action)]);
        }
        None => {
            crate::app_log_writer::log_event(log.event, &[]);
        }
    }
}
