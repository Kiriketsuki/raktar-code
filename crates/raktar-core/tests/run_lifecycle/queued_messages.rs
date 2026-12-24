use super::*;
use raktar_core::{
    ACTIVITY_ITEM_STATUS_FAILED, ACTIVITY_ITEM_TYPE_ERROR, ATTEMPT_STATUS_CANCELLED,
    ATTEMPT_STATUS_FAILED, EditQueuedMessage, ID_MAX_LENGTH, MESSAGE_TEXT_MAX_UTF16,
    RemoveQueuedMessage, START_TURN_ACTION_KIND, StartupRecovery, THREAD_STATUS_CANCELLED,
    THREAD_STATUS_COMPLETED, THREAD_STATUS_FAILED, THREAD_STATUS_INTERRUPTED,
    THREAD_STATUS_PREPARING, THREAD_STATUS_QUEUED, THREAD_STATUS_RUNNING, THREAD_STATUS_STARTING,
    ThreadError, decide_edit_queued_message, decide_remove_queued_message, decide_startup_recovery,
    text::utf16_length,
};
use raktar_messages::{QueuedMessage, Value, record_field};

const ASTRAL_CHAR: char = '\u{10400}';
const ASTRAL_LIMIT_COUNT: usize = MESSAGE_TEXT_MAX_UTF16 / 2;
const OVERLONG_ASCII_COUNT: usize = 200_000;
const OVER_LIMIT_ASTRAL_ID_COUNT: usize = (ID_MAX_LENGTH / 2) + 1;
const SECOND_THREAD_ID: &str = "thread-2";
const DELETED_THREAD_ID: &str = "thread-deleted";
const OTHER_RUN_ID: &str = "run-other";
const OTHER_ATTEMPT_ID: &str = "attempt-other";
const OTHER_MESSAGE_ID: &str = "message-other";
const EDITED_SECRET: &str = "secret updated text";
const EDITED_WITH_SPACES: &str = "  secret updated text  ";
const HELD_EDIT_TEXT: &str = "Held edit text";
const OVERLONG_TAG: &str = "message-too-long";

fn edit_command(command_id: &str, thread_id: &str, run_id: &str, text: &str) -> EditQueuedMessage {
    EditQueuedMessage {
        command_id: command_id.to_string(),
        event_id: format!("evt-{command_id}"),
        occurred_at: TIME_3.to_string(),
        thread_id: thread_id.to_string(),
        run_id: run_id.to_string(),
        text: text.to_string(),
    }
}

fn remove_command(command_id: &str, thread_id: &str, run_id: &str) -> RemoveQueuedMessage {
    RemoveQueuedMessage {
        command_id: command_id.to_string(),
        event_id: format!("evt-{command_id}"),
        occurred_at: TIME_3.to_string(),
        thread_id: thread_id.to_string(),
        run_id: run_id.to_string(),
    }
}

fn queue_three_behind_running() -> DecisionState {
    let state = running_state();
    let (state, _) = send_message_state(state, "cmd-q2", "run-2", DeliveryChoice::Queue);
    let (state, _) = send_message_state(state, "cmd-q3", "run-3", DeliveryChoice::Queue);
    let (state, _) = send_message_state(state, "cmd-q4", "run-4", DeliveryChoice::Queue);
    state
}

fn action_run_id(action: &raktar_messages::ActionRequest) -> &str {
    match record_field(&action.request_body, "run_id") {
        Ok(Value::Text(text)) => text.as_str(),
        other => panic!("missing run id: {other:?}"),
    }
}

fn error_items(decision: &RunDecision) -> Vec<ActivityItemRecord> {
    let mut items = Vec::new();
    collect_item_events(decision, &mut items);
    items
        .into_iter()
        .filter(|item| item.item_type == ACTIVITY_ITEM_TYPE_ERROR)
        .collect()
}

fn assert_error_tag(item: &ActivityItemRecord, expected: &str) {
    let tag = match record_field(&item.body, "tag") {
        Ok(Value::Text(text)) => text.as_str(),
        other => panic!("missing error tag: {other:?}"),
    };
    assert_eq!(tag, expected);
}

fn run_ordinals(state: &DecisionState) -> Vec<u64> {
    state
        .thread_runs(THREAD_ID)
        .into_iter()
        .map(|run| run.ordinal)
        .collect()
}

fn create_extra_thread(state: DecisionState, thread_id: &str, cmd_id: &str) -> DecisionState {
    let command = Command::CreateThread(CreateThread {
        command_id: cmd_id.to_string(),
        event_id: format!("evt-{cmd_id}"),
        occurred_at: TIME.to_string(),
        thread_id: thread_id.to_string(),
        project_id: PROJECT_ID.to_string(),
        title: "Extra thread".to_string(),
        provider: PROVIDER.to_string(),
        model: MODEL.to_string(),
        permission_mode: PERMISSION_MODE_UNRESTRICTED.to_string(),
        work_style: WORK_STYLE_NORMAL.to_string(),
    });
    let decision = decide(&state, &command).expect("create extra thread");
    let mut next = state;
    for event in &decision.events {
        next = apply(next, event).expect("apply extra thread");
    }
    next
}

fn delete_thread(state: DecisionState, thread_id: &str, cmd_id: &str) -> DecisionState {
    let command = Command::DeleteThread(raktar_core::DeleteThread {
        command_id: cmd_id.to_string(),
        event_id: format!("evt-{cmd_id}"),
        occurred_at: TIME_2.to_string(),
        thread_id: thread_id.to_string(),
        open_items: Vec::new(),
    });
    let decision = decide(&state, &command).expect("delete thread");
    let mut next = state;
    for event in &decision.events {
        next = apply(next, event).expect("apply delete thread");
    }
    next
}

fn assert_refused_in_state(state: &DecisionState, run_id: &str, expected_status: &str) {
    assert_eq!(state.run(run_id).expect("run").status, expected_status);
    let expected = Err(CoreError::Run(RunError::InvalidRunState {
        status: expected_status.to_string(),
    }));
    let edit = edit_command("cmd-bad-edit", THREAD_ID, run_id, "Updated");
    assert_eq!(decide_edit_queued_message(state, &edit), expected);
    let remove = remove_command("cmd-bad-remove", THREAD_ID, run_id);
    assert_eq!(decide_remove_queued_message(state, &remove), expected);
}

fn assert_invalid_id(state: &DecisionState, thread_id: &str, run_id: &str, command_id: &str) {
    let expected = Err(CoreError::Thread(ThreadError::InvalidId));
    let edit = edit_command(command_id, thread_id, run_id, "Valid text");
    assert_eq!(decide_edit_queued_message(state, &edit), expected);
    let remove = remove_command(command_id, thread_id, run_id);
    assert_eq!(decide_remove_queued_message(state, &remove), expected);
}

fn assert_overlong_failure(state: &DecisionState, decision: &RunDecision, run_id: &str) {
    let attempt_id = format!("attempt-{run_id}");
    let run = state.run(run_id).expect("failed run");
    assert_eq!(run.status, THREAD_STATUS_FAILED);
    assert_eq!(run.completed_at.as_deref(), Some(TIME_3));
    assert!(run.queued_message.is_none());
    let attempt = state.attempt(&attempt_id).expect("failed attempt");
    assert_eq!(attempt.status, ATTEMPT_STATUS_FAILED);
    assert_eq!(attempt.completed_at.as_deref(), Some(TIME_3));
    let item = error_items(decision)
        .into_iter()
        .find(|item| item.run_id.as_deref() == Some(run_id))
        .expect("error item");
    assert_eq!(item.item_type, ACTIVITY_ITEM_TYPE_ERROR);
    assert_eq!(item.status, ACTIVITY_ITEM_STATUS_FAILED);
    assert_error_tag(&item, OVERLONG_TAG);
}

fn assert_run_cancelled(state: &DecisionState, run_id: &str, attempt_id: &str) {
    let run = state.run(run_id).expect("cancelled run");
    assert_eq!(run.status, THREAD_STATUS_CANCELLED);
    assert_eq!(run.completed_at.as_deref(), Some(TIME_3));
    assert!(run.queued_message.is_none());
    assert!(!run.on_hold);
    let attempt = state.attempt(attempt_id).expect("cancelled attempt");
    assert_eq!(attempt.status, ATTEMPT_STATUS_CANCELLED);
    assert_eq!(attempt.completed_at.as_deref(), Some(TIME_3));
}

fn assert_held_edit_keeps_queue(state: DecisionState, original_model: &str) {
    let stopped = decide_stop_thread(&state, &stop_command("cmd-stop", TIME_3)).expect("stop");
    let state = apply_run(state, &stopped);
    assert!(state.run("run-2").expect("run 2").on_hold);
    assert!(state.run("run-3").expect("run 3").on_hold);
    assert!(state.run("run-4").expect("run 4").on_hold);
    let held_edit = edit_command("cmd-edit-3-held", THREAD_ID, "run-3", HELD_EDIT_TEXT);
    let held_decision = decide_edit_queued_message(&state, &held_edit).expect("edit held run 3");
    let state = apply_run(state, &held_decision);
    let held_3 = state.run("run-3").expect("held run 3");
    assert_eq!(
        held_3.queued_message.as_ref().expect("msg").text,
        HELD_EDIT_TEXT
    );
    assert!(held_3.on_hold);
    assert_eq!(held_3.model, original_model);
    assert!(state.run("run-2").expect("run 2").on_hold);
    assert!(state.run("run-4").expect("run 4").on_hold);
    assert_eq!(run_ordinals(&state), vec![1, 2, 3, 4]);
}

#[test]
fn a7_b28_b29_b33_edit_keeps_place_hold_and_model_among_three_waiting_messages() {
    let state = queue_three_behind_running();
    let before_2 = state.run("run-2").expect("run 2").clone();
    let before_3 = state.run("run-3").expect("run 3").clone();
    let before_3_msg = before_3.queued_message.clone().expect("queued msg 3");
    let before_4 = state.run("run-4").expect("run 4").clone();
    assert_eq!(run_ordinals(&state), vec![1, 2, 3, 4]);
    assert!(!before_3.on_hold);

    let edit = edit_command("cmd-edit-3", THREAD_ID, "run-3", EDITED_WITH_SPACES);
    let debug = format!("{edit:?}");
    assert!(!debug.contains(EDITED_SECRET));
    let decision = decide_edit_queued_message(&state, &edit).expect("edit run 3");
    assert_eq!(
        decision.reply,
        RunReply::QueuedMessageEdited {
            thread_id: THREAD_ID.to_string(),
            run_id: "run-3".to_string(),
        }
    );
    let mut items = Vec::new();
    collect_item_events(&decision, &mut items);
    assert!(items.is_empty());

    let state = apply_run(state, &decision);
    let after_3 = state.run("run-3").expect("run 3 after edit");
    let after_3_msg = after_3.queued_message.as_ref().expect("queued msg 3");
    assert_eq!(after_3_msg.text, EDITED_WITH_SPACES);
    assert_eq!(after_3_msg.message_id, before_3_msg.message_id);
    assert_eq!(after_3_msg.maker, before_3_msg.maker);
    assert_eq!(after_3_msg.created_at, before_3_msg.created_at);
    assert_eq!(after_3.ordinal, before_3.ordinal);
    assert!(!after_3.on_hold);
    assert_eq!(after_3.model, before_3.model);
    assert_eq!(run_ordinals(&state), vec![1, 2, 3, 4]);
    assert_eq!(state.run("run-2").expect("run 2"), &before_2);
    assert_eq!(state.run("run-4").expect("run 4"), &before_4);
    assert_held_edit_keeps_queue(state, &before_3.model);
}

fn assert_blank_and_bad_ids_refused(state: &DecisionState) {
    let original_text = state
        .run("run-2")
        .expect("run 2")
        .queued_message
        .as_ref()
        .expect("msg 2")
        .text
        .clone();
    let blank = edit_command("cmd-blank-1", THREAD_ID, "run-2", "");
    assert_eq!(
        decide_edit_queued_message(state, &blank),
        Err(CoreError::Run(RunError::BlankEditText))
    );
    let spaces = edit_command("cmd-blank-2", THREAD_ID, "run-2", "  \t\n\u{00A0}  ");
    assert_eq!(
        decide_edit_queued_message(state, &spaces),
        Err(CoreError::Run(RunError::BlankEditText))
    );
    assert_eq!(
        state
            .run("run-2")
            .expect("run 2")
            .queued_message
            .as_ref()
            .expect("msg 2")
            .text,
        original_text
    );
    let too_long_ascii = "a".repeat(ID_MAX_LENGTH + 1);
    let too_long_astral = ASTRAL_CHAR.to_string().repeat(OVER_LIMIT_ASTRAL_ID_COUNT);
    assert_invalid_id(state, &too_long_ascii, "run-2", "cmd-id-1");
    assert_invalid_id(state, THREAD_ID, &too_long_astral, "cmd-id-2");
    assert_invalid_id(state, THREAD_ID, "run-2", &too_long_ascii);
    assert_invalid_id(state, "   ", "run-2", "cmd-id-3");
}

fn assert_missing_thread_refused(state: DecisionState) -> DecisionState {
    let state = create_extra_thread(state, DELETED_THREAD_ID, "cmd-del-create");
    let state = delete_thread(state, DELETED_THREAD_ID, "cmd-del");
    let missing_thread = Err(CoreError::Thread(ThreadError::ThreadNotFound));
    assert_eq!(
        decide_edit_queued_message(
            &state,
            &edit_command("cmd-miss-t", "no-thread", "run-2", "Text")
        ),
        missing_thread
    );
    assert_eq!(
        decide_remove_queued_message(
            &state,
            &remove_command("cmd-del-t", DELETED_THREAD_ID, "run-2")
        ),
        missing_thread
    );
    state
}

fn assert_missing_or_foreign_run_refused(state: DecisionState) {
    let state = create_extra_thread(state, SECOND_THREAD_ID, "cmd-t2");
    let other_send = SendMessage {
        command_id: "cmd-other-send".to_string(),
        event_id: "evt-other-send".to_string(),
        occurred_at: TIME_2.to_string(),
        thread_id: SECOND_THREAD_ID.to_string(),
        message_id: OTHER_MESSAGE_ID.to_string(),
        text: "Other thread message".to_string(),
        delivery: DeliveryChoice::Queue,
        run_id: OTHER_RUN_ID.to_string(),
        attempt_id: OTHER_ATTEMPT_ID.to_string(),
        message_id_exists: false,
        open_items: Vec::new(),
    };
    let other_decision = decide_send_message(&state, &other_send).expect("other send");
    let state = apply_run(state, &other_decision);
    let missing_run = Err(CoreError::Run(RunError::RunNotFound));
    let checks = [
        decide_edit_queued_message(
            &state,
            &edit_command("cmd-no-run", THREAD_ID, "missing-run", "Text"),
        ),
        decide_remove_queued_message(
            &state,
            &remove_command("cmd-rm-no-run", THREAD_ID, "missing"),
        ),
        decide_edit_queued_message(
            &state,
            &edit_command("cmd-other-run", THREAD_ID, OTHER_RUN_ID, "Text"),
        ),
        decide_remove_queued_message(
            &state,
            &remove_command("cmd-rm-other-run", THREAD_ID, OTHER_RUN_ID),
        ),
    ];
    for result in checks {
        assert_eq!(result, missing_run);
    }
}

fn assert_all_non_queued_states_refused() {
    let preparing = create_first_message_state(THREAD_ID);
    assert_refused_in_state(&preparing, RUN_ID, THREAD_STATUS_PREPARING);
    let (starting, _) = workspace_ready(preparing, "cmd-ready", RUN_ID);
    assert_refused_in_state(&starting, RUN_ID, THREAD_STATUS_STARTING);
    let (running, _) = turn_started(starting, "cmd-start", RUN_ID, ATTEMPT_ID);
    assert_refused_in_state(&running, RUN_ID, THREAD_STATUS_RUNNING);
    let (completed, _) = turn_ended(
        running.clone(),
        "cmd-end-c",
        RUN_ID,
        ATTEMPT_ID,
        TurnEndState::Completed,
    );
    assert_refused_in_state(&completed, RUN_ID, THREAD_STATUS_COMPLETED);
    let (interrupted, _) = turn_ended(
        running.clone(),
        "cmd-end-i",
        RUN_ID,
        ATTEMPT_ID,
        TurnEndState::Interrupted,
    );
    assert_refused_in_state(&interrupted, RUN_ID, THREAD_STATUS_INTERRUPTED);
    let (failed, _) = turn_ended(
        running.clone(),
        "cmd-end-f",
        RUN_ID,
        ATTEMPT_ID,
        TurnEndState::Failed,
    );
    assert_refused_in_state(&failed, RUN_ID, THREAD_STATUS_FAILED);
    let (cancelled, _) = turn_ended(
        running,
        "cmd-end-x",
        RUN_ID,
        ATTEMPT_ID,
        TurnEndState::Cancelled,
    );
    assert_refused_in_state(&cancelled, RUN_ID, THREAD_STATUS_CANCELLED);
}

#[test]
fn a7_b30_b34_b41_b42_e1_e2_e3_edit_and_remove_refuse_bad_inputs_and_non_queued_runs() {
    let state = queue_three_behind_running();
    assert_blank_and_bad_ids_refused(&state);
    let state = assert_missing_thread_refused(state);
    assert_missing_or_foreign_run_refused(state);
    assert_all_non_queued_states_refused();
}

fn requeued_solo_state() -> DecisionState {
    let (solo, _) = send_message_state(
        idle_thread_state(),
        "cmd-solo",
        RUN_ID,
        DeliveryChoice::Automatic,
    );
    let recovery = StartupRecovery {
        command_id: "cmd-recover".to_string(),
        event_id: "evt-recover".to_string(),
        occurred_at: TIME_2.to_string(),
        begun_start_run_ids: Vec::new(),
        queued_messages: vec![QueuedMessage {
            message_id: "message-run-1".to_string(),
            maker: "user".to_string(),
            text: "Text for run-1".to_string(),
            created_at: TIME_2.to_string(),
        }],
        open_items: Vec::new(),
    };
    let recovered = decide_startup_recovery(&solo, &recovery).expect("recover solo run");
    let solo = apply_run(solo, &recovered);
    assert_eq!(
        solo.run(RUN_ID).expect("run 1").status,
        THREAD_STATUS_QUEUED
    );
    assert!(solo.run(RUN_ID).expect("run 1").on_hold);
    solo
}

fn assert_remove_solo_requeued_run() {
    let solo = requeued_solo_state();
    let rm_solo = remove_command("cmd-rm-solo", THREAD_ID, RUN_ID);
    let removed_solo = decide_remove_queued_message(&solo, &rm_solo).expect("remove solo");
    let mut solo_items = Vec::new();
    collect_item_events(&removed_solo, &mut solo_items);
    assert!(solo_items.is_empty());
    let solo = apply_run(solo, &removed_solo);
    assert_run_cancelled(&solo, RUN_ID, ATTEMPT_ID);
    assert_eq!(thread_status(&solo), THREAD_STATUS_CANCELLED);
}

#[test]
fn b29_b118_edit_of_requeued_run_emits_item_before_run_updated() {
    let solo = requeued_solo_state();
    let edit = edit_command("cmd-edit-solo", THREAD_ID, RUN_ID, HELD_EDIT_TEXT);
    let edited = decide_edit_queued_message(&solo, &edit).expect("edit requeued run");
    assert_eq!(edited.events.len(), 2);
    assert_eq!(
        edited.events[0].event_type,
        raktar_core::ACTIVITY_ITEM_CHANGED_EVENT
    );
    assert_eq!(edited.events[1].event_type, raktar_core::RUN_UPDATED_EVENT);
}

#[test]
fn a7_b31_b32_b33_e4_e5_e16_remove_cancels_run_and_attempt_and_sets_thread_status() {
    let state = queue_three_behind_running();
    let rm_3 = remove_command("cmd-rm-3", THREAD_ID, "run-3");
    let removed_3 = decide_remove_queued_message(&state, &rm_3).expect("remove run 3");
    assert_eq!(
        removed_3.reply,
        RunReply::QueuedMessageRemoved {
            thread_id: THREAD_ID.to_string(),
            run_id: "run-3".to_string(),
        }
    );
    let mut items = Vec::new();
    collect_item_events(&removed_3, &mut items);
    assert!(items.is_empty());
    let state = apply_run(state, &removed_3);
    assert_run_cancelled(&state, "run-3", "attempt-run-3");
    assert_eq!(thread_status(&state), THREAD_STATUS_QUEUED);
    assert_eq!(
        state.run("run-2").expect("run 2").status,
        THREAD_STATUS_QUEUED
    );
    assert!(!state.run("run-2").expect("run 2").on_hold);
    assert_eq!(
        state.run("run-4").expect("run 4").status,
        THREAD_STATUS_QUEUED
    );
    assert!(!state.run("run-4").expect("run 4").on_hold);
    assert_eq!(run_ordinals(&state), vec![1, 2, 3, 4]);

    let stopped = decide_stop_thread(&state, &stop_command("cmd-stop", TIME_3)).expect("stop");
    let state = apply_run(state, &stopped);
    assert_eq!(thread_status(&state), THREAD_STATUS_RUNNING);
    let rm_2 = remove_command("cmd-rm-2", THREAD_ID, "run-2");
    let removed_2 = decide_remove_queued_message(&state, &rm_2).expect("remove held run 2");
    let state = apply_run(state, &removed_2);
    assert_run_cancelled(&state, "run-2", "attempt-run-2");
    assert_eq!(thread_status(&state), THREAD_STATUS_RUNNING);
    let run_4 = state.run("run-4").expect("run 4");
    assert_eq!(run_4.status, THREAD_STATUS_QUEUED);
    assert!(run_4.on_hold);
    assert_eq!(run_4.ordinal, 4);
    assert_remove_outlived_single_queued_run();
    assert_remove_solo_requeued_run();
}

fn assert_remove_outlived_single_queued_run() {
    let state = running_state();
    let (state, _) = send_message_state(state, "cmd-e4-q2", "run-2", DeliveryChoice::Queue);
    assert_eq!(thread_status(&state), THREAD_STATUS_QUEUED);
    let rm = remove_command("cmd-e4-rm", THREAD_ID, "run-2");
    let removed = decide_remove_queued_message(&state, &rm).expect("remove outlived run 2");
    let state = apply_run(state, &removed);
    assert_run_cancelled(&state, "run-2", "attempt-run-2");
    assert_eq!(thread_status(&state), THREAD_STATUS_RUNNING);
}

fn edit_and_apply(state: DecisionState, cmd_id: &str, run_id: &str, text: &str) -> DecisionState {
    let decision =
        decide_edit_queued_message(&state, &edit_command(cmd_id, THREAD_ID, run_id, text))
            .expect("edit queued message");
    apply_run(state, &decision)
}

fn assert_solo_overlong_fails_thread(one_over: &str) {
    let solo = running_state();
    let (solo, _) = send_message_state(solo, "cmd-solo-q2", "run-2", DeliveryChoice::Queue);
    let solo = edit_and_apply(solo, "cmd-solo-e2", "run-2", one_over);
    let (solo, solo_ended) = turn_ended(
        solo,
        "cmd-solo-end",
        RUN_ID,
        ATTEMPT_ID,
        TurnEndState::Completed,
    );
    assert_overlong_failure(&solo, &solo_ended, "run-2");
    assert!(solo_ended.queued_actions.is_empty());
    assert_eq!(thread_status(&solo), THREAD_STATUS_FAILED);
}

fn assert_queued_text(state: &DecisionState, run_id: &str, expected: &str) {
    let text = &state
        .run(run_id)
        .expect("run")
        .queued_message
        .as_ref()
        .expect("queued message")
        .text;
    assert!(text == expected, "queued text mismatch for {run_id}");
}

fn assert_single_start_action(state: &DecisionState, decision: &RunDecision, run_id: &str) {
    assert_eq!(decision.queued_actions.len(), 1);
    assert_eq!(decision.queued_actions[0].kind, START_TURN_ACTION_KIND);
    assert_eq!(action_run_id(&decision.queued_actions[0]), run_id);
    assert_eq!(
        state.run(run_id).expect("run").status,
        THREAD_STATUS_STARTING
    );
}

fn assert_run_updated_before_items(decision: &RunDecision, run_id: &str, expected_status: &str) {
    let run_pos = decision
        .events
        .iter()
        .position(|event| {
            event.event_type == raktar_core::RUN_UPDATED_EVENT
                && event.run_id.as_deref() == Some(run_id)
                && matches!(
                    record_field(&event.payload, "status"),
                    Ok(Value::Text(status)) if status == expected_status
                )
        })
        .expect("run updated event");
    let first_item_pos = decision
        .events
        .iter()
        .position(|event| {
            event.event_type == raktar_core::ACTIVITY_ITEM_CHANGED_EVENT
                && event.run_id.as_deref() == Some(run_id)
        })
        .expect("activity item event");
    assert!(run_pos < first_item_pos);
}

#[test]
fn a12_b44_edit_stores_overlong_text_and_run_start_applies_04_b8_limit() {
    let exact_limit = ASTRAL_CHAR.to_string().repeat(ASTRAL_LIMIT_COUNT);
    let one_over = format!("{exact_limit}a");
    let far_over = "x".repeat(OVERLONG_ASCII_COUNT);
    assert_eq!(utf16_length(&exact_limit), MESSAGE_TEXT_MAX_UTF16);
    assert_eq!(utf16_length(&one_over), MESSAGE_TEXT_MAX_UTF16 + 1);

    let state = running_state();
    let (state, _) = send_message_state(state, "cmd-q2", "run-2", DeliveryChoice::Queue);
    let (state, _) = send_message_state(state, "cmd-q3", "run-3", DeliveryChoice::Queue);
    let (state, _) = send_message_state(state, "cmd-q4", "run-4", DeliveryChoice::Queue);
    let (state, _) = send_message_state(state, "cmd-q5", "run-5", DeliveryChoice::Queue);
    let state = edit_and_apply(state, "cmd-e2", "run-2", &exact_limit);
    let state = edit_and_apply(state, "cmd-e3", "run-3", &one_over);
    let state = edit_and_apply(state, "cmd-e4", "run-4", &far_over);
    assert_queued_text(&state, "run-2", &exact_limit);
    assert_queued_text(&state, "run-3", &one_over);
    assert_queued_text(&state, "run-4", &far_over);

    let (state, ended_1) = turn_ended(
        state,
        "cmd-end-1",
        RUN_ID,
        ATTEMPT_ID,
        TurnEndState::Completed,
    );
    assert_single_start_action(&state, &ended_1, "run-2");
    assert_run_updated_before_items(&ended_1, "run-2", THREAD_STATUS_STARTING);

    let (state, _) = turn_started(state, "cmd-start-2", "run-2", "attempt-run-2");
    let (state, ended_2) = turn_ended(
        state,
        "cmd-end-2",
        "run-2",
        "attempt-run-2",
        TurnEndState::Completed,
    );
    assert_overlong_failure(&state, &ended_2, "run-3");
    assert_overlong_failure(&state, &ended_2, "run-4");
    assert_run_updated_before_items(&ended_2, "run-3", THREAD_STATUS_FAILED);
    assert_run_updated_before_items(&ended_2, "run-4", THREAD_STATUS_FAILED);
    assert_single_start_action(&state, &ended_2, "run-5");
    assert_solo_overlong_fails_thread(&one_over);
}
