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
#[path = "supervisor_tests.rs"]
mod tests;
