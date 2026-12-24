use super::*;
use raktar_core::{
    ATTEMPT_STATUS_CANCELLED, DeleteThread, RELEASE_WORKER_ACTION_KIND, THREAD_DELETED_EVENT,
    THREAD_EVENT_TYPES, THREAD_REACTIVATED_EVENT, THREAD_STATUS_CANCELLED, THREAD_STATUS_COMPLETED,
    decide_approval_request_pending, read_attempt_record,
};

#[test]
fn a2_a4_a5_a7_rebuild_from_event_text_equals_incremental_state() {
    let (mut state, mut texts) = recorded_base_state();
    let create = create_first_message_command("cmd-first", "evt-first", THREAD_ID);
    let decision = decide_create_thread_with_first_message(&state, &create).expect("create");
    state = apply_run_recorded(state, &decision, &mut texts);
    let ready = WorkspaceReady {
        command_id: "cmd-ready".to_string(),
        event_id: "evt-ready".to_string(),
        occurred_at: TIME_2.to_string(),
        run_id: RUN_ID.to_string(),
    };
    let decision = decide_workspace_ready(&state, &ready).expect("ready");
    state = apply_run_recorded(state, &decision, &mut texts);
    let started = TurnStarted {
        command_id: "cmd-start".to_string(),
        event_id: "evt-start".to_string(),
        occurred_at: TIME_2.to_string(),
        run_id: RUN_ID.to_string(),
        attempt_id: ATTEMPT_ID.to_string(),
        provider_conversation_id: Some("conversation-1".to_string()),
        steer_attempt_id: None,
        open_items: Vec::new(),
    };
    let decision = decide_turn_started(&state, &started).expect("started");
    state = apply_run_recorded(state, &decision, &mut texts);
    let pending_input = pending_command("cmd-pending", RUN_ID, "request-1", TIME_2);
    let decision = decide_approval_request_pending(&state, &pending_input).expect("pending");
    state = apply_run_recorded(state, &decision, &mut texts);
    let queued = send_command(
        "cmd-queued",
        "run-2",
        "attempt-run-2",
        DeliveryChoice::Queue,
    );
    let decision = decide_send_message(&state, &queued).expect("queued");
    state = apply_run_recorded(state, &decision, &mut texts);
    let stop = stop_command("cmd-stop", TIME_3);
    let decision = decide_stop_thread(&state, &stop).expect("stop");
    state = apply_run_recorded(state, &decision, &mut texts);
    let ended = TurnEnded {
        command_id: "cmd-end".to_string(),
        event_id: "evt-end".to_string(),
        occurred_at: TIME_3.to_string(),
        run_id: RUN_ID.to_string(),
        attempt_id: ATTEMPT_ID.to_string(),
        state: TurnEndState::Interrupted,
    };
    let decision = decide_turn_ended(&state, &ended).expect("ended");
    state = apply_run_recorded(state, &decision, &mut texts);
    let rebuilt = rebuild(&texts).expect("rebuild");
    assert_eq!(rebuilt, state);
    for event in texts {
        let event: raktar_messages::Event = raktar_messages::from_text(&event).expect("decode");
        if event.stream.starts_with(raktar_core::THREAD_STREAM_PREFIX) {
            assert!(
                THREAD_EVENT_TYPES.contains(&event.event_type.as_str()),
                "missing event type {}",
                event.event_type
            );
        }
    }
}

#[test]
fn a8_e15_rebuild_reactivation_equals_incremental_state() {
    let (mut state, mut texts) = recorded_base_state();
    let create = create_first_message_command("cmd-first", "evt-first", THREAD_ID);
    let decision = decide_create_thread_with_first_message(&state, &create).expect("create");
    state = apply_run_recorded(state, &decision, &mut texts);
    let ready = WorkspaceReady {
        command_id: "cmd-ready".to_string(),
        event_id: "evt-ready".to_string(),
        occurred_at: TIME_2.to_string(),
        run_id: RUN_ID.to_string(),
    };
    let decision = decide_workspace_ready(&state, &ready).expect("ready");
    state = apply_run_recorded(state, &decision, &mut texts);
    let started = TurnStarted {
        command_id: "cmd-start".to_string(),
        event_id: "evt-start".to_string(),
        occurred_at: TIME_2.to_string(),
        run_id: RUN_ID.to_string(),
        attempt_id: ATTEMPT_ID.to_string(),
        provider_conversation_id: None,
        steer_attempt_id: None,
        open_items: Vec::new(),
    };
    let decision = decide_turn_started(&state, &started).expect("started");
    state = apply_run_recorded(state, &decision, &mut texts);
    let ended = TurnEnded {
        command_id: "cmd-end".to_string(),
        event_id: "evt-end".to_string(),
        occurred_at: TIME_3.to_string(),
        run_id: RUN_ID.to_string(),
        attempt_id: ATTEMPT_ID.to_string(),
        state: TurnEndState::Completed,
    };
    let decision = decide_turn_ended(&state, &ended).expect("ended");
    state = apply_run_recorded(state, &decision, &mut texts);
    let retire = Command::RetireThread(raktar_core::RetireThread {
        command_id: "cmd-retire".to_string(),
        event_id: "evt-retire".to_string(),
        occurred_at: TIME_3.to_string(),
        thread_id: THREAD_ID.to_string(),
    });
    let decision = decide(&state, &retire).expect("retire");
    let mut next = state.clone();
    for event in &decision.events {
        next = apply(next, event).expect("apply retire");
        texts.push(to_text(event).expect("encode retire"));
    }
    let reactivate = SendMessage {
        command_id: "cmd-reactivate".to_string(),
        event_id: "evt-reactivate".to_string(),
        occurred_at: TIME_3.to_string(),
        thread_id: THREAD_ID.to_string(),
        message_id: "message-reactivate".to_string(),
        text: "Again".to_string(),
        delivery: DeliveryChoice::Automatic,
        run_id: "run-2".to_string(),
        attempt_id: "attempt-run-2".to_string(),
        message_id_exists: false,
        open_items: Vec::new(),
    };
    let decision = decide_send_message(&next, &reactivate).expect("reactivate");
    assert_eq!(decision.events[0].event_type, THREAD_REACTIVATED_EVENT);
    next = apply_run_recorded(next, &decision, &mut texts);
    let rebuilt = rebuild(&texts).expect("rebuild reactivation");
    assert_eq!(rebuilt, next);
    assert_eq!(
        next.thread(THREAD_ID).expect("thread").status,
        raktar_core::THREAD_STATUS_STARTING
    );
    assert_eq!(
        next.run("run-2").expect("run 2").status,
        raktar_core::THREAD_STATUS_STARTING
    );
    assert_eq!(
        next.run(RUN_ID).expect("run 1").status,
        THREAD_STATUS_COMPLETED
    );
}

#[test]
fn a2_spec09_b26_delete_cancels_active_run_attempt_turn_and_requests() {
    let state = running_state();
    let pending = decide_approval_request_pending(
        &state,
        &pending_command("cmd-pending", RUN_ID, "request-1", TIME_2),
    )
    .expect("pending");
    let state = apply_run(state, &pending);
    let command = Command::DeleteThread(DeleteThread {
        command_id: "cmd-delete".to_string(),
        event_id: "evt-delete".to_string(),
        occurred_at: TIME_3.to_string(),
        thread_id: THREAD_ID.to_string(),
        open_items: Vec::new(),
    });
    let decision = decide(&state, &command).expect("delete running thread");
    assert_eq!(decision.reply, raktar_core::Reply::ThreadDeleted);
    assert_eq!(decision.queued_actions.len(), 1);
    assert_eq!(decision.queued_actions[0].kind, RELEASE_WORKER_ACTION_KIND);
    let next = apply_decision(state, &decision);
    let run = next.run(RUN_ID).expect("run still readable");
    assert_eq!(run.status, THREAD_STATUS_CANCELLED);
    assert_eq!(run.completed_at.as_deref(), Some(TIME_3));
    let attempt = next.attempt(ATTEMPT_ID).expect("attempt");
    assert_eq!(attempt.status, ATTEMPT_STATUS_CANCELLED);
    assert_eq!(attempt.completed_at.as_deref(), Some(TIME_3));
    assert!(next.pending_request_mark(THREAD_ID).is_none());
    let thread = next.thread(THREAD_ID).expect("thread");
    assert_eq!(thread.deleted_at.as_deref(), Some(TIME_3));
    assert_eq!(thread.status, THREAD_STATUS_CANCELLED);
    let recorded_run = run_from_changes(&decision.read_model_changes, RUN_ID).expect("run record");
    assert_eq!(recorded_run.status, THREAD_STATUS_CANCELLED);
    let attempt_text = read_model_text(
        &decision.read_model_changes,
        raktar_core::ATTEMPT_RECORD_KIND,
        ATTEMPT_ID,
    )
    .expect("attempt record");
    assert_eq!(
        read_attempt_record(&attempt_text)
            .expect("decode attempt")
            .status,
        ATTEMPT_STATUS_CANCELLED
    );
    assert!(
        decision
            .events
            .iter()
            .any(|event| { event.event_type == THREAD_DELETED_EVENT })
    );
}

#[test]
fn a7_e9_delete_starting_run_cancels_turn_start_action() {
    let state = idle_thread_state();
    let (state, _) = send_message_state(state, "cmd-send", RUN_ID, DeliveryChoice::Automatic);
    let command = Command::DeleteThread(DeleteThread {
        command_id: "cmd-delete".to_string(),
        event_id: "evt-delete".to_string(),
        occurred_at: TIME_3.to_string(),
        thread_id: THREAD_ID.to_string(),
        open_items: Vec::new(),
    });
    let decision = decide(&state, &command).expect("delete starting thread");
    assert_eq!(
        decision.cancelled_action_ids,
        vec![format!("turn-start:{ATTEMPT_ID}")]
    );
    let next = apply_decision(state, &decision);
    assert_eq!(
        next.run(RUN_ID).expect("run").status,
        THREAD_STATUS_CANCELLED
    );
    assert_eq!(thread_status(&next), THREAD_STATUS_CANCELLED);
}

#[test]
fn a2_b18_spec09_b26_delete_cancels_all_runs_attempts_requests_and_waiting_actions() {
    let state = running_state();
    let (state, _) = send_message_state(state, "cmd-q1", "run-2", DeliveryChoice::Queue);
    let (state, _) = send_message_state(state, "cmd-q2", "run-3", DeliveryChoice::Queue);
    let stop = stop_command("cmd-stop", TIME_2);
    let stopped = decide_stop_thread(&state, &stop).expect("stop running");
    let state = apply_run(state, &stopped);
    let pending_input = pending_command("cmd-pending", RUN_ID, "request-1", TIME_2);
    let pending = decide_approval_request_pending(&state, &pending_input).expect("pending");
    let state = apply_run(state, &pending);
    assert_eq!(state.pending_request_count(THREAD_ID), 1);
    assert!(state.run("run-2").expect("run 2").on_hold);
    assert!(state.run("run-3").expect("run 3").on_hold);
    let command = Command::DeleteThread(DeleteThread {
        command_id: "cmd-delete".to_string(),
        event_id: "evt-delete".to_string(),
        occurred_at: TIME_3.to_string(),
        thread_id: THREAD_ID.to_string(),
        open_items: Vec::new(),
    });
    let decision = decide(&state, &command).expect("delete thread");
    assert_eq!(decision.reply, raktar_core::Reply::ThreadDeleted);
    assert!(decision.cancelled_action_ids.is_empty());
    assert_eq!(decision.queued_actions.len(), 1);
    assert_eq!(decision.queued_actions[0].kind, RELEASE_WORKER_ACTION_KIND);
    let next = apply_decision(state, &decision);
    for (run_id, attempt_id) in [
        (RUN_ID, ATTEMPT_ID),
        ("run-2", "attempt-run-2"),
        ("run-3", "attempt-run-3"),
    ] {
        let run = next.run(run_id).expect("run still readable");
        assert_eq!(run.status, THREAD_STATUS_CANCELLED);
        assert_eq!(run.completed_at.as_deref(), Some(TIME_3));
        assert!(run.queued_message.is_none());
        let attempt = next.attempt(attempt_id).expect("attempt still readable");
        assert_eq!(attempt.status, ATTEMPT_STATUS_CANCELLED);
        assert_eq!(attempt.completed_at.as_deref(), Some(TIME_3));
    }
    assert!(next.pending_request_mark(THREAD_ID).is_none());
    assert_eq!(next.pending_request_count(THREAD_ID), 0);
    assert_eq!(thread_status(&next), THREAD_STATUS_CANCELLED);
    let thread = next.thread(THREAD_ID).expect("thread");
    assert_eq!(thread.deleted_at.as_deref(), Some(TIME_3));
    assert!(
        decision
            .events
            .iter()
            .any(|event| event.event_type == THREAD_DELETED_EVENT)
    );
    assert!(
        decision
            .events
            .iter()
            .any(|event| event.event_type == raktar_core::APPROVAL_REQUEST_ENDED_EVENT)
    );
}

fn apply_decision(state: DecisionState, decision: &raktar_core::Decision) -> DecisionState {
    let mut next = state;
    for event in &decision.events {
        next = apply(next, event).expect("apply decision");
    }
    next
}
