use super::*;
use raktar_core::{
    DeliveryChoice, MarkThreadUnread, SendMessage, StopThread, THREAD_STATUS_COMPLETED,
    THREAD_STATUS_INTERRUPTED, THREAD_STATUS_STARTING, THREAD_VISITED_EVENT, TurnEndState,
    TurnEnded, TurnStartFailed, TurnStarted, VisitThread, decide_send_message, decide_stop_thread,
    decide_turn_ended, decide_turn_start_failed, decide_turn_started,
};
use raktar_messages::FailureItem;

const FIRST_VISIT_BEFORE: &str = "2026-12-21T16:59:59.999Z";
const FINISH_VISIT_BEFORE: &str = "2026-12-21T17:59:59.999Z";

fn visit_command(command_id: &str, thread_id: &str, visit_time: &str) -> Command {
    Command::VisitThread(VisitThread {
        command_id: command_id.to_string(),
        event_id: format!("evt-{command_id}"),
        occurred_at: TIME_2.to_string(),
        thread_id: thread_id.to_string(),
        visit_time: visit_time.to_string(),
    })
}

fn mark_unread_command(command_id: &str, thread_id: &str) -> Command {
    Command::MarkThreadUnread(MarkThreadUnread {
        command_id: command_id.to_string(),
        event_id: format!("evt-{command_id}"),
        occurred_at: TIME_2.to_string(),
        thread_id: thread_id.to_string(),
    })
}

fn apply_events(mut state: DecisionState, events: &[Event]) -> DecisionState {
    for event in events {
        state = apply(state, event).expect("apply event");
    }
    state
}

fn send_first_message(state: DecisionState) -> (DecisionState, String, String) {
    let command = SendMessage {
        command_id: "cmd-send".to_string(),
        event_id: "evt-send".to_string(),
        occurred_at: TIME_2.to_string(),
        thread_id: THREAD_ID.to_string(),
        message_id: "message-1".to_string(),
        text: "Hello".to_string(),
        delivery: DeliveryChoice::Automatic,
        run_id: "run-1".to_string(),
        attempt_id: "attempt-1".to_string(),
        message_id_exists: false,
        open_items: Vec::new(),
    };
    let decision = decide_send_message(&state, &command).expect("send message");
    (
        apply_events(state, &decision.events),
        "run-1".to_string(),
        "attempt-1".to_string(),
    )
}

fn completed_state() -> DecisionState {
    let (state, _) = created_state("cmd-create");
    let (state, run_id, attempt_id) = send_first_message(state);
    let start = decide_turn_started(
        &state,
        &TurnStarted {
            command_id: "cmd-turn-start".to_string(),
            event_id: "evt-turn-start".to_string(),
            occurred_at: TIME_2.to_string(),
            run_id: run_id.clone(),
            attempt_id: attempt_id.clone(),
            provider_conversation_id: None,
            steer_attempt_id: None,
            open_items: Vec::new(),
        },
    )
    .expect("turn started");
    let state = apply_events(state, &start.events);
    let end = decide_turn_ended(
        &state,
        &TurnEnded {
            command_id: "cmd-turn-end".to_string(),
            event_id: "evt-turn-end".to_string(),
            occurred_at: TIME_3.to_string(),
            run_id,
            attempt_id,
            state: TurnEndState::Completed,
        },
    )
    .expect("turn ended");
    apply_events(state, &end.events)
}

fn failed_state() -> DecisionState {
    let (state, _) = created_state("cmd-create");
    let (state, run_id, attempt_id) = send_first_message(state);
    let failed = decide_turn_start_failed(
        &state,
        &TurnStartFailed {
            command_id: "cmd-turn-fail".to_string(),
            event_id: "evt-turn-fail".to_string(),
            occurred_at: TIME_3.to_string(),
            run_id,
            attempt_id,
            error: FailureItem {
                tag: "provider-error".to_string(),
                code: None,
                message: "failed".to_string(),
            },
        },
    )
    .expect("turn start failed");
    apply_events(state, &failed.events)
}

fn interrupted_state() -> DecisionState {
    let (state, _) = created_state("cmd-create");
    let (state, _, _) = send_first_message(state);
    let stop = decide_stop_thread(
        &state,
        &StopThread {
            command_id: "cmd-stop".to_string(),
            event_id: "evt-stop".to_string(),
            occurred_at: TIME_3.to_string(),
            thread_id: THREAD_ID.to_string(),
        },
    )
    .expect("stop thread");
    apply_events(state, &stop.events)
}

#[test]
fn b35_e13_a8_visit_thread_moves_last_visit_time_forward_only() {
    let (state, record) = created_state("cmd-create");
    let command = visit_command("cmd-visit", THREAD_ID, TIME_2);
    let decision = decide(&state, &command).expect("visit thread");
    let expected = ThreadRecord {
        last_visited_at: Some(TIME_2.to_string()),
        ..record.clone()
    };
    assert_eq!(decision.reply, Reply::ThreadVisited);
    assert_eq!(decision.events.len(), 1);
    assert_eq!(decision.events[0].event_type, THREAD_VISITED_EVENT);
    assert_eq!(decision.events[0].stream_position, 2);
    assert_eq!(
        ThreadRecord::from_value(decision.events[0].payload.clone()).expect("thread payload"),
        expected
    );
    assert_eq!(
        decision.read_model_changes,
        vec![put_change(
            THREAD_RECORD_KIND,
            THREAD_ID,
            to_text(&expected).expect("encode record")
        )]
    );
    let next = apply(state, &decision.events[0]).expect("apply visit");
    assert_eq!(next.thread(THREAD_ID), Some(&expected));
    assert_eq!(expected.updated_at, record.updated_at);

    for earlier in [TIME, TIME_2] {
        let command = visit_command("cmd-visit-not-later", THREAD_ID, earlier);
        let decision = decide(&next, &command).expect("visit not later");
        assert_eq!(decision.reply, Reply::ThreadVisited);
        assert!(decision.events.is_empty());
        assert!(decision.read_model_changes.is_empty());
        assert_eq!(next.thread(THREAD_ID), Some(&expected));
    }
    let later = "2026-12-21T17:00:00.001Z";
    let command = visit_command("cmd-visit-later", THREAD_ID, later);
    let decision = decide(&next, &command).expect("later visit");
    let after = apply_events(next, &decision.events);
    assert_eq!(
        after
            .thread(THREAD_ID)
            .expect("thread")
            .last_visited_at
            .as_deref(),
        Some(later)
    );
    let command = visit_command("cmd-visit-earlier", THREAD_ID, TIME_2);
    let decision = decide(&after, &command).expect("visit earlier");
    assert!(decision.events.is_empty());
}

#[test]
fn b35_a8_visit_time_newer_than_updated_at_moves_forward_only() {
    let (state, record) = created_state("cmd-create");
    let newer = TIME_3;
    assert!(newer > record.updated_at.as_str());
    let command = visit_command("cmd-visit-newer", THREAD_ID, newer);
    let decision = decide(&state, &command).expect("visit newer than updated_at");
    let visited = apply_events(state, &decision.events);
    let thread = visited.thread(THREAD_ID).expect("thread");
    assert_eq!(thread.last_visited_at.as_deref(), Some(newer));
    assert_eq!(thread.updated_at, record.updated_at);
    let earlier = visit_command("cmd-visit-older", THREAD_ID, TIME_2);
    let decision = decide(&visited, &earlier).expect("visit earlier");
    assert_eq!(decision.reply, Reply::ThreadVisited);
    assert!(decision.events.is_empty());
    assert_eq!(
        visited
            .thread(THREAD_ID)
            .expect("thread")
            .last_visited_at
            .as_deref(),
        Some(newer)
    );
}

#[test]
fn b37_b39_a8_visit_at_completed_at_clears_unread() {
    let completed = completed_state();
    let finish = completed
        .thread_runs(THREAD_ID)
        .into_iter()
        .find_map(|run| run.completed_at.clone())
        .expect("presented run finish time");
    assert_eq!(finish, TIME_3);
    let before = completed
        .thread(THREAD_ID)
        .expect("thread")
        .last_visited_at
        .clone()
        .expect("last visit before finish");
    assert!(finish.as_str() > before.as_str());
    let command = visit_command("cmd-visit-at-finish", THREAD_ID, &finish);
    let decision = decide(&completed, &command).expect("visit at finish time");
    let after = apply_events(completed, &decision.events);
    let last_visited_at = after
        .thread(THREAD_ID)
        .expect("thread")
        .last_visited_at
        .clone()
        .expect("last visit at finish");
    assert_eq!(last_visited_at, finish);
    assert!(finish <= last_visited_at);
}

#[test]
fn b40_b35_a8_mark_unread_sets_one_millisecond_before_finish_and_keeps_updated_time() {
    for (state, status) in [
        (completed_state(), THREAD_STATUS_COMPLETED),
        (failed_state(), raktar_core::THREAD_STATUS_FAILED),
    ] {
        let current = state.thread(THREAD_ID).expect("thread").clone();
        assert_eq!(current.status, status);
        assert_eq!(current.updated_at, TIME_3);
        let command = mark_unread_command("cmd-unread", THREAD_ID);
        let decision = decide(&state, &command).expect("mark thread unread");
        let expected = ThreadRecord {
            last_visited_at: Some(FINISH_VISIT_BEFORE.to_string()),
            ..current.clone()
        };
        assert_eq!(decision.reply, Reply::ThreadMarkedUnread);
        assert_eq!(decision.events.len(), 1);
        assert_eq!(decision.events[0].event_type, THREAD_VISITED_EVENT);
        assert_eq!(
            ThreadRecord::from_value(decision.events[0].payload.clone()).expect("payload"),
            expected
        );
        assert_eq!(
            decision.read_model_changes,
            vec![put_change(
                THREAD_RECORD_KIND,
                THREAD_ID,
                to_text(&expected).expect("encode record")
            )]
        );
        let next = apply(state, &decision.events[0]).expect("apply mark unread");
        assert_eq!(next.thread(THREAD_ID), Some(&expected));
        assert_eq!(expected.updated_at, current.updated_at);
        let visit = visit_command("cmd-visit-finish", THREAD_ID, TIME_3);
        let visit_decision = decide(&next, &visit).expect("visit at finish");
        let visited = apply_events(next, &visit_decision.events);
        assert_eq!(
            visited
                .thread(THREAD_ID)
                .expect("thread")
                .last_visited_at
                .as_deref(),
            Some(TIME_3)
        );
        let again = mark_unread_command("cmd-unread-again", THREAD_ID);
        let decision = decide(&visited, &again).expect("mark unread again");
        let after = apply_events(visited, &decision.events);
        assert_eq!(
            after
                .thread(THREAD_ID)
                .expect("thread")
                .last_visited_at
                .as_deref(),
            Some(FINISH_VISIT_BEFORE)
        );
    }
}

#[test]
fn b40_e14_a8_mark_unread_fails_without_presented_run_or_finish_time() {
    let (state, _) = created_state("cmd-create");
    let visit = visit_command("cmd-visit", THREAD_ID, TIME_2);
    let decision = decide(&state, &visit).expect("visit");
    let with_visit = apply_events(state, &decision.events);
    let error = decide(
        &with_visit,
        &mark_unread_command("cmd-unread-idle", THREAD_ID),
    )
    .expect_err("idle thread has no presented run");
    assert_eq!(error, CoreError::Thread(ThreadError::MarkUnreadUnavailable));
    assert_eq!(
        with_visit
            .thread(THREAD_ID)
            .expect("thread")
            .last_visited_at
            .as_deref(),
        Some(TIME_2)
    );

    let (state, _) = created_state("cmd-create");
    let (starting, _, _) = send_first_message(state);
    let before = starting.thread(THREAD_ID).expect("thread").clone();
    assert_eq!(before.status, THREAD_STATUS_STARTING);
    assert_eq!(before.last_visited_at.as_deref(), Some(FIRST_VISIT_BEFORE));
    let error = decide(
        &starting,
        &mark_unread_command("cmd-unread-starting", THREAD_ID),
    )
    .expect_err("starting run has no finish time");
    assert_eq!(error, CoreError::Thread(ThreadError::MarkUnreadUnavailable));
    assert_eq!(starting.thread(THREAD_ID), Some(&before));

    let interrupted = interrupted_state();
    let before = interrupted.thread(THREAD_ID).expect("thread").clone();
    assert_eq!(before.status, THREAD_STATUS_INTERRUPTED);
    let error = decide(
        &interrupted,
        &mark_unread_command("cmd-unread-interrupted", THREAD_ID),
    )
    .expect_err("interrupted run cannot be marked unread");
    assert_eq!(error, CoreError::Thread(ThreadError::MarkUnreadUnavailable));
    assert_eq!(interrupted.thread(THREAD_ID), Some(&before));
}

#[test]
fn e11_e12_a8_visit_thread_rejects_bad_time_and_missing_or_deleted_thread() {
    let (state, record) = created_state("cmd-create");
    for bad in [
        "",
        "not-a-time",
        "2026-12-21T16:00:00",
        "2026-12-21T16:00:00+00:00",
        "2026-12-21 16:00:00Z",
        "2026-13-21T16:00:00Z",
        "2026-12-21T16:00:00.Z",
    ] {
        let error = decide(&state, &visit_command("cmd-bad-time", THREAD_ID, bad))
            .expect_err("invalid visit time");
        assert_eq!(error, CoreError::Thread(ThreadError::InvalidVisitTime));
        assert_eq!(state.thread(THREAD_ID), Some(&record));
    }
    let missing = visit_command("cmd-visit-missing", "missing-thread", TIME_2);
    let error = decide(&state, &missing).expect_err("unknown thread");
    assert_eq!(error, CoreError::Thread(ThreadError::ThreadNotFound));

    let delete = delete_thread_command("cmd-delete", "evt-delete", THREAD_ID);
    let decision = decide(&state, &delete).expect("delete thread");
    let deleted = apply_events(state, &decision.events);
    let on_deleted = visit_command("cmd-visit-deleted", THREAD_ID, TIME_2);
    let error = decide(&deleted, &on_deleted).expect_err("deleted thread");
    assert_eq!(error, CoreError::Thread(ThreadError::ThreadNotFound));
    let unread_deleted = mark_unread_command("cmd-unread-deleted", THREAD_ID);
    let error = decide(&deleted, &unread_deleted).expect_err("deleted thread unread");
    assert_eq!(error, CoreError::Thread(ThreadError::ThreadNotFound));
}

#[test]
fn b41_b42_b43_a8_visit_commands_check_thread_and_command_id_limits() {
    let (state, _) = created_state("cmd-create");
    let limit = raktar_core::ID_MAX_LENGTH;
    let at_limit = "t".repeat(limit);
    let over_limit = "t".repeat(limit + 1);
    let padded = format!("  {at_limit}  ");
    let error = decide(&state, &visit_command("cmd-visit-limit", &at_limit, TIME_2))
        .expect_err("unknown thread at limit");
    assert_eq!(error, CoreError::Thread(ThreadError::ThreadNotFound));
    let error = decide(&state, &visit_command("cmd-visit-padded", &padded, TIME_2))
        .expect_err("unknown padded thread at limit");
    assert_eq!(error, CoreError::Thread(ThreadError::ThreadNotFound));
    for bad_id in [over_limit.as_str(), "   "] {
        let error = decide(&state, &visit_command("cmd-visit-bad-id", bad_id, TIME_2))
            .expect_err("bad thread id");
        assert_eq!(error, CoreError::Thread(ThreadError::InvalidId));
        let command = mark_unread_command("cmd-unread-bad-id", bad_id);
        let error = decide(&state, &command).expect_err("bad unread thread id");
        assert_eq!(error, CoreError::Thread(ThreadError::InvalidId));
    }
    let long_command_id = "c".repeat(limit + 1);
    let error = decide(&state, &visit_command(&long_command_id, THREAD_ID, TIME_2))
        .expect_err("long command id");
    assert_eq!(error, CoreError::Thread(ThreadError::InvalidId));
    let error = decide(&state, &mark_unread_command(&long_command_id, THREAD_ID))
        .expect_err("long unread command id");
    assert_eq!(error, CoreError::Thread(ThreadError::InvalidId));
    let error = decide(
        &state,
        &mark_unread_command("cmd-unread-missing", "missing-thread"),
    )
    .expect_err("unknown unread thread");
    assert_eq!(error, CoreError::Thread(ThreadError::ThreadNotFound));
}
