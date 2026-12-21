use std::time::Duration;

use raktar_app::supervision::{
    CRASH_BACKOFF_MAX, CRASH_BACKOFF_START, ChildExit, EXIT_INCOMPATIBLE_DATABASE,
    EXIT_OWNED_STATE_HOME, FAILED_START_LIMIT, READINESS_TIMEOUT, RefusalKind, STOP_WAIT_TIMEOUT,
    ShutdownDecision, StartupFailureKind, Supervision, SupervisionEffect, SupervisionEvent,
    SupervisionState, shutdown_decision,
};

fn ms(value: u64) -> Duration {
    Duration::from_millis(value)
}

fn secs(value: u64) -> Duration {
    Duration::from_secs(value)
}

fn started(now: Duration) -> Supervision {
    let outcome = Supervision::idle().apply(now, SupervisionEvent::Start);
    assert_eq!(outcome.effects, vec![SupervisionEffect::LaunchServer]);
    outcome.supervision
}

fn long_tick(now: Duration, supervision: Supervision) -> Supervision {
    let outcome = supervision.apply(now, SupervisionEvent::Tick);
    assert_eq!(outcome.effects, vec![SupervisionEffect::LaunchServer]);
    outcome.supervision
}

#[test]
fn limits_match_the_spec() {
    let limits = std::hint::black_box((
        CRASH_BACKOFF_START,
        CRASH_BACKOFF_MAX,
        READINESS_TIMEOUT,
        STOP_WAIT_TIMEOUT,
        FAILED_START_LIMIT,
        EXIT_OWNED_STATE_HOME,
        EXIT_INCOMPATIBLE_DATABASE,
    ));
    assert_eq!(limits.0, ms(500));
    assert_eq!(limits.1, secs(10));
    assert_eq!(limits.2, secs(180));
    assert_eq!(limits.3, secs(5));
    assert_eq!(limits.4, 3);
    assert_eq!(limits.5, 10);
    assert_eq!(limits.6, 11);
}

#[test]
fn start_moves_idle_to_launching_and_requests_launch() {
    let outcome = Supervision::idle().apply(secs(2), SupervisionEvent::Start);
    assert_eq!(outcome.effects, vec![SupervisionEffect::LaunchServer]);
    assert_eq!(
        outcome.supervision.state(),
        &SupervisionState::Launching {
            started_at: secs(2),
            readiness_deadline: secs(182),
            timeout_reported: false,
        }
    );
    assert_eq!(outcome.supervision.failed_starts(), 0);
    assert_eq!(outcome.supervision.next_backoff(), CRASH_BACKOFF_START);
}

#[test]
fn start_outside_idle_does_nothing() {
    let launching = started(Duration::ZERO);
    let outcome = launching.apply(secs(1), SupervisionEvent::Start);
    assert_eq!(outcome.supervision, launching);
    assert!(outcome.effects.is_empty());
}

#[test]
fn readiness_moves_launching_to_running_only_after_report() {
    let launching = started(Duration::ZERO);
    let ticked = launching.apply(secs(100), SupervisionEvent::Tick);
    assert!(ticked.effects.is_empty());
    assert_eq!(ticked.supervision, started(Duration::ZERO));
    let ready = ticked
        .supervision
        .apply(secs(100), SupervisionEvent::ReadinessReported);
    assert!(ready.effects.is_empty());
    assert_eq!(ready.supervision.state(), &SupervisionState::Running);
}

#[test]
fn readiness_timeout_reports_once_and_keeps_waiting() {
    let launching = started(Duration::ZERO);
    let almost = launching.apply(secs(180) - ms(1), SupervisionEvent::Tick);
    assert!(almost.effects.is_empty());
    assert_eq!(almost.supervision, launching);
    let timed_out = launching.apply(secs(180), SupervisionEvent::Tick);
    assert_eq!(
        timed_out.effects,
        vec![SupervisionEffect::ReportStartupFailure(
            StartupFailureKind::ReadinessTimeout
        )]
    );
    assert!(matches!(
        timed_out.supervision.state(),
        SupervisionState::Launching {
            timeout_reported: true,
            ..
        }
    ));
    let again = timed_out
        .supervision
        .apply(secs(181), SupervisionEvent::Tick);
    assert!(again.effects.is_empty());
    assert_eq!(again.supervision, timed_out.supervision);
    let ready = timed_out
        .supervision
        .apply(secs(185), SupervisionEvent::ReadinessReported);
    assert_eq!(ready.supervision.state(), &SupervisionState::Running);
}

#[test]
fn migration_progress_extends_readiness_limit() {
    let launching = started(Duration::ZERO);
    let progress = launching.apply(secs(100), SupervisionEvent::MigrationProgress);
    assert!(progress.effects.is_empty());
    let still_waiting = progress
        .supervision
        .apply(secs(200), SupervisionEvent::Tick);
    assert!(still_waiting.effects.is_empty());
    assert!(matches!(
        still_waiting.supervision.state(),
        SupervisionState::Launching { .. }
    ));
    let timed_out = still_waiting
        .supervision
        .apply(secs(280), SupervisionEvent::Tick);
    assert_eq!(
        timed_out.effects,
        vec![SupervisionEffect::ReportStartupFailure(
            StartupFailureKind::ReadinessTimeout
        )]
    );
}

#[test]
fn early_exit_backoff_doubles_caps_and_reports_after_three() {
    let mut supervision = started(Duration::ZERO);
    let expected = [
        ms(500),
        ms(1_000),
        ms(2_000),
        ms(4_000),
        ms(8_000),
        ms(10_000),
        ms(10_000),
    ];
    let mut now = ms(1);
    let mut reports = 0;
    for (index, delay) in expected.into_iter().enumerate() {
        let exited = supervision.apply(now, SupervisionEvent::ChildExited(ChildExit::Code(1)));
        let expected_reports = if index == FAILED_START_LIMIT as usize - 1 {
            reports = 1;
            vec![SupervisionEffect::ReportStartupFailure(
                StartupFailureKind::RepeatedEarlyExit,
            )]
        } else {
            Vec::new()
        };
        assert_eq!(exited.effects, expected_reports, "exit {index}");
        assert_eq!(supervision.failed_starts(), index as u32);
        assert_eq!(
            exited.supervision.state(),
            &SupervisionState::RestartWaiting {
                retry_at: now + delay,
                delay,
            }
        );
        let before = exited
            .supervision
            .apply(now + delay - ms(1), SupervisionEvent::Tick);
        assert!(before.effects.is_empty());
        supervision = long_tick(now + delay, exited.supervision);
        now += delay + ms(10);
    }
    assert_eq!(reports, 1);
    assert_eq!(supervision.failed_starts(), expected.len() as u32);
}

#[test]
fn readiness_resets_backoff_and_failure_count() {
    let starting = started(Duration::ZERO);
    let first = starting
        .apply(ms(1), SupervisionEvent::ChildExited(ChildExit::Code(1)))
        .supervision;
    let launched = long_tick(ms(501), first);
    let second = launched
        .apply(ms(600), SupervisionEvent::ChildExited(ChildExit::Code(1)))
        .supervision;
    let launched = long_tick(ms(1_600), second);
    let ready = launched.apply(ms(1_700), SupervisionEvent::ReadinessReported);
    assert_eq!(ready.supervision.state(), &SupervisionState::Running);
    assert_eq!(ready.supervision.failed_starts(), 0);
    assert_eq!(ready.supervision.next_backoff(), CRASH_BACKOFF_START);
    let crashed = ready
        .supervision
        .apply(ms(2_000), SupervisionEvent::ChildExited(ChildExit::Code(1)));
    assert!(crashed.effects.is_empty());
    assert_eq!(
        crashed.supervision.state(),
        &SupervisionState::RestartWaiting {
            retry_at: ms(2_500),
            delay: ms(500),
        }
    );
    assert_eq!(crashed.supervision.failed_starts(), 0);
    assert_eq!(crashed.supervision.next_backoff(), CRASH_BACKOFF_START);
    let relaunched = long_tick(ms(2_500), crashed.supervision);
    let early = relaunched.apply(ms(2_600), SupervisionEvent::ChildExited(ChildExit::Code(1)));
    assert_eq!(early.supervision.failed_starts(), 1);
    assert_eq!(
        early.supervision.state(),
        &SupervisionState::RestartWaiting {
            retry_at: ms(3_100),
            delay: ms(500),
        }
    );
    assert_eq!(early.supervision.next_backoff(), ms(1_000));
}

#[test]
fn refusal_stops_automatic_restarts() {
    for (code, kind) in [
        (EXIT_OWNED_STATE_HOME, RefusalKind::OwnedStateHome),
        (
            EXIT_INCOMPATIBLE_DATABASE,
            RefusalKind::IncompatibleDatabase,
        ),
    ] {
        let launching = started(Duration::ZERO);
        let refused = launching.apply(ms(10), SupervisionEvent::ChildExited(ChildExit::Code(code)));
        assert_eq!(
            refused.supervision.state(),
            &SupervisionState::Refused { kind }
        );
        assert_eq!(
            refused.effects,
            vec![SupervisionEffect::ReportStartupRefusal(kind)]
        );
        let ticked = refused
            .supervision
            .apply(secs(1_000), SupervisionEvent::Tick);
        assert!(ticked.effects.is_empty());
        assert_eq!(ticked.supervision, refused.supervision);
        let quit = refused
            .supervision
            .apply(secs(1_001), SupervisionEvent::Quit);
        assert!(quit.effects.is_empty());
        assert_eq!(quit.supervision.state(), &SupervisionState::Idle);
    }
}

#[test]
fn kill_before_readiness_and_other_exits_are_early_exits() {
    for exit in [ChildExit::Killed, ChildExit::Code(1), ChildExit::Code(2)] {
        let launching = started(Duration::ZERO);
        let exited = launching.apply(ms(10), SupervisionEvent::ChildExited(exit));
        assert!(exited.effects.is_empty());
        assert_eq!(
            exited.supervision.state(),
            &SupervisionState::RestartWaiting {
                retry_at: ms(510),
                delay: ms(500),
            }
        );
    }
}

#[test]
fn quit_requests_stop_when_a_child_may_run() {
    for state in [started(Duration::ZERO), {
        let outcome = started(Duration::ZERO).apply(ms(1), SupervisionEvent::ReadinessReported);
        outcome.supervision
    }] {
        let quit = state.apply(secs(10), SupervisionEvent::Quit);
        assert_eq!(quit.supervision.state(), &SupervisionState::Idle);
        assert_eq!(
            quit.effects,
            vec![SupervisionEffect::StopServer {
                timeout: STOP_WAIT_TIMEOUT,
            }]
        );
    }
}

#[test]
fn quit_without_a_running_child_requests_no_stop() {
    let waiting = started(Duration::ZERO)
        .apply(ms(1), SupervisionEvent::ChildExited(ChildExit::Code(1)))
        .supervision;
    for state in [Supervision::idle(), waiting] {
        let quit = state.apply(secs(10), SupervisionEvent::Quit);
        assert_eq!(quit.supervision.state(), &SupervisionState::Idle);
        assert!(quit.effects.is_empty());
    }
}

#[test]
fn shutdown_waits_five_seconds_then_kills() {
    assert_eq!(
        shutdown_decision(Duration::ZERO, secs(5) - ms(1), STOP_WAIT_TIMEOUT),
        ShutdownDecision::KeepWaiting
    );
    assert_eq!(
        shutdown_decision(Duration::ZERO, secs(5), STOP_WAIT_TIMEOUT),
        ShutdownDecision::Kill
    );
    assert_eq!(
        shutdown_decision(secs(100), secs(105), STOP_WAIT_TIMEOUT),
        ShutdownDecision::Kill
    );
    assert_eq!(
        shutdown_decision(secs(100), ms(104_999), STOP_WAIT_TIMEOUT),
        ShutdownDecision::KeepWaiting
    );
    assert_eq!(
        shutdown_decision(Duration::ZERO, secs(1), ms(500)),
        ShutdownDecision::Kill
    );
}
