use std::collections::BTreeSet;

use super::*;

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
            current_pending: set(&["req-1", "req-2"]),
            other_running: BTreeSet::new(),
            connection_ready: true,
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
            current_pending: set(&["req-1", "req-held"]),
            other_running: BTreeSet::new(),
            connection_ready: true,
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
            current_pending: set(&["req-held"]),
            other_running: BTreeSet::new(),
            connection_ready: true,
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
            current_pending: BTreeSet::new(),
            other_running: BTreeSet::new(),
            connection_ready: true,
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
