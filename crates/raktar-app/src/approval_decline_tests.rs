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
    thread_id: &str,
    active_thread_id: Option<&str>,
    text: &str,
    pending_requests: Vec<PendingRequestSnapshot>,
) -> DeclineStartInput {
    DeclineStartInput {
        key: key(thread_id),
        active_thread_id: active_thread_id.map(str::to_string),
        raw_text: text.to_string(),
        pending_requests,
        connection_ready: true,
        has_state_operate: true,
    }
}

#[test]
fn b24_b25_a12_two_requests_both_accepted_then_message_sent_in_order() {
    let mut machine = DeclineMachine::new();
    let mut make_id = id_maker();
    let input = start_input(
        THREAD_ONE,
        Some(THREAD_ONE),
        MESSAGE_TEXT,
        vec![live_visible("req-1"), live_visible("req-2")],
    );
    let actions = machine.on_event(DeclineEvent::Start(input), &mut make_id);
    assert_eq!(
        actions,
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

    let actions = machine.on_event(
        DeclineEvent::DraftFlushed {
            key: key(THREAD_ONE),
            other_running: BTreeSet::new(),
            connection_ready: true,
        },
        &mut make_id,
    );
    assert_eq!(
        actions,
        vec![DeclineAction::SendDecline {
            command_id: "cmd-1".to_string(),
            thread_id: THREAD_ONE.to_string(),
            request_id: "req-1".to_string(),
        }]
    );

    let actions = machine.on_event(
        DeclineEvent::AnswerFinished {
            command_id: "cmd-1".to_string(),
            outcome: DeclineOutcome::Accepted,
            other_running: BTreeSet::new(),
            connection_ready: true,
        },
        &mut make_id,
    );
    assert_eq!(
        actions,
        vec![DeclineAction::SendDecline {
            command_id: "cmd-2".to_string(),
            thread_id: THREAD_ONE.to_string(),
            request_id: "req-2".to_string(),
        }]
    );

    let actions = machine.on_event(
        DeclineEvent::AnswerFinished {
            command_id: "cmd-2".to_string(),
            outcome: DeclineOutcome::Accepted,
            other_running: BTreeSet::new(),
            connection_ready: true,
        },
        &mut make_id,
    );
    assert_eq!(
        actions,
        vec![DeclineAction::SendMessage {
            key: key(THREAD_ONE),
            text: MESSAGE_TEXT.to_string(),
        }]
    );
    assert!(!machine.is_active());
}

#[test]
fn b24_b26_e12_a13_second_answer_refused_stops_message_and_shows_reason() {
    let mut machine = DeclineMachine::new();
    let mut make_id = id_maker();
    let input = start_input(
        THREAD_ONE,
        Some(THREAD_ONE),
        MESSAGE_TEXT,
        vec![live_visible("req-1"), live_visible("req-2")],
    );
    let _ = machine.on_event(DeclineEvent::Start(input), &mut make_id);
    let _ = machine.on_event(
        DeclineEvent::DraftFlushed {
            key: key(THREAD_ONE),
            other_running: BTreeSet::new(),
            connection_ready: true,
        },
        &mut make_id,
    );
    let second = machine.on_event(
        DeclineEvent::AnswerFinished {
            command_id: "cmd-1".to_string(),
            outcome: DeclineOutcome::Accepted,
            other_running: BTreeSet::new(),
            connection_ready: true,
        },
        &mut make_id,
    );
    assert_eq!(
        second,
        vec![DeclineAction::SendDecline {
            command_id: "cmd-2".to_string(),
            thread_id: THREAD_ONE.to_string(),
            request_id: "req-2".to_string(),
        }]
    );

    let stopped = machine.on_event(
        DeclineEvent::AnswerFinished {
            command_id: "cmd-2".to_string(),
            outcome: DeclineOutcome::Refused {
                reason: "worker refused".to_string(),
            },
            other_running: BTreeSet::new(),
            connection_ready: true,
        },
        &mut make_id,
    );
    assert_eq!(
        stopped,
        vec![DeclineAction::PushNotice(DeclineNotice::AnswerFailed {
            reason: "worker refused".to_string(),
        })]
    );
    assert!(!machine.is_active());
}

#[test]
fn b26_no_reply_until_limit_stops_message_and_shows_notice() {
    let mut machine = DeclineMachine::new();
    let mut make_id = id_maker();
    let input = start_input(
        THREAD_ONE,
        Some(THREAD_ONE),
        MESSAGE_TEXT,
        vec![live_visible("req-1"), live_visible("req-2")],
    );
    let _ = machine.on_event(DeclineEvent::Start(input), &mut make_id);
    let _ = machine.on_event(
        DeclineEvent::DraftFlushed {
            key: key(THREAD_ONE),
            other_running: BTreeSet::new(),
            connection_ready: true,
        },
        &mut make_id,
    );

    let actions = machine.on_event(
        DeclineEvent::AnswerFinished {
            command_id: "cmd-1".to_string(),
            outcome: DeclineOutcome::TimeLimit,
            other_running: BTreeSet::new(),
            connection_ready: true,
        },
        &mut make_id,
    );
    assert_eq!(
        actions,
        vec![DeclineAction::PushNotice(DeclineNotice::TimeLimit)]
    );
    assert!(!machine.is_active());
}

#[test]
fn b26_e12_another_client_answered_first_stops_message_and_shows_reason() {
    let mut machine = DeclineMachine::new();
    let mut make_id = id_maker();
    let input = start_input(
        THREAD_ONE,
        Some(THREAD_ONE),
        MESSAGE_TEXT,
        vec![live_visible("req-1"), live_visible("req-2")],
    );
    let _ = machine.on_event(DeclineEvent::Start(input), &mut make_id);
    let _ = machine.on_event(
        DeclineEvent::DraftFlushed {
            key: key(THREAD_ONE),
            other_running: BTreeSet::new(),
            connection_ready: true,
        },
        &mut make_id,
    );
    let _ = machine.on_event(
        DeclineEvent::AnswerFinished {
            command_id: "cmd-1".to_string(),
            outcome: DeclineOutcome::Accepted,
            other_running: BTreeSet::new(),
            connection_ready: true,
        },
        &mut make_id,
    );

    let actions = machine.on_event(
        DeclineEvent::AnswerFinished {
            command_id: "cmd-2".to_string(),
            outcome: DeclineOutcome::RequestEnded,
            other_running: BTreeSet::new(),
            connection_ready: true,
        },
        &mut make_id,
    );
    assert_eq!(
        actions,
        vec![DeclineAction::PushNotice(
            DeclineNotice::AnotherClientAnswered
        )]
    );
    assert!(!machine.is_active());
}

#[test]
fn b26_answer_of_person_on_its_way_before_or_during_declines_stops_message() {
    let mut machine = DeclineMachine::new();
    let mut make_id = id_maker();
    let input = start_input(
        THREAD_ONE,
        Some(THREAD_ONE),
        MESSAGE_TEXT,
        vec![
            PendingRequestSnapshot {
                request_id: "req-1".to_string(),
                live: true,
                visible: true,
                other_answer_in_flight: true,
            },
            live_visible("req-2"),
        ],
    );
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

    let input_two = start_input(
        THREAD_ONE,
        Some(THREAD_ONE),
        MESSAGE_TEXT,
        vec![live_visible("req-1"), live_visible("req-2")],
    );
    let _ = machine.on_event(DeclineEvent::Start(input_two), &mut make_id);
    let _ = machine.on_event(
        DeclineEvent::DraftFlushed {
            key: key(THREAD_ONE),
            other_running: BTreeSet::new(),
            connection_ready: true,
        },
        &mut make_id,
    );
    let actions = machine.on_event(
        DeclineEvent::AnswerFinished {
            command_id: "cmd-1".to_string(),
            outcome: DeclineOutcome::Accepted,
            other_running: BTreeSet::from(["req-2".to_string()]),
            connection_ready: true,
        },
        &mut make_id,
    );
    assert_eq!(
        actions,
        vec![DeclineAction::PushNotice(
            DeclineNotice::OtherAnswerInFlight
        )]
    );
    assert!(!machine.is_active());
}

#[test]
fn b26_a13_new_request_during_declines_stops_message_and_shows_notice() {
    let mut machine = DeclineMachine::new();
    let mut make_id = id_maker();
    let input = start_input(
        THREAD_ONE,
        Some(THREAD_ONE),
        MESSAGE_TEXT,
        vec![live_visible("req-1"), live_visible("req-2")],
    );
    let _ = machine.on_event(DeclineEvent::Start(input), &mut make_id);
    let _ = machine.on_event(
        DeclineEvent::DraftFlushed {
            key: key(THREAD_ONE),
            other_running: BTreeSet::new(),
            connection_ready: true,
        },
        &mut make_id,
    );

    let arrived = machine.on_event(
        DeclineEvent::PendingUpdated {
            key: key(THREAD_ONE),
            pending_ids: BTreeSet::from([
                "req-1".to_string(),
                "req-2".to_string(),
                "req-3".to_string(),
            ]),
        },
        &mut make_id,
    );
    assert!(arrived.is_empty());

    let finished = machine.on_event(
        DeclineEvent::AnswerFinished {
            command_id: "cmd-1".to_string(),
            outcome: DeclineOutcome::Accepted,
            other_running: BTreeSet::new(),
            connection_ready: true,
        },
        &mut make_id,
    );
    assert_eq!(
        finished,
        vec![DeclineAction::PushNotice(DeclineNotice::NewRequestArrived)]
    );
    assert!(!machine.is_active());
}

#[test]
fn b26_text_changed_during_declines_stops_message_and_shows_notice() {
    let mut machine = DeclineMachine::new();
    let mut make_id = id_maker();
    let input = start_input(
        THREAD_ONE,
        Some(THREAD_ONE),
        MESSAGE_TEXT,
        vec![live_visible("req-1"), live_visible("req-2")],
    );
    let _ = machine.on_event(DeclineEvent::Start(input), &mut make_id);
    let _ = machine.on_event(
        DeclineEvent::DraftFlushed {
            key: key(THREAD_ONE),
            other_running: BTreeSet::new(),
            connection_ready: true,
        },
        &mut make_id,
    );

    let changed = machine.on_event(
        DeclineEvent::TextChanged {
            key: key(THREAD_ONE),
            raw_text: "Use plan C".to_string(),
        },
        &mut make_id,
    );
    assert!(changed.is_empty());

    let finished = machine.on_event(
        DeclineEvent::AnswerFinished {
            command_id: "cmd-1".to_string(),
            outcome: DeclineOutcome::Accepted,
            other_running: BTreeSet::new(),
            connection_ready: true,
        },
        &mut make_id,
    );
    assert_eq!(
        finished,
        vec![DeclineAction::PushNotice(DeclineNotice::TextChanged)]
    );
    assert!(!machine.is_active());
}

#[test]
fn b26_another_thread_opened_before_first_decline_declines_nothing_and_sends_to_first_thread() {
    let mut machine = DeclineMachine::new();
    let mut make_id = id_maker();
    let input = start_input(
        THREAD_ONE,
        Some(THREAD_ONE),
        MESSAGE_TEXT,
        vec![live_visible("req-1"), live_visible("req-2")],
    );
    let _ = machine.on_event(DeclineEvent::Start(input), &mut make_id);

    let switched = machine.on_event(
        DeclineEvent::ActiveThreadChanged {
            active_thread_id: Some(THREAD_TWO.to_string()),
        },
        &mut make_id,
    );
    assert_eq!(
        switched,
        vec![DeclineAction::SendMessage {
            key: key(THREAD_ONE),
            text: MESSAGE_TEXT.to_string(),
        }]
    );
    assert!(!machine.is_active());

    let late_flush = machine.on_event(
        DeclineEvent::DraftFlushed {
            key: key(THREAD_ONE),
            other_running: BTreeSet::new(),
            connection_ready: true,
        },
        &mut make_id,
    );
    assert!(late_flush.is_empty());
}

#[test]
fn b26_a13_another_thread_opened_during_declines_stops_silently_with_no_notice() {
    let mut machine = DeclineMachine::new();
    let mut make_id = id_maker();
    let input = start_input(
        THREAD_ONE,
        Some(THREAD_ONE),
        MESSAGE_TEXT,
        vec![live_visible("req-1"), live_visible("req-2")],
    );
    let _ = machine.on_event(DeclineEvent::Start(input), &mut make_id);
    let _ = machine.on_event(
        DeclineEvent::DraftFlushed {
            key: key(THREAD_ONE),
            other_running: BTreeSet::new(),
            connection_ready: true,
        },
        &mut make_id,
    );

    let switched = machine.on_event(
        DeclineEvent::ActiveThreadChanged {
            active_thread_id: Some(THREAD_TWO.to_string()),
        },
        &mut make_id,
    );
    assert!(switched.is_empty());

    let finished = machine.on_event(
        DeclineEvent::AnswerFinished {
            command_id: "cmd-1".to_string(),
            outcome: DeclineOutcome::Accepted,
            other_running: BTreeSet::new(),
            connection_ready: true,
        },
        &mut make_id,
    );
    assert!(finished.is_empty());
    assert!(!machine.is_active());
}

#[test]
fn b26_connection_lost_between_two_declines_stops_second_decline_and_message() {
    let mut machine = DeclineMachine::new();
    let mut make_id = id_maker();
    let input = start_input(
        THREAD_ONE,
        Some(THREAD_ONE),
        MESSAGE_TEXT,
        vec![live_visible("req-1"), live_visible("req-2")],
    );
    let _ = machine.on_event(DeclineEvent::Start(input), &mut make_id);
    let _ = machine.on_event(
        DeclineEvent::DraftFlushed {
            key: key(THREAD_ONE),
            other_running: BTreeSet::new(),
            connection_ready: true,
        },
        &mut make_id,
    );

    let stopped = machine.on_event(
        DeclineEvent::AnswerFinished {
            command_id: "cmd-1".to_string(),
            outcome: DeclineOutcome::Accepted,
            other_running: BTreeSet::new(),
            connection_ready: false,
        },
        &mut make_id,
    );
    assert_eq!(
        stopped,
        vec![DeclineAction::PushNotice(DeclineNotice::ConnectionLost {
            reason: String::new(),
        })]
    );
    assert!(!machine.is_active());
}

#[test]
fn b36_a19_second_press_of_send_with_and_without_text_sends_and_declines_nothing() {
    let mut machine = DeclineMachine::new();
    let mut make_id = id_maker();
    let input = start_input(
        THREAD_ONE,
        Some(THREAD_ONE),
        MESSAGE_TEXT,
        vec![live_visible("req-1")],
    );
    let _ = machine.on_event(DeclineEvent::Start(input), &mut make_id);
    let _ = machine.on_event(
        DeclineEvent::DraftFlushed {
            key: key(THREAD_ONE),
            other_running: BTreeSet::new(),
            connection_ready: true,
        },
        &mut make_id,
    );

    let with_text = machine.on_event(DeclineEvent::SecondSend { has_text: true }, &mut make_id);
    assert_eq!(
        with_text,
        vec![DeclineAction::PushNotice(
            DeclineNotice::SecondSendWhileDeclining
        )]
    );

    let _ = machine.on_event(
        DeclineEvent::TextChanged {
            key: key(THREAD_ONE),
            raw_text: String::new(),
        },
        &mut make_id,
    );
    let without_text = machine.on_event(DeclineEvent::SecondSend { has_text: false }, &mut make_id);
    assert!(without_text.is_empty());
    assert!(machine.is_active());
}

#[test]
fn b24_request_with_no_live_answer_path_is_left_out() {
    let mut machine = DeclineMachine::new();
    let mut make_id = id_maker();
    let stale = PendingRequestSnapshot {
        request_id: "req-stale".to_string(),
        live: false,
        visible: true,
        other_answer_in_flight: false,
    };
    let only_stale = start_input(
        THREAD_ONE,
        Some(THREAD_ONE),
        MESSAGE_TEXT,
        vec![stale.clone()],
    );
    let actions = machine.on_event(DeclineEvent::Start(only_stale), &mut make_id);
    assert_eq!(
        actions,
        vec![
            DeclineAction::EndHold {
                thread_id: THREAD_ONE.to_string(),
            },
            DeclineAction::SendMessage {
                key: key(THREAD_ONE),
                text: MESSAGE_TEXT.to_string(),
            },
        ]
    );
    assert!(!machine.is_active());

    let mixed = start_input(
        THREAD_ONE,
        Some(THREAD_ONE),
        MESSAGE_TEXT,
        vec![live_visible("req-live"), stale],
    );
    let _ = machine.on_event(DeclineEvent::Start(mixed), &mut make_id);
    let first = machine.on_event(
        DeclineEvent::DraftFlushed {
            key: key(THREAD_ONE),
            other_running: BTreeSet::new(),
            connection_ready: true,
        },
        &mut make_id,
    );
    assert_eq!(
        first,
        vec![DeclineAction::SendDecline {
            command_id: "cmd-1".to_string(),
            thread_id: THREAD_ONE.to_string(),
            request_id: "req-live".to_string(),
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
}

#[test]
fn b24_b27_b28_b33_a15_request_held_back_by_b28_gets_no_decline_and_message_goes_out() {
    let mut machine = DeclineMachine::new();
    let mut make_id = id_maker();
    let held = PendingRequestSnapshot {
        request_id: "req-held".to_string(),
        live: true,
        visible: false,
        other_answer_in_flight: false,
    };
    let only_held = start_input(
        THREAD_ONE,
        Some(THREAD_ONE),
        MESSAGE_TEXT,
        vec![held.clone()],
    );
    let actions = machine.on_event(DeclineEvent::Start(only_held), &mut make_id);
    assert_eq!(
        actions,
        vec![
            DeclineAction::EndHold {
                thread_id: THREAD_ONE.to_string(),
            },
            DeclineAction::SendMessage {
                key: key(THREAD_ONE),
                text: MESSAGE_TEXT.to_string(),
            },
        ]
    );
    assert!(!machine.is_active());

    let visible_and_held = start_input(
        THREAD_ONE,
        Some(THREAD_ONE),
        MESSAGE_TEXT,
        vec![live_visible("req-shown"), held],
    );
    let _ = machine.on_event(DeclineEvent::Start(visible_and_held), &mut make_id);
    let first = machine.on_event(
        DeclineEvent::DraftFlushed {
            key: key(THREAD_ONE),
            other_running: BTreeSet::new(),
            connection_ready: true,
        },
        &mut make_id,
    );
    assert_eq!(
        first,
        vec![DeclineAction::SendDecline {
            command_id: "cmd-1".to_string(),
            thread_id: THREAD_ONE.to_string(),
            request_id: "req-shown".to_string(),
        }]
    );
    let pending_same = machine.on_event(
        DeclineEvent::PendingUpdated {
            key: key(THREAD_ONE),
            pending_ids: BTreeSet::from(["req-shown".to_string(), "req-held".to_string()]),
        },
        &mut make_id,
    );
    assert!(pending_same.is_empty());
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
}

#[test]
fn late_reply_for_gone_request_or_stopped_run_changes_nothing() {
    let mut machine = DeclineMachine::new();
    let mut make_id = id_maker();
    let late = machine.on_event(
        DeclineEvent::AnswerFinished {
            command_id: "cmd-gone".to_string(),
            outcome: DeclineOutcome::Accepted,
            other_running: BTreeSet::new(),
            connection_ready: true,
        },
        &mut make_id,
    );
    assert!(late.is_empty());

    let input = start_input(
        THREAD_ONE,
        Some(THREAD_ONE),
        MESSAGE_TEXT,
        vec![live_visible("req-1")],
    );
    let _ = machine.on_event(DeclineEvent::Start(input), &mut make_id);
    let _ = machine.on_event(
        DeclineEvent::DraftFlushed {
            key: key(THREAD_ONE),
            other_running: BTreeSet::new(),
            connection_ready: true,
        },
        &mut make_id,
    );
    let lost = machine.on_event(
        DeclineEvent::ConnectionChanged { ready: false },
        &mut make_id,
    );
    assert_eq!(
        lost,
        vec![DeclineAction::PushNotice(DeclineNotice::ConnectionLost {
            reason: String::new(),
        })]
    );
    let after_lost = machine.on_event(
        DeclineEvent::AnswerFinished {
            command_id: "cmd-1".to_string(),
            outcome: DeclineOutcome::Accepted,
            other_running: BTreeSet::new(),
            connection_ready: false,
        },
        &mut make_id,
    );
    assert!(after_lost.is_empty());
}
