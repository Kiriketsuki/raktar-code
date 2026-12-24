use std::time::Duration;

use jiff::Timestamp;
use raktar_client::{EmergencyStopOutcome, EmergencyStopReply, StopThreadReply};
use raktar_wire::{ErrorPayload, ErrorTag};
use serde_json::{Map, json};

use super::*;
use crate::notices::NoticeKind;

fn ts(secs: i64) -> Timestamp {
    Timestamp::from_millisecond(secs * 1_000).expect("timestamp")
}

fn at(mono_ms: u64, wall_secs: i64) -> StopClock {
    StopClock {
        mono: Duration::from_millis(mono_ms),
        wall: ts(wall_secs),
    }
}

fn step(model: StopModel, clock: StopClock, input: StopInput) -> (StopModel, Vec<StopOutput>) {
    model.step(StopEvent { at: clock, input })
}

fn running_run(run_id: &str) -> PresentedRun {
    PresentedRun::from_raw(run_id, "running", None, false)
}

fn ready_in_thread(thread_id: &str, run_id: &str) -> StopModel {
    let clock = at(0, 0);
    let (model, _) = step(
        StopModel::new(),
        clock,
        StopInput::Connection {
            state: ConnectionState::Connected,
        },
    );
    let (model, _) = step(
        model,
        clock,
        StopInput::RunChanged {
            thread_id: thread_id.to_string(),
            run: Some(running_run(run_id)),
        },
    );
    model
}

fn press(thread_id: &str, run_id: &str, command_id: &str) -> StopInput {
    StopInput::Press {
        thread_id: thread_id.to_string(),
        run_id: run_id.to_string(),
        command_id: command_id.to_string(),
    }
}

fn emergency_press(thread_id: &str, run_id: &str, command_id: &str) -> StopInput {
    StopInput::EmergencyPress {
        thread_id: thread_id.to_string(),
        run_id: run_id.to_string(),
        command_id: command_id.to_string(),
    }
}

fn unanswered(thread_id: &str, run_id: &str) -> StopModel {
    let (model, _) = step(
        ready_in_thread(thread_id, run_id),
        at(0, 0),
        press(thread_id, run_id, "stop-1"),
    );
    let (model, _) = step(model, at(10_000, 10), StopInput::Tick);
    model
}

#[test]
fn b46_next_tick_is_one_second_and_none_without_a_line() {
    assert_eq!(StopModel::new().next_tick_in("t1"), None);
    let (model, _) = step(
        ready_in_thread("t1", "r1"),
        at(0, 0),
        press("t1", "r1", "c1"),
    );
    assert_eq!(model.next_tick_in("t1"), Some(Duration::from_secs(1)));
    let (model, _) = step(model, at(400, 0), StopInput::Tick);
    assert_eq!(model.next_tick_in("t1"), Some(Duration::from_millis(600)));
    let (model, _) = step(model, at(1_000, 1), StopInput::Tick);
    assert_eq!(model.next_tick_in("t1"), Some(Duration::from_secs(1)));
    let (model, _) = step(
        model,
        at(2_000, 2),
        StopInput::RunChanged {
            thread_id: "t1".to_string(),
            run: Some(PresentedRun::from_raw("r1", "interrupted", None, false)),
        },
    );
    assert_eq!(model.next_tick_in("t1"), None);
}

#[test]
fn b46_presented_run_reads_stop_time_and_hold_from_projection() {
    let projection = json!({
        "runs": [
            {
                "run_id": "r1",
                "status": "running",
                "stop_requested_at": "1970-01-01T00:00:05Z",
                "on_hold": false
            },
            {"run_id": "r2", "status": "queued", "on_hold": true}
        ]
    });
    let running = presented_run_from_projection("r1", "running", Some(&projection));
    assert_eq!(running.stop_requested_at, Some(ts(5)));
    assert!(running.is_active());
    let held = presented_run_from_projection("r2", "queued", Some(&projection));
    assert!(held.on_hold && !held.is_active());
    let missing = presented_run_from_projection("r9", "starting", Some(&projection));
    assert_eq!(missing.stop_requested_at, None);
    assert!(missing.is_active());
    let unknown = presented_run_from_projection("r1", "future-state", Some(&projection));
    assert_eq!(unknown.status, None);
    assert!(!unknown.is_active());
}

#[test]
fn a14_b20_b22_b46_press_shows_pending_line_then_unanswered_after_ten_seconds() {
    let (model, outputs) = step(
        ready_in_thread("t1", "r1"),
        at(0, 0),
        press("t1", "r1", "c1"),
    );
    assert_eq!(
        outputs,
        vec![StopOutput::SendStop {
            thread_id: "t1".to_string(),
            command_id: "c1".to_string(),
        }]
    );
    let line = model.line("t1").expect("line");
    assert_eq!(line.phase, StopLinePhase::Pending);
    assert_eq!(line.seconds, 0);
    assert!(!line.is_unanswered());
    assert_eq!(line.accessible_label, stop_texts::STOP_LINE_PENDING_ARIA);
    let (model, outputs) = step(model, at(9_000, 9), StopInput::Tick);
    assert!(outputs.is_empty());
    let line9 = model.line("t1").expect("line");
    assert_eq!(line9.seconds, 9);
    assert!(!line9.is_unanswered());
    let (model, outputs) = step(model, at(10_000, 10), StopInput::Tick);
    let line10 = model.line("t1").expect("line");
    assert_eq!(line10.phase, StopLinePhase::Unanswered);
    assert_eq!(
        line10.accessible_label,
        stop_texts::STOP_LINE_UNANSWERED_ARIA
    );
    assert!(line10.emergency_enabled && line10.is_unanswered());
    assert_eq!(
        outputs,
        vec![StopOutput::AnnounceUnanswered {
            thread_id: "t1".to_string(),
            run_id: "r1".to_string(),
            text: stop_texts::STOP_LINE_UNANSWERED_ARIA,
        }]
    );
    let (model, outputs) = step(model, at(11_000, 11), StopInput::Tick);
    let line11 = model.line("t1").expect("line");
    assert_eq!(line11.seconds, 11);
    assert_eq!(line11.accessible_label, line10.accessible_label);
    assert!(outputs.is_empty());
}

#[test]
fn a17_b20_second_stop_after_timeout_sends_new_command_and_restarts_line() {
    let model = unanswered("t1", "r1");
    let (model, outputs) = step(model, at(12_000, 12), press("t1", "r1", "c2"));
    assert_eq!(
        outputs,
        vec![StopOutput::SendStop {
            thread_id: "t1".to_string(),
            command_id: "c2".to_string(),
        }]
    );
    let line = model.line("t1").expect("line");
    assert_eq!(line.phase, StopLinePhase::Pending);
    assert_eq!(line.seconds, 0);
    assert!(!line.is_unanswered());
    let (model, outputs) = step(model, at(13_000, 13), press("t1", "r1", "c3"));
    assert!(outputs.is_empty());
    assert_eq!(model.line("t1").expect("line").seconds, 1);
    let (model, outputs) = step(model, at(21_999, 21), StopInput::Tick);
    assert!(!model.line("t1").expect("line").is_unanswered());
    assert!(outputs.is_empty());
    let (model, outputs) = step(model, at(22_000, 22), StopInput::Tick);
    assert!(model.line("t1").expect("line").is_unanswered());
    assert_eq!(outputs.len(), 1);
}

#[test]
fn b20_failed_stop_ends_pending_and_shows_notice_with_reason() {
    let (model, _) = step(
        ready_in_thread("t1", "r1"),
        at(0, 0),
        press("t1", "r1", "c1"),
    );
    let (model, outputs) = step(
        model,
        at(1_000, 1),
        StopInput::StopReply {
            command_id: "c1".to_string(),
            outcome: StopReplyOutcome::Refused {
                reason: "missing the right to stop".to_string(),
            },
        },
    );
    assert!(model.line("t1").is_none());
    assert_eq!(
        outputs,
        vec![StopOutput::Notice(StopNotice {
            id: stop_texts::STOP_FAILED_NOTICE_ID,
            kind: NoticeKind::Error,
            text: stop_texts::stop_failed_notice_text("missing the right to stop"),
        })]
    );
    assert!(matches!(
        model.composer_button("t1", false),
        ComposerButton::Stop { enabled: true, .. }
    ));
    let (model, outputs) = step(model, at(2_000, 2), press("t1", "r1", "c2"));
    assert_eq!(outputs.len(), 1);
    let (model, outputs) = step(
        model,
        at(3_000, 3),
        StopInput::StopReply {
            command_id: "c1".to_string(),
            outcome: StopReplyOutcome::Refused {
                reason: "late".to_string(),
            },
        },
    );
    assert!(outputs.is_empty());
    assert!(model.line("t1").is_some());
}

#[test]
fn b20_lost_reply_keeps_pending_until_run_data_decides() {
    let (model, _) = step(
        ready_in_thread("t1", "r1"),
        at(0, 0),
        press("t1", "r1", "c1"),
    );
    let (model, outputs) = step(
        model,
        at(1_000, 1),
        StopInput::StopReply {
            command_id: "c1".to_string(),
            outcome: StopReplyOutcome::LostWithConnection,
        },
    );
    assert!(outputs.is_empty());
    assert!(model.line("t1").is_some());
    let (model, _) = step(
        model,
        at(2_000, 2),
        StopInput::RunChanged {
            thread_id: "t1".to_string(),
            run: Some(PresentedRun::from_raw("r1", "interrupted", None, false)),
        },
    );
    assert!(model.line("t1").is_none());
}

#[test]
fn b46_line_counts_per_thread_and_late_reply_does_not_change_other_thread() {
    let (model, _) = step(
        ready_in_thread("t1", "r1"),
        at(0, 0),
        press("t1", "r1", "c1"),
    );
    let (model, _) = step(
        model,
        at(1_000, 1),
        StopInput::RunChanged {
            thread_id: "t2".to_string(),
            run: Some(running_run("r2")),
        },
    );
    let (model, _) = step(model, at(1_000, 1), press("t2", "r2", "c2"));
    let (model, _) = step(model, at(5_000, 5), StopInput::Tick);
    assert_eq!(model.line("t1").expect("t1").seconds, 5);
    assert_eq!(model.line("t2").expect("t2").seconds, 4);
    let (model, _) = step(model, at(8_000, 8), StopInput::Tick);
    assert_eq!(model.line("t1").expect("t1").seconds, 8);
    let (model, _) = step(
        model,
        at(9_000, 9),
        StopInput::StopReply {
            command_id: "c1".to_string(),
            outcome: StopReplyOutcome::Refused {
                reason: "no".to_string(),
            },
        },
    );
    assert!(model.line("t1").is_none());
    assert_eq!(model.line("t2").expect("t2").seconds, 8);
}

#[test]
fn b20_b46_restart_counts_from_stop_requested_and_never_shows_emergency_early() {
    let (model, _) = step(
        StopModel::new(),
        at(0, 8),
        StopInput::Connection {
            state: ConnectionState::Connected,
        },
    );
    let (model, _) = step(
        model,
        at(0, 8),
        StopInput::RunChanged {
            thread_id: "t1".to_string(),
            run: Some(PresentedRun::from_raw(
                "r1",
                "running",
                Some("1970-01-01T00:00:05Z"),
                false,
            )),
        },
    );
    let line = model.line("t1").expect("line");
    assert_eq!(line.seconds, 3);
    assert_eq!(line.phase, StopLinePhase::Pending);
    let (model, _) = step(model, at(5_000, 13), StopInput::Tick);
    assert!(!model.line("t1").expect("line").is_unanswered());
    let (model, _) = step(model, at(7_000, 15), StopInput::Tick);
    assert_eq!(model.line("t1").expect("line").seconds, 10);
    assert!(!model.line("t1").expect("line").is_unanswered());
    let (model, _) = step(model, at(10_000, 18), StopInput::Tick);
    assert!(model.line("t1").expect("line").is_unanswered());
}

#[test]
fn b20_b46_clock_behind_never_gives_negative_time_or_early_emergency() {
    let (model, _) = step(
        StopModel::new(),
        at(0, 0),
        StopInput::Connection {
            state: ConnectionState::Connected,
        },
    );
    let (model, _) = step(
        model,
        at(0, 0),
        StopInput::RunChanged {
            thread_id: "t1".to_string(),
            run: Some(PresentedRun::from_raw(
                "r1",
                "running",
                Some("1970-01-01T00:16:40Z"),
                false,
            )),
        },
    );
    assert_eq!(model.line("t1").expect("line").seconds, 0);
    let (model, _) = step(model, at(9_000, 0), StopInput::Tick);
    assert_eq!(model.line("t1").expect("line").seconds, 9);
    assert!(!model.line("t1").expect("line").is_unanswered());
    let (model, _) = step(model, at(10_000, 0), StopInput::Tick);
    let line = model.line("t1").expect("line");
    assert_eq!(line.seconds, 10);
    assert!(line.is_unanswered());
}

#[test]
fn b20_own_stop_echo_keeps_press_clock_and_new_request_time_restarts_line() {
    let (model, _) = step(
        ready_in_thread("t1", "r1"),
        at(0, 0),
        press("t1", "r1", "c1"),
    );
    let (model, _) = step(
        model,
        at(2_000, 2),
        StopInput::RunChanged {
            thread_id: "t1".to_string(),
            run: Some(PresentedRun::from_raw(
                "r1",
                "running",
                Some("1970-01-01T00:00:02Z"),
                false,
            )),
        },
    );
    let (model, _) = step(model, at(10_000, 10), StopInput::Tick);
    assert!(model.line("t1").expect("line").is_unanswered());
    let (model, _) = step(
        model,
        at(12_000, 20),
        StopInput::RunChanged {
            thread_id: "t1".to_string(),
            run: Some(PresentedRun::from_raw(
                "r1",
                "running",
                Some("1970-01-01T00:00:20Z"),
                false,
            )),
        },
    );
    let line = model.line("t1").expect("line");
    assert_eq!(line.seconds, 0);
    assert!(!line.is_unanswered());
    let (model, _) = step(model, at(22_000, 30), StopInput::Tick);
    assert!(model.line("t1").expect("line").is_unanswered());
}

#[test]
fn a6_b23_b27_emergency_press_uses_line_run_and_is_busy_until_reply() {
    let (model, outputs) = step(
        unanswered("t1", "r1"),
        at(11_000, 11),
        emergency_press("t1", "r0", "e0"),
    );
    assert!(outputs.is_empty());
    let (model, outputs) = step(model, at(11_000, 11), emergency_press("t1", "r1", "e1"));
    assert_eq!(
        outputs,
        vec![StopOutput::SendEmergencyStop {
            thread_id: "t1".to_string(),
            run_id: "r1".to_string(),
            command_id: "e1".to_string(),
        }]
    );
    let line = model.line("t1").expect("line");
    assert!(line.emergency_busy && !line.emergency_enabled);
    let (model, outputs) = step(model, at(12_000, 12), emergency_press("t1", "r1", "e2"));
    assert!(outputs.is_empty());
    let (model, outputs) = step(
        model,
        at(12_000, 12),
        StopInput::EmergencyReply {
            thread_id: "t1".to_string(),
            run_id: "r1".to_string(),
            command_id: "wrong".to_string(),
            outcome: EmergencyReplyOutcome::Reply(Ok(EmergencyStopOutcome::Released)),
        },
    );
    assert!(outputs.is_empty());
    assert!(model.line("t1").expect("line").emergency_busy);
    let (model, outputs) = step(
        model,
        at(13_000, 13),
        StopInput::EmergencyReply {
            thread_id: "t1".to_string(),
            run_id: "r1".to_string(),
            command_id: "e1".to_string(),
            outcome: EmergencyReplyOutcome::Reply(Ok(EmergencyStopOutcome::Released)),
        },
    );
    assert_eq!(
        outputs,
        vec![StopOutput::Notice(StopNotice {
            id: stop_texts::EMERGENCY_OUTCOME_NOTICE_ID,
            kind: NoticeKind::Info,
            text: stop_texts::EMERGENCY_RELEASED_TEXT.to_string(),
        })]
    );
    assert!(!model.line("t1").expect("line").emergency_busy);
    let (model, _) = step(
        model,
        at(14_000, 14),
        StopInput::RunChanged {
            thread_id: "t1".to_string(),
            run: Some(PresentedRun::from_raw("r1", "interrupted", None, false)),
        },
    );
    assert!(model.line("t1").is_none());
}

#[test]
fn a6_b25_b26_emergency_outcomes_have_own_texts() {
    let cases = [
        (
            EmergencyStopOutcome::Released,
            stop_texts::EMERGENCY_RELEASED_TEXT,
            NoticeKind::Info,
        ),
        (
            EmergencyStopOutcome::Releasing,
            stop_texts::EMERGENCY_RELEASING_TEXT,
            NoticeKind::Warning,
        ),
        (
            EmergencyStopOutcome::Killed,
            stop_texts::EMERGENCY_KILLED_TEXT,
            NoticeKind::Info,
        ),
    ];
    for (outcome, text, kind) in cases {
        let model = unanswered("t1", "r1");
        let (model, _) = step(model, at(11_000, 11), emergency_press("t1", "r1", "e1"));
        let (model, outputs) = step(
            model,
            at(12_000, 12),
            StopInput::EmergencyReply {
                thread_id: "t1".to_string(),
                run_id: "r1".to_string(),
                command_id: "e1".to_string(),
                outcome: EmergencyReplyOutcome::Reply(Ok(outcome)),
            },
        );
        assert_eq!(
            outputs,
            vec![StopOutput::Notice(StopNotice {
                id: stop_texts::EMERGENCY_OUTCOME_NOTICE_ID,
                kind,
                text: text.to_string(),
            })]
        );
        assert!(model.line("t1").expect("line").emergency_enabled);
    }
}

#[test]
fn a6_b27_e8_e10_emergency_superseded_and_failure_give_notice_and_keep_line() {
    let model = unanswered("t1", "r1");
    let (model, _) = step(model, at(11_000, 11), emergency_press("t1", "r1", "e1"));
    let (model, outputs) = step(
        model,
        at(12_000, 12),
        StopInput::EmergencyReply {
            thread_id: "t1".to_string(),
            run_id: "r1".to_string(),
            command_id: "e1".to_string(),
            outcome: EmergencyReplyOutcome::Reply(Err(EmergencyStopFailure {
                superseded: true,
                reason: "the run is not the current target".to_string(),
            })),
        },
    );
    assert_eq!(
        outputs,
        vec![StopOutput::Notice(StopNotice {
            id: stop_texts::EMERGENCY_FAILED_NOTICE_ID,
            kind: NoticeKind::Error,
            text: stop_texts::EMERGENCY_SUPERSEDED_TEXT.to_string(),
        })]
    );
    let line = model.line("t1").expect("line");
    assert!(line.is_unanswered() && !line.emergency_busy && line.emergency_enabled);
    let (model, _) = step(model, at(13_000, 13), emergency_press("t1", "r1", "e2"));
    let (_, outputs) = step(
        model,
        at(14_000, 14),
        StopInput::EmergencyReply {
            thread_id: "t1".to_string(),
            run_id: "r1".to_string(),
            command_id: "e2".to_string(),
            outcome: EmergencyReplyOutcome::Reply(Err(EmergencyStopFailure {
                superseded: false,
                reason: "server failed".to_string(),
            })),
        },
    );
    assert_eq!(
        outputs,
        vec![StopOutput::Notice(StopNotice {
            id: stop_texts::EMERGENCY_FAILED_NOTICE_ID,
            kind: NoticeKind::Error,
            text: stop_texts::emergency_failed_notice_text("server failed"),
        })]
    );
}

#[test]
fn a6_b26_b27_a10_e17_no_command_while_connection_is_away() {
    let model = unanswered("t1", "r1");
    let (model, _) = step(
        model,
        at(11_000, 11),
        StopInput::Connection {
            state: ConnectionState::Reconnecting,
        },
    );
    let line = model.line("t1").expect("line");
    assert!(!line.emergency_enabled);
    assert_eq!(
        line.emergency_disabled_reason,
        Some(stop_texts::STOP_DISABLED_CONNECTION)
    );
    let (model, outputs) = step(model, at(11_000, 11), emergency_press("t1", "r1", "e1"));
    assert!(outputs.is_empty());
    let (model, outputs) = step(model, at(11_000, 11), press("t1", "r1", "c2"));
    assert!(outputs.is_empty());
    assert!(model.line("t1").expect("line").is_unanswered());
}

#[test]
fn a6_b27_b46_new_run_clears_old_stop_state_and_late_reply_changes_nothing() {
    let model = unanswered("t1", "r1");
    let (model, _) = step(
        model,
        at(11_000, 11),
        StopInput::RunChanged {
            thread_id: "t1".to_string(),
            run: Some(running_run("r2")),
        },
    );
    assert!(model.line("t1").is_none());
    let (model, outputs) = step(model, at(11_000, 11), emergency_press("t1", "r1", "e1"));
    assert!(outputs.is_empty());
    let (model, outputs) = step(model, at(11_000, 11), press("t1", "r1", "c2"));
    assert!(outputs.is_empty());
    let (model, outputs) = step(model, at(12_000, 12), press("t1", "r2", "c3"));
    assert_eq!(
        outputs,
        vec![StopOutput::SendStop {
            thread_id: "t1".to_string(),
            command_id: "c3".to_string(),
        }]
    );
    let (_, outputs) = step(
        model,
        at(13_000, 13),
        StopInput::EmergencyReply {
            thread_id: "t1".to_string(),
            run_id: "r1".to_string(),
            command_id: "e1".to_string(),
            outcome: EmergencyReplyOutcome::Reply(Ok(EmergencyStopOutcome::Released)),
        },
    );
    assert!(outputs.is_empty());
}

#[test]
fn b20_refused_second_stop_ignores_old_stop_time_until_a_new_time_arrives() {
    let (model, _) = step(
        ready_in_thread("t1", "r1"),
        at(0, 0),
        press("t1", "r1", "c1"),
    );
    let (model, _) = step(model, at(10_000, 10), StopInput::Tick);
    let old_time = PresentedRun::from_raw("r1", "running", Some("1970-01-01T00:00:10Z"), false);
    let (model, _) = step(
        model,
        at(10_000, 10),
        StopInput::RunChanged {
            thread_id: "t1".to_string(),
            run: Some(old_time.clone()),
        },
    );
    let (model, _) = step(model, at(12_000, 12), press("t1", "r1", "c2"));
    let (model, _) = step(
        model,
        at(13_000, 13),
        StopInput::StopReply {
            command_id: "c2".to_string(),
            outcome: StopReplyOutcome::Refused {
                reason: "no".to_string(),
            },
        },
    );
    assert!(model.line("t1").is_none());
    let (model, _) = step(
        model,
        at(14_000, 14),
        StopInput::RunChanged {
            thread_id: "t1".to_string(),
            run: Some(old_time),
        },
    );
    assert!(model.line("t1").is_none());
    assert!(matches!(
        model.composer_button("t1", false),
        ComposerButton::Stop { enabled: true, .. }
    ));
    let new_time = PresentedRun::from_raw("r1", "running", Some("1970-01-01T00:00:15Z"), false);
    let (model, _) = step(
        model,
        at(15_000, 15),
        StopInput::RunChanged {
            thread_id: "t1".to_string(),
            run: Some(new_time),
        },
    );
    assert!(model.line("t1").is_some());
    assert!(matches!(
        model.composer_button("t1", false),
        ComposerButton::Stop { enabled: false, .. }
    ));
}

#[test]
fn a1_a2_a7_10_b26_composer_shows_stop_only_for_active_run_and_no_text() {
    let model = ready_in_thread("t1", "r1");
    assert_eq!(model.composer_button("t1", true), ComposerButton::Send);
    assert_eq!(
        model.composer_button("t1", false),
        ComposerButton::Stop {
            run_id: "r1".to_string(),
            enabled: true,
            disabled_reason: None,
            pending: false,
        }
    );
    let active = ["queued", "preparing", "starting", "running"];
    for status in active {
        let run = PresentedRun::from_raw("r1", status, None, false);
        assert!(run.is_active());
    }
    let held = PresentedRun::from_raw("r1", "queued", None, true);
    assert!(!held.is_active());
    let ended = [
        "completed",
        "interrupted",
        "failed",
        "cancelled",
        "new-status",
    ];
    for status in ended {
        let run = PresentedRun::from_raw("r1", status, None, false);
        assert!(!run.is_active());
    }
    assert_eq!(
        model.composer_button("missing", false),
        ComposerButton::Send
    );
}

#[test]
fn a7_e17_b20_a10_pending_and_offline_disable_stop_and_send_no_command() {
    let (model, _) = step(
        ready_in_thread("t1", "r1"),
        at(0, 0),
        press("t1", "r1", "c1"),
    );
    assert_eq!(
        model.composer_button("t1", false),
        ComposerButton::Stop {
            run_id: "r1".to_string(),
            enabled: false,
            disabled_reason: Some(stop_texts::STOP_DISABLED_PENDING.to_string()),
            pending: true,
        }
    );
    let (model, outputs) = step(model, at(1_000, 1), press("t1", "r1", "c2"));
    assert!(outputs.is_empty());
    let (model, _) = step(model, at(10_000, 10), StopInput::Tick);
    assert!(matches!(
        model.composer_button("t1", false),
        ComposerButton::Stop { enabled: true, .. }
    ));
    let (model, _) = step(
        model,
        at(11_000, 11),
        StopInput::Connection {
            state: ConnectionState::Failed,
        },
    );
    assert_eq!(
        model.composer_button("t1", false),
        ComposerButton::Stop {
            run_id: "r1".to_string(),
            enabled: false,
            disabled_reason: Some(stop_texts::STOP_DISABLED_CONNECTION.to_string()),
            pending: false,
        }
    );
    let (_, outputs) = step(model, at(12_000, 12), press("t1", "r1", "c3"));
    assert!(outputs.is_empty());
}

#[test]
fn a6_e10_reply_mapping_keeps_refusal_lost_and_superseded_apart() {
    let mut details = Map::new();
    details.insert("reason".to_string(), json!("superseded"));
    let superseded = ClientError::server(
        ErrorPayload::new(ErrorTag::Conflict, "the run is not the current target")
            .with_details(details),
    );
    let transport = ClientError::transport(FailureReason::ConnectionBreak, "connection break");
    let runtime = ClientError::runtime("the connection client is not running");
    assert_eq!(
        stop_reply_outcome(Ok(StopThreadReply { cursor: 1 }), true),
        StopReplyOutcome::Accepted
    );
    assert_eq!(
        stop_reply_outcome(Err(superseded.clone()), true),
        StopReplyOutcome::Refused {
            reason: "the run is not the current target".to_string(),
        }
    );
    assert_eq!(
        stop_reply_outcome(Err(transport.clone()), false),
        StopReplyOutcome::LostWithConnection
    );
    assert_eq!(
        stop_reply_outcome(Err(transport.clone()), true),
        StopReplyOutcome::LostWithConnection
    );
    assert_eq!(
        stop_reply_outcome(Err(runtime), true),
        StopReplyOutcome::Refused {
            reason: "the connection client is not running".to_string(),
        }
    );
    assert_eq!(
        emergency_reply_outcome(
            Ok(EmergencyStopReply {
                cursor: 1,
                outcome: EmergencyStopOutcome::Released,
                shared_thread_ids: Vec::new(),
            }),
            true
        ),
        EmergencyReplyOutcome::Reply(Ok(EmergencyStopOutcome::Released))
    );
    assert_eq!(
        emergency_reply_outcome(Err(superseded), true),
        EmergencyReplyOutcome::Reply(Err(EmergencyStopFailure {
            superseded: true,
            reason: "the run is not the current target".to_string(),
        }))
    );
    assert_eq!(
        emergency_reply_outcome(Err(transport), true),
        EmergencyReplyOutcome::LostWithConnection
    );
}
