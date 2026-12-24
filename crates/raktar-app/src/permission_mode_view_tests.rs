use super::*;
use raktar_client::PermissionMode::{AcceptEdits, AskFirst, RoutineActions, Unrestricted};
use std::sync::{Arc, Mutex};

const LOCAL_MODES: [PermissionMode; 3] = [AskFirst, AcceptEdits, Unrestricted];

#[test]
fn b12_a5_local_modes_in_order_and_unsupported_mode_shows_ask_first() {
    assert_eq!(supported_modes(&LOCAL_MODES), LOCAL_MODES.to_vec());
    assert_eq!(supported_modes(&[]), MODE_ORDER.to_vec());
    assert_eq!(effective_mode(RoutineActions, &LOCAL_MODES), AskFirst);
    assert_eq!(effective_mode(Unrestricted, &LOCAL_MODES), Unrestricted);
    let rows = mode_rows(&LOCAL_MODES, AskFirst);
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].label, "Ask first");
    assert_eq!(rows[1].label, "Accept edits");
    assert_eq!(rows[2].label, "Unrestricted");
    assert!(rows[0].selected);
    assert!(!rows[1].selected);
    assert_eq!(rows[0].element_id, "permission-mode-row-0");
    let no_list = mode_rows(&[], Unrestricted);
    assert_eq!(no_list.len(), 4);
    assert_eq!(no_list[2].label, "Routine actions");
    assert!(no_list[3].selected);
}

#[test]
fn b13_b15_draft_mode_defaults_and_stores_in_the_draft() {
    let draft = Draft {
        draft_id: "d1".to_string(),
        environment_id: "e".to_string(),
        project_id: "p".to_string(),
        created_at_ms: 1,
        text: String::new(),
        configured_provider: None,
        model: None,
        permission_mode: None,
        promotion_target: None,
        first_message_id: None,
        promotion_started_this_run: false,
    };
    assert_eq!(draft_mode(&draft, &LOCAL_MODES), Unrestricted);
    let changed = with_draft_permission_mode(&draft, AskFirst);
    assert_eq!(changed.permission_mode.as_deref(), Some("ask_first"));
    assert_eq!(draft_mode(&changed, &LOCAL_MODES), AskFirst);
    let mut routine = changed.clone();
    routine.permission_mode = Some("routine_actions".to_string());
    assert_eq!(draft_mode(&routine, &LOCAL_MODES), AskFirst);
    let mut unknown = changed.clone();
    unknown.permission_mode = Some("future_mode".to_string());
    assert_eq!(draft_mode(&unknown, &LOCAL_MODES), AskFirst);
    assert_eq!(stored_mode(Some("future_mode")), AskFirst);
    assert_eq!(stored_mode(None), Unrestricted);
}

#[test]
fn b79_mode_placement_words_below_in_draft_beside_in_thread() {
    assert_eq!(
        mode_placement(false, Unrestricted),
        ModePlacement::BelowComposer
    );
    assert_eq!(
        mode_placement(false, AskFirst),
        ModePlacement::BelowComposer
    );
    assert_eq!(
        mode_placement(true, Unrestricted),
        ModePlacement::ChooserOnly
    );
    assert_eq!(mode_placement(true, AskFirst), ModePlacement::BesideChooser);
    assert_eq!(
        mode_placement(true, AcceptEdits),
        ModePlacement::BesideChooser
    );
}

#[test]
fn b15_e14_thread_mode_state_sends_command_before_message() {
    let mut state = ThreadModeState::new("t1", Unrestricted, 1);
    assert_eq!(state.pending_change(), None);
    state.choose_mode(AskFirst);
    assert_eq!(state.shown_mode(&LOCAL_MODES), AskFirst);
    let decision = state.begin_send("c1".to_string());
    let command = match decision {
        ModeSendDecision::StartModeCommand(command) => command,
        _ => unreachable!("the test expects a mode command"),
    };
    assert_eq!(command.input.thread_id, "t1");
    assert_eq!(command.input.permission_mode, AskFirst);
    assert_eq!(
        state.begin_send("c2".to_string()),
        ModeSendDecision::DoNothing
    );
    let outcome = state.on_command_finished("c1", Ok(()), Some("t1"), 2, "next".to_string());
    assert_eq!(outcome, ModeCommandOutcome::SendMessage);
    assert_eq!(state.pending_mode, None);
    assert_eq!(
        state.begin_send("c3".to_string()),
        ModeSendDecision::SendMessage
    );
}

#[test]
fn b15_mode_command_failure_keeps_text_and_reports_reason() {
    let mut state = ThreadModeState::new("t1", Unrestricted, 1);
    state.choose_mode(AskFirst);
    let _ = state.begin_send("c1".to_string());
    let outcome = state.on_command_finished(
        "c1",
        Err("scope denied".to_string()),
        Some("t1"),
        2,
        "next".to_string(),
    );
    assert_eq!(
        outcome,
        ModeCommandOutcome::Failed {
            reason: "scope denied".to_string()
        }
    );
    assert_eq!(state.pending_mode, Some(AskFirst));
    assert_eq!(state.confirmed_mode, Unrestricted);
    assert!(failure_notice("scope denied").contains("scope denied"));
    assert_eq!(
        state.on_command_finished("missing", Ok(()), Some("t1"), 2, "next".to_string()),
        ModeCommandOutcome::Ignored
    );
}

#[test]
fn b15_thread_switch_before_mode_reply_sends_nothing_into_wrong_thread() {
    let mut state = ThreadModeState::new("t1", Unrestricted, 1);
    state.choose_mode(AskFirst);
    let _ = state.begin_send("c1".to_string());
    assert_eq!(
        state.on_command_finished("c1", Ok(()), Some("t2"), 2, "next".to_string()),
        ModeCommandOutcome::DroppedWrongThread
    );
    assert_eq!(
        state.begin_send("c2".to_string()),
        ModeSendDecision::SendMessage
    );
    let stand_in = StandInCall::default();
    let mut second = ThreadModeState::new("t2", Unrestricted, 1);
    second.choose_mode(AcceptEdits);
    let decision = second.begin_send("c9".to_string());
    let ModeSendDecision::StartModeCommand(command) = decision else {
        return;
    };
    stand_in.start_set_permission_mode(command.command_id.clone(), command.input.clone());
    assert_eq!(
        stand_in.calls(),
        vec![(command.command_id.clone(), command.input.clone())]
    );
}

#[test]
fn p4_apply_thread_mode_without_pending_choice_updates_confirmed_mode() {
    let mut state = ThreadModeState::new("t1", Unrestricted, 1);
    state.apply_thread_mode(AskFirst, 2);
    assert_eq!(state.confirmed_mode, AskFirst);
    assert_eq!(state.pending_mode, None);
    assert_eq!(state.shown_mode(&LOCAL_MODES), AskFirst);
    assert_eq!(
        state.begin_send("c1".to_string()),
        ModeSendDecision::SendMessage
    );
}

#[test]
fn p4_apply_thread_mode_keeps_a_different_pending_choice_and_clears_an_equal_one() {
    let mut state = ThreadModeState::new("t1", Unrestricted, 1);
    state.choose_mode(AcceptEdits);
    state.apply_thread_mode(AskFirst, 2);
    assert_eq!(state.confirmed_mode, AskFirst);
    assert_eq!(state.pending_mode, Some(AcceptEdits));
    state.apply_thread_mode(AcceptEdits, 3);
    assert_eq!(state.confirmed_mode, AcceptEdits);
    assert_eq!(state.pending_mode, None);
}

#[test]
fn p4_apply_thread_mode_during_command_in_flight_keeps_the_command_guard() {
    let mut state = ThreadModeState::new("t1", Unrestricted, 1);
    state.choose_mode(AskFirst);
    let decision = state.begin_send("c1".to_string());
    let ModeSendDecision::StartModeCommand(command) = decision else {
        return;
    };
    state.apply_thread_mode(AskFirst, 2);
    assert_eq!(state.confirmed_mode, AskFirst);
    assert_eq!(state.pending_mode, Some(AskFirst));
    assert_eq!(state.in_flight.as_ref(), Some(&command));
    assert_eq!(
        state.begin_send("c2".to_string()),
        ModeSendDecision::DoNothing
    );
    assert_eq!(
        state.on_command_finished("c1", Ok(()), Some("t1"), 3, "next".to_string()),
        ModeCommandOutcome::SendMessage
    );
    assert_eq!(state.pending_mode, None);
    let mut changed = ThreadModeState::new("t2", Unrestricted, 1);
    changed.choose_mode(AskFirst);
    let _ = changed.begin_send("c3".to_string());
    changed.apply_thread_mode(AcceptEdits, 2);
    assert_eq!(changed.confirmed_mode, AcceptEdits);
    assert_eq!(changed.pending_mode, Some(AskFirst));
    assert!(changed.in_flight.is_some());
}

#[test]
fn snapshot_after_lost_connection_counts_as_news() {
    let mut state = ThreadModeState::new("t1", Unrestricted, 1);
    state.choose_mode(AskFirst);
    let _ = state.begin_send("c1".to_string());
    let outcome = state.on_command_finished("c1", Ok(()), Some("t1"), 2, "c2".to_string());
    assert_eq!(outcome, ModeCommandOutcome::SendMessage);
    assert_eq!(state.shown_mode(&[]), AskFirst);
    state.apply_thread_mode(AskFirst, 2);
    assert_eq!(state.confirmed_mode, AskFirst);
    state.apply_thread_mode(Unrestricted, 3);
    assert_eq!(state.confirmed_mode, Unrestricted);
    assert_eq!(state.shown_mode(&[]), Unrestricted);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum F1Outcome {
    Send,
    Command(PermissionMode),
    Failed,
}

type F1Row = (
    Option<PermissionMode>,
    Option<PermissionMode>,
    bool,
    F1Outcome,
    PermissionMode,
);

const F1_ROWS: [F1Row; 11] = [
    (None, None, true, F1Outcome::Send, RoutineActions),
    (
        Some(AcceptEdits),
        None,
        true,
        F1Outcome::Command(AcceptEdits),
        AcceptEdits,
    ),
    (
        Some(Unrestricted),
        None,
        true,
        F1Outcome::Command(Unrestricted),
        Unrestricted,
    ),
    (
        Some(AskFirst),
        None,
        true,
        F1Outcome::Command(AskFirst),
        AskFirst,
    ),
    (
        None,
        Some(Unrestricted),
        true,
        F1Outcome::Command(RoutineActions),
        RoutineActions,
    ),
    (
        None,
        Some(RoutineActions),
        true,
        F1Outcome::Send,
        RoutineActions,
    ),
    (
        Some(AcceptEdits),
        Some(AskFirst),
        true,
        F1Outcome::Command(AcceptEdits),
        AcceptEdits,
    ),
    (
        Some(AskFirst),
        Some(Unrestricted),
        true,
        F1Outcome::Command(AskFirst),
        AskFirst,
    ),
    (None, None, false, F1Outcome::Failed, RoutineActions),
    (
        Some(AcceptEdits),
        None,
        false,
        F1Outcome::Failed,
        AcceptEdits,
    ),
    (
        None,
        Some(Unrestricted),
        false,
        F1Outcome::Failed,
        RoutineActions,
    ),
];

fn f1_run(
    choice: Option<PermissionMode>,
    live: Option<PermissionMode>,
    ok: bool,
) -> (ModeCommandOutcome, PermissionMode, ThreadModeState) {
    let mut state = ThreadModeState::new("t1", AskFirst, 1);
    state.choose_mode(RoutineActions);
    let sent = state.begin_send("c1".to_string());
    assert!(matches!(sent, ModeSendDecision::StartModeCommand(_)));
    if let Some(mode) = choice {
        state.choose_mode(mode);
    }
    if let Some(mode) = live {
        state.apply_thread_mode(mode, 4);
    }
    let result = if ok {
        Ok(())
    } else {
        Err("denied".to_string())
    };
    let outcome = state.on_command_finished("c1", result, Some("t1"), 3, "c2".to_string());
    let screen = state.shown_mode(&[]);
    (outcome, screen, state)
}

fn f1_assert(outcome: &ModeCommandOutcome, state: &ThreadModeState, want: F1Outcome) {
    match want {
        F1Outcome::Send => {
            assert_eq!(*outcome, ModeCommandOutcome::SendMessage);
            assert_eq!(state.confirmed_mode, state.shown_mode(&[]));
        }
        F1Outcome::Command(mode) => {
            assert!(matches!(outcome, ModeCommandOutcome::StartModeCommand(_)));
            if let ModeCommandOutcome::StartModeCommand(command) = outcome {
                assert_eq!(command.command_id, "c2");
                assert_eq!(command.input.permission_mode, mode);
                assert_eq!(command.input.thread_id, "t1");
            }
        }
        F1Outcome::Failed => {
            assert!(matches!(outcome, ModeCommandOutcome::Failed { .. }));
        }
    }
}

#[test]
fn f1_table_sends_only_under_the_mode_on_screen() {
    for (choice, live, ok, want, screen) in F1_ROWS {
        let (outcome, shown, state) = f1_run(choice, live, ok);
        assert_eq!(shown, screen);
        f1_assert(&outcome, &state, want);
    }
}

#[test]
fn f1_second_command_failure_gives_notice_and_keeps_the_choice() {
    let mut state = ThreadModeState::new("t1", AskFirst, 1);
    state.choose_mode(RoutineActions);
    let _ = state.begin_send("c1".to_string());
    state.choose_mode(AcceptEdits);
    let outcome = state.on_command_finished("c1", Ok(()), Some("t1"), 2, "c2".to_string());
    assert!(matches!(outcome, ModeCommandOutcome::StartModeCommand(_)));
    assert_eq!(state.shown_mode(&[]), AcceptEdits);
    let outcome = state.on_command_finished(
        "c2",
        Err("scope denied".to_string()),
        Some("t1"),
        3,
        "c3".to_string(),
    );
    assert_eq!(
        outcome,
        ModeCommandOutcome::Failed {
            reason: "scope denied".to_string()
        }
    );
    assert_eq!(state.shown_mode(&[]), AcceptEdits);
    assert_eq!(state.confirmed_mode, RoutineActions);
    assert_eq!(state.pending_mode, Some(AcceptEdits));
    assert!(matches!(
        state.begin_send("c3".to_string()),
        ModeSendDecision::StartModeCommand(_)
    ));
}

#[test]
fn f1_live_change_between_reply_and_send_keeps_screen_and_mode_equal() {
    let mut state = ThreadModeState::new("t1", AskFirst, 1);
    state.choose_mode(RoutineActions);
    let _ = state.begin_send("c1".to_string());
    let outcome = state.on_command_finished("c1", Ok(()), Some("t1"), 2, "c2".to_string());
    assert_eq!(outcome, ModeCommandOutcome::SendMessage);
    assert_eq!(state.confirmed_mode, RoutineActions);
    state.apply_thread_mode(AcceptEdits, 3);
    assert_eq!(state.confirmed_mode, AcceptEdits);
    assert_eq!(state.pending_mode, None);
    assert_eq!(state.shown_mode(&[]), AcceptEdits);
    assert_eq!(
        state.begin_send("c3".to_string()),
        ModeSendDecision::SendMessage
    );
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ModeEvent {
    Choose(PermissionMode),
    Live(PermissionMode, u64),
}

type F3Row = (
    PermissionMode,
    PermissionMode,
    &'static [ModeEvent],
    u64,
    F1Outcome,
    PermissionMode,
);

const F3_ROWS: [F3Row; 8] = [
    (
        AskFirst,
        Unrestricted,
        &[ModeEvent::Live(AskFirst, 1), ModeEvent::Choose(AskFirst)],
        2,
        F1Outcome::Command(AskFirst),
        AskFirst,
    ),
    (
        AskFirst,
        Unrestricted,
        &[ModeEvent::Choose(AskFirst), ModeEvent::Live(AskFirst, 1)],
        2,
        F1Outcome::Command(AskFirst),
        AskFirst,
    ),
    (
        Unrestricted,
        AcceptEdits,
        &[
            ModeEvent::Live(Unrestricted, 1),
            ModeEvent::Choose(AskFirst),
        ],
        2,
        F1Outcome::Command(AskFirst),
        AskFirst,
    ),
    (
        Unrestricted,
        AcceptEdits,
        &[
            ModeEvent::Choose(AskFirst),
            ModeEvent::Live(Unrestricted, 1),
        ],
        2,
        F1Outcome::Command(AskFirst),
        AskFirst,
    ),
    (
        AskFirst,
        Unrestricted,
        &[ModeEvent::Live(AcceptEdits, 2)],
        3,
        F1Outcome::Send,
        Unrestricted,
    ),
    (
        AskFirst,
        Unrestricted,
        &[
            ModeEvent::Live(Unrestricted, 2),
            ModeEvent::Live(AcceptEdits, 3),
        ],
        2,
        F1Outcome::Command(Unrestricted),
        Unrestricted,
    ),
    (
        AskFirst,
        Unrestricted,
        &[ModeEvent::Live(Unrestricted, 2)],
        2,
        F1Outcome::Send,
        Unrestricted,
    ),
    (
        AskFirst,
        Unrestricted,
        &[
            ModeEvent::Choose(AskFirst),
            ModeEvent::Live(Unrestricted, 2),
        ],
        2,
        F1Outcome::Command(AskFirst),
        AskFirst,
    ),
];

fn f3_run(
    initial: PermissionMode,
    first: PermissionMode,
    events: &[ModeEvent],
    reply_order: u64,
) -> (ModeCommandOutcome, PermissionMode, ThreadModeState) {
    let mut state = ThreadModeState::new("t1", initial, 1);
    state.choose_mode(first);
    let sent = state.begin_send("c1".to_string());
    assert!(matches!(sent, ModeSendDecision::StartModeCommand(_)));
    for event in events {
        match event {
            ModeEvent::Choose(mode) => state.choose_mode(*mode),
            ModeEvent::Live(mode, order) => state.apply_thread_mode(*mode, *order),
        }
    }
    let outcome =
        state.on_command_finished("c1", Ok(()), Some("t1"), reply_order, "c2".to_string());
    let screen = state.shown_mode(&[]);
    (outcome, screen, state)
}

#[test]
fn f3_table_repeats_live_changes_and_echo_wait_for_the_screen_mode() {
    for (initial, first, events, reply_order, want, screen) in F3_ROWS {
        let (outcome, shown, state) = f3_run(initial, first, events, reply_order);
        assert_eq!(shown, screen);
        f1_assert(&outcome, &state, want);
    }
}

#[test]
fn f3_late_old_live_value_after_reply_changes_nothing() {
    let mut state = ThreadModeState::new("t1", AskFirst, 1);
    state.choose_mode(Unrestricted);
    let _ = state.begin_send("c1".to_string());
    let outcome = state.on_command_finished("c1", Ok(()), Some("t1"), 2, "c2".to_string());
    assert_eq!(outcome, ModeCommandOutcome::SendMessage);
    state.apply_thread_mode(AskFirst, 1);
    assert_eq!(state.confirmed_mode, Unrestricted);
    assert_eq!(state.pending_mode, None);
    assert_eq!(state.shown_mode(&[]), Unrestricted);
    state.apply_thread_mode(AcceptEdits, 3);
    assert_eq!(state.confirmed_mode, AcceptEdits);
    assert_eq!(state.shown_mode(&[]), AcceptEdits);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum F3PermEvent {
    ChoiceOne,
    ChoiceTwo,
    RepeatOld,
    OtherClient,
    Reply,
}

const F3_EVENTS: [F3PermEvent; 5] = [
    F3PermEvent::ChoiceOne,
    F3PermEvent::ChoiceTwo,
    F3PermEvent::RepeatOld,
    F3PermEvent::OtherClient,
    F3PermEvent::Reply,
];

fn permute_f3(items: &mut [F3PermEvent; 5], start: usize, out: &mut Vec<[F3PermEvent; 5]>) {
    if start == items.len() {
        out.push(*items);
        return;
    }
    for index in start..items.len() {
        items.swap(start, index);
        permute_f3(items, start + 1, out);
        items.swap(start, index);
    }
}

fn f3_permutations() -> Vec<[F3PermEvent; 5]> {
    let mut out = Vec::new();
    let mut items = F3_EVENTS;
    permute_f3(&mut items, 0, &mut out);
    out
}

fn f3_event(
    event: F3PermEvent,
    state: &mut ThreadModeState,
    true_mode: &mut PermissionMode,
    command_target: &mut Option<PermissionMode>,
    next_order: &mut u64,
) -> bool {
    match event {
        F3PermEvent::ChoiceOne => {
            state.choose_mode(Unrestricted);
            match state.begin_send("c1".to_string()) {
                ModeSendDecision::StartModeCommand(command) => {
                    *command_target = Some(command.input.permission_mode);
                    false
                }
                ModeSendDecision::SendMessage => true,
                ModeSendDecision::DoNothing => false,
            }
        }
        F3PermEvent::ChoiceTwo => {
            state.choose_mode(AskFirst);
            false
        }
        F3PermEvent::RepeatOld => {
            state.apply_thread_mode(AskFirst, 1);
            false
        }
        F3PermEvent::OtherClient => {
            let order = *next_order;
            *next_order += 1;
            *true_mode = AcceptEdits;
            state.apply_thread_mode(AcceptEdits, order);
            false
        }
        F3PermEvent::Reply => {
            let reply_order = if let Some(target) = *command_target {
                *true_mode = target;
                let order = *next_order;
                *next_order += 1;
                order
            } else {
                0
            };
            let outcome =
                state.on_command_finished("c1", Ok(()), Some("t1"), reply_order, "c2".to_string());
            matches!(outcome, ModeCommandOutcome::SendMessage)
        }
    }
}

#[test]
fn f3_all_event_orders_send_only_when_server_mode_equals_screen_mode() {
    let mut ran = 0;
    let mut sends = 0;
    for order in f3_permutations() {
        ran += 1;
        let mut state = ThreadModeState::new("t1", AskFirst, 1);
        let mut true_mode = AskFirst;
        let mut command_target = None;
        let mut next_order = 2;
        for event in order {
            if f3_event(
                event,
                &mut state,
                &mut true_mode,
                &mut command_target,
                &mut next_order,
            ) {
                assert_eq!(true_mode, state.shown_mode(&[]));
                sends += 1;
            }
        }
    }
    assert_eq!(ran, 120);
    assert!(sends > 0);
}

#[test]
fn w4_lost_reply_then_old_mode_still_sends_a_command() {
    let mut state = ThreadModeState::new("t1", AskFirst, 1);
    state.choose_mode(Unrestricted);
    assert!(matches!(
        state.begin_send("c1".to_string()),
        ModeSendDecision::StartModeCommand(_)
    ));
    let lost = state.on_command_lost("c1", "connection lost".to_string());
    assert!(matches!(lost, ModeCommandOutcome::Uncertain { .. }));
    assert!(!state.confirmed_known);
    assert_eq!(state.confirmed_mode, AskFirst);
    state.choose_mode(AskFirst);
    let next = state.begin_send("c2".to_string());
    let ModeSendDecision::StartModeCommand(command) = next else {
        panic!("expected a mode command");
    };
    assert_eq!(command.input.permission_mode, AskFirst);
    let outcome = state.on_command_finished("c2", Ok(()), Some("t1"), 3, "c3".to_string());
    assert_eq!(outcome, ModeCommandOutcome::SendMessage);
}

#[test]
fn w4_lost_reply_with_live_data_before_send_still_sends_a_command() {
    let mut state = ThreadModeState::new("t1", AskFirst, 1);
    state.choose_mode(Unrestricted);
    assert!(matches!(
        state.begin_send("c1".to_string()),
        ModeSendDecision::StartModeCommand(_)
    ));
    let lost = state.on_command_lost("c1", "connection lost".to_string());
    assert!(matches!(lost, ModeCommandOutcome::Uncertain { .. }));
    state.apply_thread_mode(Unrestricted, 2);
    assert!(state.confirmed_known);
    assert_eq!(state.confirmed_mode, Unrestricted);
    state.choose_mode(AskFirst);
    let next = state.begin_send("c2".to_string());
    let ModeSendDecision::StartModeCommand(command) = next else {
        panic!("expected a mode command");
    };
    assert_eq!(command.input.permission_mode, AskFirst);
}

#[test]
fn w4_server_refusal_is_not_a_lost_reply() {
    let mut state = ThreadModeState::new("t1", AskFirst, 1);
    state.choose_mode(Unrestricted);
    assert!(matches!(
        state.begin_send("c1".to_string()),
        ModeSendDecision::StartModeCommand(_)
    ));
    let refused = state.on_command_finished(
        "c1",
        Err("denied".to_string()),
        Some("t1"),
        0,
        "c2".to_string(),
    );
    assert!(matches!(refused, ModeCommandOutcome::Failed { .. }));
    assert!(state.confirmed_known);
    assert_eq!(state.confirmed_mode, AskFirst);
    state.choose_mode(AskFirst);
    assert_eq!(
        state.begin_send("c2".to_string()),
        ModeSendDecision::SendMessage
    );
}

#[test]
fn z3_only_idle_known_mode_state_can_be_forgotten() {
    let mut state = ThreadModeState::new("t1", AskFirst, 1);
    assert!(state.can_forget());
    state.choose_mode(Unrestricted);
    assert!(!state.can_forget());
    assert!(matches!(
        state.begin_send("c1".to_string()),
        ModeSendDecision::StartModeCommand(_)
    ));
    assert!(!state.can_forget());
    assert!(matches!(
        state.on_command_lost("c1", "lost".to_string()),
        ModeCommandOutcome::Uncertain { .. }
    ));
    assert!(!state.can_forget());
    state.apply_thread_mode(Unrestricted, 2);
    assert!(state.can_forget());
}

#[test]
fn z5_live_position_must_reach_the_reply_order_before_forget() {
    let mut state = ThreadModeState::new("t1", AskFirst, 1);
    state.choose_mode(Unrestricted);
    assert!(matches!(
        state.begin_send("c1".to_string()),
        ModeSendDecision::StartModeCommand(_)
    ));
    let outcome = state.on_command_finished("c1", Ok(()), Some("t1"), 5, "c2".to_string());
    assert_eq!(outcome, ModeCommandOutcome::SendMessage);
    assert!(!state.can_forget());
    state.apply_thread_mode(AskFirst, 1);
    assert_eq!(state.shown_mode(&[]), Unrestricted);
    assert!(!state.can_forget());
    state.apply_thread_mode(Unrestricted, 5);
    assert!(state.can_forget());
}

#[derive(Default)]
struct StandInCall {
    calls: Arc<Mutex<Vec<(String, SetThreadPermissionModeInput)>>>,
}

impl StandInCall {
    fn calls(&self) -> Vec<(String, SetThreadPermissionModeInput)> {
        self.calls.lock().expect("calls").clone()
    }
}

impl SetPermissionModeCall for StandInCall {
    fn start_set_permission_mode(&self, command_id: String, input: SetThreadPermissionModeInput) {
        self.calls.lock().expect("calls").push((command_id, input));
    }
}
