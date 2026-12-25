//! Pure view model and controller for the live data of the local environment.
//! Spec 02 B148 to B167 and spec 07 B16.

use std::fmt;
use std::sync::Arc;
use std::time::{Duration, Instant};

use raktar_client::ClientError;
use raktar_wire::{EnvironmentPart, EnvironmentSnapshot, EnvironmentUpdate, ErrorPayload};

use crate::environment_bindings::{KeyboardBindings, unreadable_binding_actions};
use crate::environment_parts::{EnvironmentParts, parse_snapshot, replace_part};
use crate::stream_controller::{STREAM_RETRY_FIRST, STREAM_RETRY_MAX};

pub const BINDING_UNREADABLE_LOG_EVENT: &str = "binding_unreadable";
pub const SNAPSHOT_INVALID_LOG_EVENT: &str = "environment_snapshot_invalid";
pub const UPDATE_INVALID_LOG_EVENT: &str = "environment_update_invalid";
const ENVIRONMENT_IDENTITY_FIELD: &str = "environment_identity";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SubscriptionToken(u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnvironmentPhase {
    NotReadYet,
    Live,
    NotLive,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EnvironmentViewData {
    NotReadYet,
    Live(Arc<EnvironmentParts>),
    NotLive(Arc<EnvironmentParts>),
}

impl EnvironmentViewData {
    pub fn phase(&self) -> EnvironmentPhase {
        match self {
            Self::NotReadYet => EnvironmentPhase::NotReadYet,
            Self::Live(_) => EnvironmentPhase::Live,
            Self::NotLive(_) => EnvironmentPhase::NotLive,
        }
    }

    pub fn parts(&self) -> Option<&EnvironmentParts> {
        match self {
            Self::Live(parts) | Self::NotLive(parts) => Some(parts.as_ref()),
            Self::NotReadYet => None,
        }
    }

    pub fn keyboard_bindings(&self) -> Option<&KeyboardBindings> {
        self.parts().map(|parts| parts.keyboard_bindings.as_ref())
    }

    /// Environment identity reported in the environment profile, when present.
    pub fn environment_identity(&self) -> Option<&str> {
        let value = self
            .parts()?
            .environment_profile
            .get(ENVIRONMENT_IDENTITY_FIELD)
            .and_then(serde_json::Value::as_str);
        crate::thread_data::non_empty_identity(value)
    }
}

#[derive(Clone, PartialEq)]
pub enum EnvironmentEvent {
    Connected,
    Snapshot(SubscriptionToken, Box<EnvironmentSnapshot>),
    Update(SubscriptionToken, EnvironmentUpdate),
    Error(SubscriptionToken, ErrorPayload),
    Closed(SubscriptionToken),
    Failed(SubscriptionToken, ClientError),
    ConnectionLost,
}

impl fmt::Debug for EnvironmentEvent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Connected => f.write_str("Connected"),
            Self::ConnectionLost => f.write_str("ConnectionLost"),
            Self::Snapshot(token, _) => f.debug_tuple("Snapshot").field(token).finish(),
            Self::Update(token, update) => f
                .debug_struct("Update")
                .field("token", token)
                .field("part", &update.part)
                .finish(),
            Self::Error(token, _) => f.debug_tuple("Error").field(token).finish(),
            Self::Closed(token) => f.debug_tuple("Closed").field(token).finish(),
            Self::Failed(token, _) => f.debug_tuple("Failed").field(token).finish(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnvironmentLog {
    pub event: &'static str,
    pub action: Option<String>,
}

impl EnvironmentLog {
    pub fn render(&self) -> String {
        match &self.action {
            Some(action) => format!("{} action={}", self.event, action),
            None => self.event.to_string(),
        }
    }

    fn for_event(event: &'static str) -> Self {
        Self {
            event,
            action: None,
        }
    }

    fn for_action(event: &'static str, action: &str) -> Self {
        Self {
            event,
            action: Some(action.to_string()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EnvironmentAction {
    Subscribe(SubscriptionToken),
    Log(EnvironmentLog),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RetryState {
    retry_at: Option<Instant>,
    delay: Duration,
}

impl RetryState {
    fn new() -> Self {
        Self {
            retry_at: None,
            delay: STREAM_RETRY_FIRST,
        }
    }

    fn schedule(&mut self, now: Instant) {
        self.retry_at = now.checked_add(self.delay);
        self.delay = self.delay.saturating_mul(2).min(STREAM_RETRY_MAX);
    }

    fn clear(&mut self) {
        self.retry_at = None;
        self.delay = STREAM_RETRY_FIRST;
    }

    fn take_due(&mut self, now: Instant) -> bool {
        let due = self.retry_at.is_some_and(|at| now >= at);
        if due {
            self.retry_at = None;
        }
        due
    }
}

#[derive(Debug, Clone)]
pub struct EnvironmentDataController {
    view: EnvironmentViewData,
    connected: bool,
    active: Option<SubscriptionToken>,
    snapshot_received: bool,
    next_token: u64,
    retry: RetryState,
    revision: u64,
}

impl Default for EnvironmentDataController {
    fn default() -> Self {
        Self::new()
    }
}

impl EnvironmentDataController {
    pub fn new() -> Self {
        Self {
            view: EnvironmentViewData::NotReadYet,
            connected: false,
            active: None,
            snapshot_received: false,
            next_token: 0,
            retry: RetryState::new(),
            revision: 0,
        }
    }

    pub fn view(&self) -> &EnvironmentViewData {
        &self.view
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Drop cached environment data and pending retries for an earlier server identity.
    pub fn reset_for_identity_change(&mut self) {
        self.view = EnvironmentViewData::NotReadYet;
        self.connected = false;
        self.active = None;
        self.snapshot_received = false;
        self.retry.clear();
        self.bump_revision();
    }

    pub fn apply(
        mut self,
        event: EnvironmentEvent,
        now: Instant,
    ) -> (Self, Vec<EnvironmentAction>) {
        let actions = self.apply_event(event, now);
        (self, actions)
    }

    pub fn tick(mut self, now: Instant) -> (Self, Vec<EnvironmentAction>) {
        let mut actions = Vec::new();
        if self.connected && self.active.is_none() && self.retry.take_due(now) {
            actions.push(self.subscribe());
        }
        (self, actions)
    }

    fn apply_event(&mut self, event: EnvironmentEvent, now: Instant) -> Vec<EnvironmentAction> {
        match event {
            EnvironmentEvent::Connected => self.connection_ready(),
            EnvironmentEvent::ConnectionLost => self.connection_lost(),
            EnvironmentEvent::Snapshot(token, snapshot) => self.snapshot(token, *snapshot, now),
            EnvironmentEvent::Update(token, update) => self.update(token, update, now),
            EnvironmentEvent::Error(token, _)
            | EnvironmentEvent::Closed(token)
            | EnvironmentEvent::Failed(token, _) => self.stream_ended(token, now),
        }
    }

    fn connection_ready(&mut self) -> Vec<EnvironmentAction> {
        if self.connected {
            return Vec::new();
        }
        self.connected = true;
        self.retry.clear();
        if self.active.is_some() {
            return Vec::new();
        }
        vec![self.subscribe()]
    }

    fn connection_lost(&mut self) -> Vec<EnvironmentAction> {
        self.connected = false;
        self.active = None;
        self.snapshot_received = false;
        self.retry.clear();
        self.mark_not_live();
        Vec::new()
    }

    fn subscribe(&mut self) -> EnvironmentAction {
        let token = SubscriptionToken(self.next_token);
        self.next_token = self.next_token.wrapping_add(1);
        self.active = Some(token);
        self.snapshot_received = false;
        EnvironmentAction::Subscribe(token)
    }

    fn snapshot(
        &mut self,
        token: SubscriptionToken,
        snapshot: EnvironmentSnapshot,
        now: Instant,
    ) -> Vec<EnvironmentAction> {
        if self.active != Some(token) {
            return Vec::new();
        }
        let Some(parts) = parse_snapshot(snapshot) else {
            return self.invalid_stream(SNAPSHOT_INVALID_LOG_EVENT, now);
        };
        let actions = binding_logs(&parts.keyboard_bindings);
        self.view = EnvironmentViewData::Live(Arc::new(parts));
        self.snapshot_received = true;
        self.retry.clear();
        self.bump_revision();
        actions
    }

    fn update(
        &mut self,
        token: SubscriptionToken,
        update: EnvironmentUpdate,
        now: Instant,
    ) -> Vec<EnvironmentAction> {
        if self.active != Some(token) || !self.snapshot_received {
            return Vec::new();
        }
        let EnvironmentViewData::Live(parts) = &self.view else {
            return Vec::new();
        };
        let part = update.part;
        let Some(next) = replace_part(parts, part, update.value) else {
            return self.invalid_stream(UPDATE_INVALID_LOG_EVENT, now);
        };
        let actions = if part == EnvironmentPart::KeyboardBindings {
            binding_logs(&next.keyboard_bindings)
        } else {
            Vec::new()
        };
        self.view = EnvironmentViewData::Live(Arc::new(next));
        self.retry.clear();
        self.bump_revision();
        actions
    }

    fn stream_ended(&mut self, token: SubscriptionToken, now: Instant) -> Vec<EnvironmentAction> {
        if self.active != Some(token) {
            return Vec::new();
        }
        self.active = None;
        self.snapshot_received = false;
        self.mark_not_live();
        self.retry.schedule(now);
        Vec::new()
    }

    fn invalid_stream(&mut self, event: &'static str, now: Instant) -> Vec<EnvironmentAction> {
        self.active = None;
        self.snapshot_received = false;
        self.mark_not_live();
        self.retry.schedule(now);
        vec![EnvironmentAction::Log(EnvironmentLog::for_event(event))]
    }

    fn mark_not_live(&mut self) {
        if let EnvironmentViewData::Live(parts) = &self.view {
            self.view = EnvironmentViewData::NotLive(Arc::clone(parts));
            self.bump_revision();
        }
    }

    fn bump_revision(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }
}

fn binding_logs(bindings: &KeyboardBindings) -> Vec<EnvironmentAction> {
    unreadable_binding_actions(bindings)
        .into_iter()
        .map(|action| {
            EnvironmentAction::Log(EnvironmentLog::for_action(
                BINDING_UNREADABLE_LOG_EVENT,
                &action,
            ))
        })
        .collect()
}

#[cfg(test)]
mod identity_tests {
    use super::*;
    use serde_json::json;

    fn snapshot_with_identity(identity: &str) -> EnvironmentSnapshot {
        EnvironmentSnapshot {
            environment_profile: json!({
                "environment_identity": identity,
                "display_name": "Host",
                "platform": {"os": "linux", "architecture": "x86_64"},
                "server_version": "0.2.0",
                "protocol_version": 1,
                "capabilities": {}
            }),
            server_settings: json!({}),
            keyboard_bindings: json!({"effective": [], "problems": []}),
            provider_records: json!([]),
            local_agent_settings: json!([]),
            startup_report: None,
        }
    }

    #[test]
    fn b161_environment_controller_reset_drops_old_view_and_retry() {
        let now = Instant::now();
        let (controller, actions) =
            EnvironmentDataController::new().apply(EnvironmentEvent::Connected, now);
        let token = match actions.as_slice() {
            [EnvironmentAction::Subscribe(token)] => *token,
            other => panic!("expected subscribe action, got {other:?}"),
        };
        let (mut controller, _) = controller.apply(
            EnvironmentEvent::Snapshot(token, Box::new(snapshot_with_identity("env-a"))),
            now,
        );
        assert_eq!(controller.view().environment_identity(), Some("env-a"));
        let rev_before = controller.revision();

        controller.reset_for_identity_change();
        assert_eq!(controller.view(), &EnvironmentViewData::NotReadYet);
        assert_eq!(controller.view().environment_identity(), None);
        assert_ne!(controller.revision(), rev_before);
        let (_, tick_actions) = controller.tick(now + STREAM_RETRY_MAX);
        assert!(tick_actions.is_empty());
    }
}
