use super::*;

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
