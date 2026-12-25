use super::*;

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
            reason: None,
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
                reason: None,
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
            reason: None,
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
            reason: Some("server failed".to_string()),
        })]
    );
    let debug = format!("{outputs:?}");
    assert!(!debug.contains("server failed"));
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
