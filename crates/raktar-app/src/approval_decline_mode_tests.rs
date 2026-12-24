use std::collections::BTreeSet;

use raktar_client::PermissionMode;

use super::*;
use crate::permission_mode_view::{ModeCommandOutcome, ModeSendDecision, ThreadModeState};

const ENV_ID: &str = "env-1";
const THREAD_ONE: &str = "t1";
const THREAD_TWO: &str = "t2";
const MESSAGE_TEXT: &str = "Use plan B";

fn key(thread_id: &str) -> ThreadTextKey {
    ThreadTextKey::new(ENV_ID, thread_id)
}

fn live_visible(id: &str) -> PendingRequestSnapshot {
    PendingRequestSnapshot {
        request_id: id.to_string(),
        live: true,
        visible: true,
        other_answer_in_flight: false,
    }
}

fn id_maker() -> impl FnMut() -> Result<String, String> {
    let mut next = 0usize;
    move || {
        next += 1;
        Ok(format!("cmd-{next}"))
    }
}

fn start_input(
    pending_requests: Vec<PendingRequestSnapshot>,
    needs_mode_command: bool,
) -> DeclineStartInput {
    DeclineStartInput {
        key: key(THREAD_ONE),
        active_thread_id: Some(THREAD_ONE.to_string()),
        raw_text: MESSAGE_TEXT.to_string(),
        pending_requests,
        connection_ready: true,
        has_state_operate: true,
        needs_mode_command,
    }
}

fn set(ids: &[&str]) -> BTreeSet<String> {
    ids.iter().map(|id| (*id).to_string()).collect()
}

#[test]
fn d1_mode_command_with_new_request_during_command_declines_nothing_and_stops() {
    let mut machine = DeclineMachine::new();
    let mut make_id = id_maker();
    let input = start_input(vec![live_visible("req-1")], true);
    let started = machine.on_event(DeclineEvent::Start(input), &mut make_id);
    assert_eq!(
        started,
        vec![
            DeclineAction::EndHold {
                thread_id: THREAD_ONE.to_string(),
            },
            DeclineAction::FlushDraft {
                key: key(THREAD_ONE),
            },
        ]
    );
    assert!(machine.is_active());

    let _ = machine.on_event(
        DeclineEvent::PendingUpdated {
            key: key(THREAD_ONE),
            pending_ids: set(&["req-1", "req-2"]),
        },
        &mut make_id,
    );
    let after_mode = machine.on_event(
        DeclineEvent::ModeSucceeded {
            key: key(THREAD_ONE),
            current_pending: Some(set(&["req-1", "req-2"])),
            other_running: BTreeSet::new(),
            connection_ready: true,
            mode_change_pending: false,
        },
        &mut make_id,
    );
    assert_eq!(
        after_mode,
        vec![DeclineAction::PushNotice(DeclineNotice::NewRequestArrived)]
    );
    assert!(!machine.is_active());
}

#[test]
fn d1_mode_command_with_held_card_at_press_does_not_decline_held_card() {
    let mut machine = DeclineMachine::new();
    let mut make_id = id_maker();
    let held = PendingRequestSnapshot {
        request_id: "req-held".to_string(),
        live: true,
        visible: false,
        other_answer_in_flight: false,
    };
    let input = start_input(vec![live_visible("req-1"), held.clone()], true);
    let _ = machine.on_event(DeclineEvent::Start(input), &mut make_id);

    let after_mode = machine.on_event(
        DeclineEvent::ModeSucceeded {
            key: key(THREAD_ONE),
            current_pending: Some(set(&["req-1", "req-held"])),
            other_running: BTreeSet::new(),
            connection_ready: true,
            mode_change_pending: false,
        },
        &mut make_id,
    );
    assert_eq!(
        after_mode,
        vec![DeclineAction::SendDecline {
            command_id: "cmd-1".to_string(),
            thread_id: THREAD_ONE.to_string(),
            request_id: "req-1".to_string(),
        }]
    );
    let done = machine.on_event(
        DeclineEvent::AnswerFinished {
            command_id: "cmd-1".to_string(),
            outcome: DeclineOutcome::Accepted,
            other_running: BTreeSet::new(),
            connection_ready: true,
            mode_change_pending: false,
        },
        &mut make_id,
    );
    assert_eq!(
        done,
        vec![DeclineAction::SendMessage {
            key: key(THREAD_ONE),
            text: MESSAGE_TEXT.to_string(),
        }]
    );

    let only_held = start_input(vec![held], true);
    let _ = machine.on_event(DeclineEvent::Start(only_held), &mut make_id);
    let after_mode_only_held = machine.on_event(
        DeclineEvent::ModeSucceeded {
            key: key(THREAD_ONE),
            current_pending: Some(set(&["req-held"])),
            other_running: BTreeSet::new(),
            connection_ready: true,
            mode_change_pending: false,
        },
        &mut make_id,
    );
    assert_eq!(
        after_mode_only_held,
        vec![DeclineAction::SendMessage {
            key: key(THREAD_ONE),
            text: MESSAGE_TEXT.to_string(),
        }]
    );
}

#[test]
fn d1_mode_command_request_ended_during_command_gets_no_decline_and_message_goes() {
    let mut machine = DeclineMachine::new();
    let mut make_id = id_maker();
    let input = start_input(vec![live_visible("req-1")], true);
    let _ = machine.on_event(DeclineEvent::Start(input), &mut make_id);
    let after_mode = machine.on_event(
        DeclineEvent::ModeSucceeded {
            key: key(THREAD_ONE),
            current_pending: Some(BTreeSet::new()),
            other_running: BTreeSet::new(),
            connection_ready: true,
            mode_change_pending: false,
        },
        &mut make_id,
    );
    assert_eq!(
        after_mode,
        vec![DeclineAction::SendMessage {
            key: key(THREAD_ONE),
            text: MESSAGE_TEXT.to_string(),
        }]
    );
    assert!(!machine.is_active());
}

#[test]
fn d1_mode_command_failed_or_thread_changed_clears_list_for_next_send() {
    let mut machine = DeclineMachine::new();
    let mut make_id = id_maker();
    let input = start_input(vec![live_visible("req-1")], true);
    let _ = machine.on_event(DeclineEvent::Start(input), &mut make_id);
    let aborted = machine.on_event(
        DeclineEvent::ModeAborted {
            key: key(THREAD_ONE),
        },
        &mut make_id,
    );
    assert!(aborted.is_empty());
    assert!(!machine.is_active());

    let again = start_input(vec![live_visible("req-1")], true);
    let _ = machine.on_event(DeclineEvent::Start(again), &mut make_id);
    let switched = machine.on_event(
        DeclineEvent::ActiveThreadChanged {
            active_thread_id: Some(THREAD_TWO.to_string()),
        },
        &mut make_id,
    );
    assert!(switched.is_empty());
    assert!(!machine.is_active());

    let next_input = start_input(vec![live_visible("req-2")], false);
    let next_started = machine.on_event(DeclineEvent::Start(next_input), &mut make_id);
    assert_eq!(
        next_started,
        vec![
            DeclineAction::EndHold {
                thread_id: THREAD_ONE.to_string(),
            },
            DeclineAction::FlushDraft {
                key: key(THREAD_ONE),
            },
            DeclineAction::SendDecline {
                command_id: "cmd-1".to_string(),
                thread_id: THREAD_ONE.to_string(),
                request_id: "req-2".to_string(),
            },
        ]
    );
}

#[test]
fn s1_other_answer_in_flight_at_press_blocks_before_waiting_mode() {
    let mut machine = DeclineMachine::new();
    let mut make_id = id_maker();
    let busy = PendingRequestSnapshot {
        request_id: "req-1".to_string(),
        live: true,
        visible: true,
        other_answer_in_flight: true,
    };
    let input = start_input(vec![busy], true);
    let actions = machine.on_event(DeclineEvent::Start(input), &mut make_id);
    assert_eq!(
        actions,
        vec![
            DeclineAction::EndHold {
                thread_id: THREAD_ONE.to_string(),
            },
            DeclineAction::PushNotice(DeclineNotice::OtherAnswerInFlight),
        ]
    );
    assert!(!machine.is_active());
    assert!(!machine.is_waiting_mode());
}

#[test]
fn s1_missing_right_or_disconnected_blocks_before_waiting_mode() {
    let mut machine = DeclineMachine::new();
    let mut make_id = id_maker();
    let mut no_right = start_input(vec![live_visible("req-1")], true);
    no_right.has_state_operate = false;
    let first = machine.on_event(DeclineEvent::Start(no_right), &mut make_id);
    assert_eq!(
        first,
        vec![
            DeclineAction::EndHold {
                thread_id: THREAD_ONE.to_string(),
            },
            DeclineAction::PushNotice(DeclineNotice::AnswerFailed {
                reason: APPROVAL_MISSING_RIGHT_REASON.to_string(),
            }),
        ]
    );
    assert!(!machine.is_waiting_mode());

    let mut offline = start_input(vec![live_visible("req-1")], true);
    offline.connection_ready = false;
    let second = machine.on_event(DeclineEvent::Start(offline), &mut make_id);
    assert_eq!(
        second,
        vec![
            DeclineAction::EndHold {
                thread_id: THREAD_ONE.to_string(),
            },
            DeclineAction::PushNotice(DeclineNotice::ConnectionLost {
                reason: APPROVAL_CONNECTION_NOT_READY_REASON.to_string(),
            }),
        ]
    );
    assert!(!machine.is_waiting_mode());
}

#[test]
fn s2_mode_change_pending_before_send_stops_message_and_shows_notice() {
    let mut machine = DeclineMachine::new();
    let mut make_id = id_maker();
    let input = start_input(vec![live_visible("req-1")], false);
    let _ = machine.on_event(DeclineEvent::Start(input), &mut make_id);
    let done = machine.on_event(
        DeclineEvent::AnswerFinished {
            command_id: "cmd-1".to_string(),
            outcome: DeclineOutcome::Accepted,
            other_running: BTreeSet::new(),
            connection_ready: true,
            mode_change_pending: true,
        },
        &mut make_id,
    );
    assert_eq!(
        done,
        vec![DeclineAction::PushNotice(DeclineNotice::ModeChanged)]
    );
    assert!(!machine.is_active());
}

#[test]
fn s3_leave_a_to_b_and_return_to_a_drops_send_without_second_mode_command() {
    let mut state = ThreadModeState::new(THREAD_ONE, PermissionMode::Unrestricted, 1);
    state.choose_mode(PermissionMode::AskFirst);
    assert!(matches!(
        state.begin_send("c1".to_string()),
        ModeSendDecision::StartModeCommand(_)
    ));
    state.on_thread_left();
    // Another client changed the server mode to AcceptEdits at a newer order.
    state.apply_thread_mode(PermissionMode::AcceptEdits, 5);
    let outcome = state.on_command_finished("c1", Ok(()), Some(THREAD_ONE), 3, "c2".to_string());
    assert_eq!(outcome, ModeCommandOutcome::DroppedWrongThread);
    assert!(state.in_flight.is_none());
    assert!(matches!(
        state.begin_send("c3".to_string()),
        ModeSendDecision::StartModeCommand(_)
    ));
}

#[test]
fn s4_run_stopped_during_declines_or_waiting_mode_ends_immediately() {
    let mut machine = DeclineMachine::new();
    let mut make_id = id_maker();
    let input = start_input(vec![live_visible("req-1"), live_visible("req-2")], false);
    let _ = machine.on_event(DeclineEvent::Start(input), &mut make_id);

    let stopped = machine.on_event(
        DeclineEvent::RunStopped {
            key: key(THREAD_ONE),
        },
        &mut make_id,
    );
    assert_eq!(
        stopped,
        vec![DeclineAction::PushNotice(DeclineNotice::RunStopped)]
    );
    assert!(!machine.is_active());

    let late = machine.on_event(
        DeclineEvent::AnswerFinished {
            command_id: "cmd-1".to_string(),
            outcome: DeclineOutcome::RequestEnded,
            other_running: BTreeSet::new(),
            connection_ready: true,
            mode_change_pending: false,
        },
        &mut make_id,
    );
    assert!(late.is_empty());

    let mode_input = start_input(vec![live_visible("req-3")], true);
    let _ = machine.on_event(DeclineEvent::Start(mode_input), &mut make_id);
    assert!(machine.is_waiting_mode());
    let mode_stopped = machine.on_event(
        DeclineEvent::RunStopped {
            key: key(THREAD_ONE),
        },
        &mut make_id,
    );
    assert_eq!(
        mode_stopped,
        vec![DeclineAction::PushNotice(DeclineNotice::RunStopped)]
    );
    assert!(!machine.is_active());
}

#[test]
fn v1_mode_succeeded_with_none_pending_keeps_captured_targets_and_declines() {
    let mut machine = DeclineMachine::new();
    let mut make_id = id_maker();
    let input = start_input(vec![live_visible("req-1")], true);
    let _ = machine.on_event(DeclineEvent::Start(input), &mut make_id);

    let after_mode = machine.on_event(
        DeclineEvent::ModeSucceeded {
            key: key(THREAD_ONE),
            current_pending: None,
            other_running: BTreeSet::new(),
            connection_ready: true,
            mode_change_pending: false,
        },
        &mut make_id,
    );
    assert_eq!(
        after_mode,
        vec![DeclineAction::SendDecline {
            command_id: "cmd-1".to_string(),
            thread_id: THREAD_ONE.to_string(),
            request_id: "req-1".to_string(),
        }]
    );
    assert!(machine.is_active());
}

#[test]
fn v2_pending_update_without_reply_keeps_waiting_until_time_limit() {
    let mut machine = DeclineMachine::new();
    let mut make_id = id_maker();
    let input = start_input(vec![live_visible("req-1")], false);
    let _ = machine.on_event(DeclineEvent::Start(input), &mut make_id);

    let updated = machine.on_event(
        DeclineEvent::PendingUpdated {
            key: key(THREAD_ONE),
            pending_ids: BTreeSet::new(),
        },
        &mut make_id,
    );
    assert!(updated.is_empty());
    assert!(machine.is_active());

    let timed_out = machine.on_event(
        DeclineEvent::AnswerFinished {
            command_id: "cmd-1".to_string(),
            outcome: DeclineOutcome::TimeLimit,
            other_running: BTreeSet::new(),
            connection_ready: true,
            mode_change_pending: false,
        },
        &mut make_id,
    );
    assert_eq!(
        timed_out,
        vec![DeclineAction::PushNotice(DeclineNotice::TimeLimit)]
    );
    assert!(!machine.is_active());
}

#[test]
fn v3_stop_during_mode_command_clears_confirmed_pending_so_narrower_mode_stays() {
    let mut state = ThreadModeState::new(THREAD_ONE, PermissionMode::AskFirst, 1);
    state.choose_mode(PermissionMode::Unrestricted);
    assert!(matches!(
        state.begin_send("c1".to_string()),
        ModeSendDecision::StartModeCommand(_)
    ));
    state.cancel_send();
    let reply = state.on_command_finished("c1", Ok(()), Some(THREAD_ONE), 2, "c2".to_string());
    assert_eq!(reply, ModeCommandOutcome::Ignored);
    assert_eq!(state.pending_mode, None);

    state.apply_thread_mode(PermissionMode::AskFirst, 3);
    assert_eq!(state.confirmed_mode, PermissionMode::AskFirst);
    assert_eq!(state.pending_mode, None);
    assert_eq!(
        state.begin_send("c3".to_string()),
        ModeSendDecision::SendMessage
    );
}

#[test]
fn v5_advance_run_checks_connection_before_sending_message_when_none_left() {
    let mut machine = DeclineMachine::new();
    let mut make_id = id_maker();
    let input = start_input(vec![live_visible("req-1")], false);
    let _ = machine.on_event(DeclineEvent::Start(input), &mut make_id);

    let after_decline = machine.on_event(
        DeclineEvent::AnswerFinished {
            command_id: "cmd-1".to_string(),
            outcome: DeclineOutcome::Accepted,
            other_running: BTreeSet::new(),
            connection_ready: false,
            mode_change_pending: false,
        },
        &mut make_id,
    );
    assert_eq!(
        after_decline,
        vec![DeclineAction::PushNotice(DeclineNotice::ConnectionLost {
            reason: String::new(),
        })]
    );
    assert!(!machine.is_active());

    let mode_only = start_input(Vec::new(), true);
    let _ = machine.on_event(DeclineEvent::Start(mode_only), &mut make_id);
    let after_mode = machine.on_event(
        DeclineEvent::ModeSucceeded {
            key: key(THREAD_ONE),
            current_pending: Some(BTreeSet::new()),
            other_running: BTreeSet::new(),
            connection_ready: false,
            mode_change_pending: false,
        },
        &mut make_id,
    );
    assert_eq!(
        after_mode,
        vec![DeclineAction::PushNotice(DeclineNotice::ConnectionLost {
            reason: String::new(),
        })]
    );
    assert!(!machine.is_active());
}

#[test]
fn v6_start_with_mode_command_blocks_unopened_thread_offline_and_no_right() {
    let mut machine = DeclineMachine::new();
    let mut make_id = id_maker();

    let mut unopened = start_input(Vec::new(), true);
    unopened.active_thread_id = Some(THREAD_TWO.to_string());
    assert!(
        machine
            .on_event(DeclineEvent::Start(unopened), &mut make_id)
            .is_empty()
    );
    assert!(!machine.is_waiting_mode());

    let mut offline = start_input(Vec::new(), true);
    offline.connection_ready = false;
    assert_eq!(
        machine.on_event(DeclineEvent::Start(offline), &mut make_id),
        vec![
            DeclineAction::EndHold {
                thread_id: THREAD_ONE.to_string(),
            },
            DeclineAction::PushNotice(DeclineNotice::ConnectionLost {
                reason: APPROVAL_CONNECTION_NOT_READY_REASON.to_string(),
            }),
        ]
    );
    assert!(!machine.is_waiting_mode());

    let mut no_right = start_input(Vec::new(), true);
    no_right.has_state_operate = false;
    assert_eq!(
        machine.on_event(DeclineEvent::Start(no_right), &mut make_id),
        vec![
            DeclineAction::EndHold {
                thread_id: THREAD_ONE.to_string(),
            },
            DeclineAction::PushNotice(DeclineNotice::AnswerFailed {
                reason: APPROVAL_MISSING_RIGHT_REASON.to_string(),
            }),
        ]
    );
    assert!(!machine.is_waiting_mode());
}
