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
