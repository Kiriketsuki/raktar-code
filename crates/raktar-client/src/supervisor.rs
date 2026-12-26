//! Connection supervisor state machine of spec 14 B1 to B7.

use std::time::{Duration, Instant};

use crate::error::ClientError;
use crate::failure::FailureReason;

/// Delay range of the first failure.
pub const FIRST_FAILURE_MIN: Duration = Duration::from_secs(1);
pub const FIRST_FAILURE_MAX: Duration = Duration::from_secs(2);
/// Delay range after a live drop.
pub const LIVE_DROP_MIN: Duration = Duration::from_millis(125);
pub const LIVE_DROP_MAX: Duration = Duration::from_millis(250);
/// Delay range after a live drop retry fails.
pub const AFTER_LIVE_DROP_MIN: Duration = Duration::from_secs(2);
pub const AFTER_LIVE_DROP_MAX: Duration = Duration::from_secs(4);
/// Largest delay of the doubling backoff.
pub const MAX_RETRY_DELAY: Duration = Duration::from_secs(5 * 60);
/// Uptime that resets the backoff delay.
pub const STABLE_CONNECTION: Duration = Duration::from_secs(30);
/// Silence before the app sends one ping. Spec 14 B139.
pub const PING_AFTER_SILENCE: Duration = Duration::from_secs(10);
/// Silence that closes a connection. Spec 14 B140.
pub const IDLE_CLOSE: Duration = Duration::from_secs(15);
/// Wait after the first ping before the app may close the connection. Spec 14 B141.
pub const PING_CLOSE_GUARD: Duration = Duration::from_secs(5);

/// Intervals of the socket keep-alive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeepAliveTiming {
    pub ping_after: Duration,
    pub idle_close: Duration,
    pub ping_guard: Duration,
}

impl Default for KeepAliveTiming {
    fn default() -> Self {
        Self {
            ping_after: PING_AFTER_SILENCE,
            idle_close: IDLE_CLOSE,
            ping_guard: PING_CLOSE_GUARD,
        }
    }
}

/// State shown by the app for the local connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionState {
    Connecting,
    Connected,
    Reconnecting,
    Failed,
}

/// Plain update sent to the app over a channel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionUpdate {
    pub state: ConnectionState,
    pub failure: Option<ClientError>,
    pub retry_delay: Option<Duration>,
    pub identity: Option<String>,
    pub address_generation: u64,
}

/// Work the runtime does after a transition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SupervisorEffect {
    None,
    StartAttempt,
    SendPing,
}

/// Pure connection state machine. Times and random samples are injected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Supervisor {
    state: ConnectionState,
    failure: Option<ClientError>,
    failure_level: u32,
    connected_at: Option<Instant>,
    last_activity_at: Option<Instant>,
    ping_sent_at: Option<Instant>,
    timing: KeepAliveTiming,
    stable: bool,
    after_live_drop: bool,
    retry_at: Option<Instant>,
    retry_delay: Option<Duration>,
    server_ready: bool,
    reported_once: bool,
    identity: Option<String>,
    address_generation: u64,
}

impl Supervisor {
    /// Start the first connection attempt.
    pub fn start() -> Self {
        Self::start_with_timing(KeepAliveTiming::default())
    }

    /// Start the first connection attempt with given keep-alive intervals.
    pub fn start_with_timing(timing: KeepAliveTiming) -> Self {
        Self {
            state: ConnectionState::Connecting,
            failure: None,
            failure_level: 0,
            connected_at: None,
            last_activity_at: None,
            ping_sent_at: None,
            timing,
            stable: false,
            after_live_drop: false,
            retry_at: None,
            retry_delay: None,
            server_ready: true,
            reported_once: false,
            identity: None,
            address_generation: 0,
        }
    }

    pub fn state(&self) -> ConnectionState {
        self.state
    }

    pub fn update(&self) -> ConnectionUpdate {
        ConnectionUpdate {
            state: self.state,
            failure: self.failure.clone(),
            retry_delay: self.retry_delay,
            identity: self.identity.clone(),
            address_generation: self.address_generation,
        }
    }

    pub fn with_identity(mut self, identity: Option<String>) -> Self {
        self.identity = identity;
        self
    }

    pub fn with_server_ready(mut self, ready: bool) -> Self {
        self.server_ready = ready;
        self
    }

    pub fn on_server_ready(self, ready: bool) -> (Self, SupervisorEffect) {
        if self.server_ready == ready {
            return (self, SupervisorEffect::None);
        }
        if !ready {
            return (self.on_server_ready_off(), SupervisorEffect::None);
        }
        self.on_server_ready_on()
    }

    pub fn on_address_change(self) -> Self {
        let next = self.address_generation.saturating_add(1);
        self.on_address_change_with_generation(next)
    }

    pub fn on_address_change_with_generation(self, address_generation: u64) -> Self {
        let state = if !self.server_ready && self.reported_once {
            ConnectionState::Reconnecting
        } else {
            ConnectionState::Connecting
        };
        Self {
            state,
            failure: None,
            failure_level: 0,
            connected_at: None,
            last_activity_at: None,
            ping_sent_at: None,
            stable: false,
            after_live_drop: false,
            retry_at: None,
            retry_delay: None,
            address_generation,
            ..self
        }
    }

    fn on_server_ready_off(self) -> Self {
        if self.state == ConnectionState::Failed {
            return Self {
                server_ready: false,
                retry_at: None,
                retry_delay: None,
                ..self
            };
        }
        let state = if self.reported_once {
            ConnectionState::Reconnecting
        } else {
            ConnectionState::Connecting
        };
        let failure = if state == ConnectionState::Connecting {
            None
        } else {
            self.failure.clone()
        };
        Self {
            server_ready: false,
            state,
            failure,
            connected_at: None,
            last_activity_at: None,
            ping_sent_at: None,
            retry_at: None,
            retry_delay: None,
            ..self
        }
    }

    fn on_server_ready_on(self) -> (Self, SupervisorEffect) {
        if self.state == ConnectionState::Failed {
            return (
                Self {
                    server_ready: true,
                    reported_once: true,
                    retry_at: None,
                    retry_delay: None,
                    ..self
                },
                SupervisorEffect::None,
            );
        }
        (
            Self {
                server_ready: true,
                reported_once: true,
                retry_at: None,
                retry_delay: None,
                ..self
            },
            SupervisorEffect::StartAttempt,
        )
    }

    /// Earliest time the runtime must call `on_tick`.
    pub fn next_deadline(&self) -> Option<Instant> {
        if !self.server_ready {
            return None;
        }
        match self.state {
            ConnectionState::Reconnecting => self.retry_at,
            ConnectionState::Connected => {
                let ping = if self.ping_sent_at.is_none() {
                    self.last_activity_at
                        .and_then(|at| at.checked_add(self.timing.ping_after))
                } else {
                    None
                };
                let close = self.close_deadline();
                let stable = if self.stable {
                    None
                } else {
                    self.connected_at
                        .and_then(|at| at.checked_add(STABLE_CONNECTION))
                };
                min_instant(min_instant(ping, close), stable)
            }
            ConnectionState::Connecting | ConnectionState::Failed => None,
        }
    }

    pub fn on_connected(self, now: Instant) -> Self {
        Self {
            state: ConnectionState::Connected,
            failure: None,
            connected_at: Some(now),
            last_activity_at: Some(now),
            ping_sent_at: None,
            stable: false,
            after_live_drop: false,
            retry_at: None,
            retry_delay: None,
            ..self
        }
    }

    pub fn on_frame(self, now: Instant) -> Self {
        if self.state != ConnectionState::Connected {
            return self;
        }
        Self {
            last_activity_at: Some(now),
            ping_sent_at: None,
            ..self
        }
    }

    pub fn on_drop(self, now: Instant, error: ClientError, random: u64) -> Self {
        let stable = self.stable
            || self
                .connected_at
                .is_some_and(|at| now.saturating_duration_since(at) >= STABLE_CONNECTION);
        let level = if stable { 0 } else { self.failure_level };
        let delay = spread_delay(LIVE_DROP_MIN, LIVE_DROP_MAX, random);
        self.waiting(now, error, delay, level, true)
    }

    pub fn on_attempt_failed(
        self,
        now: Instant,
        error: ClientError,
        random: u64,
    ) -> (Self, SupervisorEffect) {
        if error.is_blocking() {
            return (
                Self {
                    state: ConnectionState::Failed,
                    failure: Some(error),
                    failure_level: 0,
                    connected_at: None,
                    last_activity_at: None,
                    ping_sent_at: None,
                    stable: false,
                    after_live_drop: false,
                    retry_at: None,
                    retry_delay: None,
                    ..self
                },
                SupervisorEffect::None,
            );
        }
        let level = if self.after_live_drop {
            1
        } else {
            self.failure_level
        };
        let (min, max) = failure_range(level);
        let delay = spread_delay(min, max, random);
        (
            self.waiting(now, error, delay, level.saturating_add(1), false),
            SupervisorEffect::None,
        )
    }

    pub fn on_tick(self, now: Instant, random: u64) -> (Self, SupervisorEffect) {
        if !self.server_ready {
            return (self, SupervisorEffect::None);
        }
        match self.state {
            ConnectionState::Connected => self.tick_connected(now, random),
            ConnectionState::Reconnecting if self.retry_at.is_some_and(|at| now >= at) => (
                Self {
                    retry_at: None,
                    ..self
                },
                SupervisorEffect::StartAttempt,
            ),
            _ => (self, SupervisorEffect::None),
        }
    }

    pub fn on_manual_retry(self, _now: Instant) -> (Self, SupervisorEffect) {
        if !matches!(
            self.state,
            ConnectionState::Reconnecting | ConnectionState::Failed
        ) {
            return (self, SupervisorEffect::None);
        }
        let state = if !self.server_ready && self.reported_once {
            ConnectionState::Reconnecting
        } else {
            ConnectionState::Connecting
        };
        let effect = if self.server_ready {
            SupervisorEffect::StartAttempt
        } else {
            SupervisorEffect::None
        };
        (
            Self {
                state,
                failure: None,
                failure_level: 0,
                connected_at: None,
                last_activity_at: None,
                ping_sent_at: None,
                stable: false,
                after_live_drop: false,
                retry_at: None,
                retry_delay: None,
                ..self
            },
            effect,
        )
    }

    fn tick_connected(self, now: Instant, random: u64) -> (Self, SupervisorEffect) {
        let mut next = self;
        if next
            .connected_at
            .is_some_and(|at| now.saturating_duration_since(at) >= STABLE_CONNECTION)
        {
            next.stable = true;
            next.failure_level = 0;
        }
        let silent = next
            .last_activity_at
            .is_some_and(|at| now.saturating_duration_since(at) >= next.timing.ping_after);
        if silent && next.ping_sent_at.is_none() {
            next.ping_sent_at = Some(now);
            return (next, SupervisorEffect::SendPing);
        }
        let idle = next
            .last_activity_at
            .is_some_and(|at| now.saturating_duration_since(at) >= next.timing.idle_close);
        let guard_elapsed = next
            .ping_sent_at
            .is_none_or(|at| now.saturating_duration_since(at) >= next.timing.ping_guard);
        if idle && guard_elapsed {
            let error = ClientError::transport(
                FailureReason::ConnectionBreak,
                "the connection had no frame for the idle window",
            );
            return (next.on_drop(now, error, random), SupervisorEffect::None);
        }
        (next, SupervisorEffect::None)
    }

    fn close_deadline(&self) -> Option<Instant> {
        let idle = self
            .last_activity_at
            .and_then(|at| at.checked_add(self.timing.idle_close))?;
        let guarded = self
            .ping_sent_at
            .and_then(|at| at.checked_add(self.timing.ping_guard));
        Some(match guarded {
            Some(guard) => idle.max(guard),
            None => idle,
        })
    }

    fn waiting(
        self,
        now: Instant,
        error: ClientError,
        delay: Duration,
        failure_level: u32,
        after_live_drop: bool,
    ) -> Self {
        Self {
            state: ConnectionState::Reconnecting,
            failure: Some(error),
            failure_level,
            connected_at: None,
            last_activity_at: None,
            ping_sent_at: None,
            timing: self.timing,
            stable: false,
            after_live_drop,
            retry_at: now.checked_add(delay),
            retry_delay: Some(delay),
            server_ready: self.server_ready,
            reported_once: self.reported_once,
            identity: self.identity,
            address_generation: self.address_generation,
        }
    }
}

fn min_instant(left: Option<Instant>, right: Option<Instant>) -> Option<Instant> {
    match (left, right) {
        (Some(left), Some(right)) => Some(left.min(right)),
        (Some(left), None) => Some(left),
        (None, right) => right,
    }
}

fn failure_range(level: u32) -> (Duration, Duration) {
    let factor = 1_u32.checked_shl(level).unwrap_or(u32::MAX);
    let min = FIRST_FAILURE_MIN
        .saturating_mul(factor)
        .min(MAX_RETRY_DELAY);
    let max = FIRST_FAILURE_MAX
        .saturating_mul(factor)
        .min(MAX_RETRY_DELAY);
    (min, max)
}

fn spread_delay(min: Duration, max: Duration, random: u64) -> Duration {
    let min_ms = u64::try_from(min.as_millis()).unwrap_or(u64::MAX);
    let max_ms = u64::try_from(max.as_millis()).unwrap_or(u64::MAX);
    let span = max_ms.saturating_sub(min_ms);
    let offset = random.checked_rem(span.saturating_add(1)).unwrap_or(0);
    Duration::from_millis(min_ms.saturating_add(offset)).min(max)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ClientError;
    use raktar_wire::{ErrorPayload, ErrorTag};
    use std::time::{Duration, Instant};

    fn temp_error() -> ClientError {
        ClientError::transport(FailureReason::ConnectionBreak, "temporary")
    }

    fn blocking_error() -> ClientError {
        ClientError::server(ErrorPayload::new(ErrorTag::Unauthenticated, "bad token"))
    }

    fn seconds(value: u64) -> Duration {
        Duration::from_secs(value)
    }

    #[test]
    fn b1_b2_connection_moves_from_connecting_to_connected() {
        let t0 = Instant::now();
        let supervisor = Supervisor::start();
        assert_eq!(supervisor.state(), ConnectionState::Connecting);
        assert_eq!(supervisor.update().failure, None);
        let connected = supervisor.on_connected(t0);
        assert_eq!(connected.state(), ConnectionState::Connected);
        assert_eq!(connected.failure, None);
        assert_eq!(connected.next_deadline(), Some(t0 + PING_AFTER_SILENCE));
    }

    #[test]
    fn b161_supervisor_keeps_the_held_identity_in_updates_and_transitions() {
        let t0 = Instant::now();
        let supervisor = Supervisor::start().with_identity(Some("env-a".to_string()));
        assert_eq!(supervisor.update().identity.as_deref(), Some("env-a"));
        let (waiting, _) = supervisor.on_attempt_failed(t0, temp_error(), 0);
        assert_eq!(waiting.update().identity.as_deref(), Some("env-a"));
        assert_eq!(
            waiting.on_connected(t0).update().identity.as_deref(),
            Some("env-a")
        );
    }

    #[test]
    fn b4_first_failure_waits_between_one_and_two_seconds() {
        let t0 = Instant::now();
        let (least, effect) = Supervisor::start().on_attempt_failed(t0, temp_error(), 0);
        assert_eq!(least.state(), ConnectionState::Reconnecting);
        assert_eq!(least.retry_delay, Some(FIRST_FAILURE_MIN));
        assert_eq!(least.next_deadline(), Some(t0 + FIRST_FAILURE_MIN));
        assert_eq!(effect, SupervisorEffect::None);
        assert_eq!(least.failure, Some(temp_error()));
        let (most, _) = Supervisor::start().on_attempt_failed(t0, temp_error(), 1000);
        assert_eq!(most.retry_delay, Some(FIRST_FAILURE_MAX));
        let (inside, _) = Supervisor::start().on_attempt_failed(t0, temp_error(), 500);
        let inside = inside.retry_delay.expect("delay");
        assert!(inside > FIRST_FAILURE_MIN && inside < FIRST_FAILURE_MAX);
    }

    #[test]
    fn b4_repeated_failures_double_until_five_minutes() {
        let t0 = Instant::now();
        let mut current = Supervisor::start();
        let expected = [
            (1, 2),
            (2, 4),
            (4, 8),
            (8, 16),
            (16, 32),
            (32, 64),
            (64, 128),
            (128, 256),
            (256, 300),
            (300, 300),
            (300, 300),
        ];
        for (min_secs, max_secs) in expected {
            let span_ms = (max_secs - min_secs) * 1000;
            let (least, _) = current.clone().on_attempt_failed(t0, temp_error(), 0);
            let (most, _) = current.clone().on_attempt_failed(t0, temp_error(), span_ms);
            assert_eq!(least.retry_delay, Some(seconds(min_secs)));
            assert_eq!(most.retry_delay, Some(seconds(max_secs)));
            current = least;
        }
    }

    #[test]
    fn b4_live_drop_waits_125_to_250_ms_and_failure_after_waits_2_to_4_s() {
        let t0 = Instant::now();
        let connected = Supervisor::start().on_connected(t0);
        let least = connected.clone().on_drop(t0 + seconds(1), temp_error(), 0);
        assert_eq!(least.state(), ConnectionState::Reconnecting);
        assert_eq!(least.retry_delay, Some(LIVE_DROP_MIN));
        let most = connected.on_drop(t0 + seconds(1), temp_error(), 125);
        assert_eq!(most.retry_delay, Some(LIVE_DROP_MAX));
        let at = t0 + seconds(2);
        let (failed_least, effect) = least.clone().on_attempt_failed(at, temp_error(), 0);
        assert_eq!(failed_least.retry_delay, Some(AFTER_LIVE_DROP_MIN));
        assert_eq!(effect, SupervisorEffect::None);
        let (failed_most, _) = least.on_attempt_failed(at, temp_error(), 2000);
        assert_eq!(failed_most.retry_delay, Some(AFTER_LIVE_DROP_MAX));
        let (next, _) = failed_least.on_attempt_failed(at, temp_error(), 0);
        assert_eq!(next.retry_delay, Some(seconds(4)));
    }

    #[test]
    fn b3_b139_b140_b141_idle_close_follows_one_ping_and_a_frame_resets_it() {
        let t0 = Instant::now();
        let connected = Supervisor::start().on_connected(t0);
        assert_eq!(connected.next_deadline(), Some(t0 + PING_AFTER_SILENCE));
        let (quiet, effect) = connected.clone().on_tick(t0 + seconds(9), 0);
        assert_eq!(quiet.state(), ConnectionState::Connected);
        assert_eq!(effect, SupervisorEffect::None);

        let (pinged, effect) = connected.clone().on_tick(t0 + PING_AFTER_SILENCE, 0);
        assert_eq!(pinged.state(), ConnectionState::Connected);
        assert_eq!(effect, SupervisorEffect::SendPing);
        assert_eq!(pinged.next_deadline(), Some(t0 + IDLE_CLOSE));
        let (still_waiting, effect) = pinged.clone().on_tick(t0 + seconds(14), 0);
        assert_eq!(still_waiting.state(), ConnectionState::Connected);
        assert_eq!(effect, SupervisorEffect::None);

        let (dropped, effect) = pinged.on_tick(t0 + IDLE_CLOSE, 0);
        assert_eq!(dropped.state(), ConnectionState::Reconnecting);
        assert_eq!(effect, SupervisorEffect::None);
        assert!(dropped.failure.is_some());
        assert_eq!(dropped.retry_delay, Some(LIVE_DROP_MIN));
        assert_eq!(
            dropped.next_deadline(),
            (t0 + IDLE_CLOSE).checked_add(LIVE_DROP_MIN)
        );

        let seen = connected.on_frame(t0 + seconds(14));
        assert_eq!(seen.next_deadline(), Some(t0 + seconds(24)));
        let (still, _) = seen.clone().on_tick(t0 + seconds(23), 0);
        assert_eq!(still.state(), ConnectionState::Connected);
        let (pinged_again, effect) = seen.clone().on_tick(t0 + seconds(24), 0);
        assert_eq!(pinged_again.state(), ConnectionState::Connected);
        assert_eq!(effect, SupervisorEffect::SendPing);
        let (dropped, _) = pinged_again.on_tick(t0 + seconds(29), 0);
        assert_eq!(dropped.state(), ConnectionState::Reconnecting);
    }

    #[test]
    fn b139_a_frame_after_a_ping_restarts_the_ping_wait() {
        let t0 = Instant::now();
        let connected = Supervisor::start().on_connected(t0);
        let (pinged, effect) = connected.on_tick(t0 + PING_AFTER_SILENCE, 0);
        assert_eq!(effect, SupervisorEffect::SendPing);
        let (seen, _) = pinged.clone().on_tick(t0 + seconds(11), 0);
        assert_eq!(seen.state(), ConnectionState::Connected);
        let seen = seen.on_frame(t0 + seconds(12));
        assert_eq!(
            seen.next_deadline(),
            Some(t0 + seconds(12) + PING_AFTER_SILENCE)
        );
        let (second, effect) = seen.on_tick(t0 + seconds(22), 0);
        assert_eq!(second.state(), ConnectionState::Connected);
        assert_eq!(effect, SupervisorEffect::SendPing);
    }

    #[test]
    fn b141_a39_late_wake_sends_a_ping_and_then_waits_the_guard() {
        let t0 = Instant::now();
        let connected = Supervisor::start().on_connected(t0);
        let (woke, effect) = connected.on_tick(t0 + seconds(30), 0);
        assert_eq!(woke.state(), ConnectionState::Connected);
        assert_eq!(effect, SupervisorEffect::SendPing);
        assert_eq!(woke.next_deadline(), Some(t0 + seconds(35)));
        let (still, effect) = woke.clone().on_tick(t0 + seconds(34), 0);
        assert_eq!(still.state(), ConnectionState::Connected);
        assert_eq!(effect, SupervisorEffect::None);
        let (dropped, effect) = woke.on_tick(t0 + seconds(35), 0);
        assert_eq!(dropped.state(), ConnectionState::Reconnecting);
        assert_eq!(effect, SupervisorEffect::None);
    }

    #[test]
    fn e47_no_answer_sends_no_second_ping_and_reconnects_after_the_guard() {
        let t0 = Instant::now();
        let connected = Supervisor::start().on_connected(t0);
        let (pinged, effect) = connected.on_tick(t0 + PING_AFTER_SILENCE, 0);
        assert_eq!(effect, SupervisorEffect::SendPing);
        let (waiting, effect) = pinged.clone().on_tick(t0 + seconds(13), 0);
        assert_eq!(waiting.state(), ConnectionState::Connected);
        assert_eq!(effect, SupervisorEffect::None);
        let (reconnecting, effect) = pinged.on_tick(t0 + IDLE_CLOSE, 0);
        assert_eq!(reconnecting.state(), ConnectionState::Reconnecting);
        assert_eq!(effect, SupervisorEffect::None);
        let retry_at = reconnecting.next_deadline().expect("retry deadline");
        let (retrying, effect) = reconnecting.on_tick(retry_at, 0);
        assert_eq!(retrying.state(), ConnectionState::Reconnecting);
        assert_eq!(effect, SupervisorEffect::StartAttempt);
    }

    #[test]
    fn b5_stable_connection_and_manual_retry_reset_the_delay() {
        let t0 = Instant::now();
        let mut current = Supervisor::start();
        for _ in 0..3 {
            current = current.on_attempt_failed(t0, temp_error(), 0).0;
        }
        assert_eq!(current.retry_delay, Some(seconds(4)));
        let connected = current.on_connected(t0);
        let early = connected.clone().on_drop(t0 + seconds(10), temp_error(), 0);
        let (early_failure, _) = early.on_attempt_failed(t0 + seconds(11), temp_error(), 0);
        assert_eq!(early_failure.retry_delay, Some(AFTER_LIVE_DROP_MIN));
        let (stable, effect) = connected
            .clone()
            .on_frame(t0 + seconds(21))
            .on_tick(t0 + STABLE_CONNECTION, 0);
        assert_eq!(stable.state(), ConnectionState::Connected);
        assert_eq!(effect, SupervisorEffect::None);
        let drop = stable.on_drop(t0 + seconds(31), temp_error(), 0);
        assert_eq!(drop.retry_delay, Some(LIVE_DROP_MIN));
        let (failed, _) = drop.on_attempt_failed(t0 + seconds(32), temp_error(), 0);
        assert_eq!(failed.retry_delay, Some(AFTER_LIVE_DROP_MIN));
        let (connecting, effect) = failed.on_manual_retry(t0 + seconds(33));
        assert_eq!(connecting.state(), ConnectionState::Connecting);
        assert_eq!(connecting.failure, None);
        assert_eq!(effect, SupervisorEffect::StartAttempt);
        let (first, _) = connecting.on_attempt_failed(t0 + seconds(34), temp_error(), 0);
        assert_eq!(first.retry_delay, Some(FIRST_FAILURE_MIN));
    }

    #[test]
    fn b6_b7_blocking_failure_stops_backoff_and_manual_retry_starts_connecting() {
        let t0 = Instant::now();
        let (failed, effect) = Supervisor::start().on_attempt_failed(t0, blocking_error(), 0);
        assert_eq!(failed.state(), ConnectionState::Failed);
        assert_eq!(failed.retry_delay, None);
        assert_eq!(failed.next_deadline(), None);
        assert_eq!(effect, SupervisorEffect::None);
        assert!(
            failed
                .failure
                .as_ref()
                .is_some_and(ClientError::is_blocking)
        );
        let (ticked, effect) = failed.clone().on_tick(t0 + seconds(600), 0);
        assert_eq!(ticked.state(), ConnectionState::Failed);
        assert_eq!(effect, SupervisorEffect::None);
        let (retried, effect) = failed.on_manual_retry(t0 + seconds(1));
        assert_eq!(retried.state(), ConnectionState::Connecting);
        assert_eq!(retried.failure, None);
        assert_eq!(effect, SupervisorEffect::StartAttempt);
        let connected = Supervisor::start().on_connected(t0);
        let (same, effect) = connected.on_manual_retry(t0);
        assert_eq!(same.state(), ConnectionState::Connected);
        assert_eq!(effect, SupervisorEffect::None);
        let temporary = ClientError::server(ErrorPayload::new(ErrorTag::Unavailable, "not ready"));
        let (waiting, _) = Supervisor::start().on_attempt_failed(t0, temporary, 0);
        assert_eq!(waiting.state(), ConnectionState::Reconnecting);
        let (due, effect) = waiting.clone().on_tick(t0 + FIRST_FAILURE_MIN, 0);
        assert_eq!(due.state(), ConnectionState::Reconnecting);
        assert_eq!(effect, SupervisorEffect::StartAttempt);
        assert_eq!(due.next_deadline(), None);
        let (not_due, effect) = waiting.on_tick(t0 + Duration::from_millis(999), 0);
        assert_eq!(not_due.next_deadline(), Some(t0 + FIRST_FAILURE_MIN));
        assert_eq!(effect, SupervisorEffect::None);
    }
}
