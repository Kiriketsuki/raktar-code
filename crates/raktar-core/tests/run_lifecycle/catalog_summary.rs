use super::*;
use raktar_core::{
    RenameThread, THREAD_CATALOG_RECORD_KIND, THREAD_STATUS_INTERRUPTED,
    read_thread_catalog_summary, thread_catalog_changes,
};

fn expect_summary_text(changes: &[ReadModelChange]) -> String {
    read_model_text(changes, THREAD_CATALOG_RECORD_KIND, THREAD_ID).expect("summary record")
}

fn apply_recorded(
    mut state: DecisionState,
    events: &[raktar_messages::Event],
    texts: &mut Vec<String>,
) -> DecisionState {
    for event in events {
        state = apply(state, event).expect("apply");
        texts.push(to_text(event).expect("encode event"));
    }
    state
}

fn create_and_start_queued_run(
    mut state: DecisionState,
    mut texts: Vec<String>,
) -> (DecisionState, Vec<String>) {
    let create = create_first_message_command("cmd-first", "evt-first", THREAD_ID);
    let decision = decide_create_thread_with_first_message(&state, &create).expect("create");
    let _create_summary = expect_summary_text(&decision.read_model_changes);
    state = apply_run_recorded(state, &decision, &mut texts);
    let (ready, ready_decision) = workspace_ready(state, "cmd-ready", RUN_ID);
    let _ready_summary = expect_summary_text(&ready_decision.read_model_changes);
    state = ready;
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
    let started_decision = decide_turn_started(&state, &started).expect("started");
    let _started_summary = expect_summary_text(&started_decision.read_model_changes);
    state = apply_run_recorded(state, &started_decision, &mut texts);
    let queued = send_command(
        "cmd-queued",
        "run-2",
        "attempt-run-2",
        DeliveryChoice::Queue,
    );
    let queued_decision = decide_send_message(&state, &queued).expect("queued");
    state = apply_run_recorded(state, &queued_decision, &mut texts);
    (state, texts)
}

#[test]
fn b30_b3_catalog_summary_rebuild_matches_live_path() {
    let (state, texts) = recorded_base_state();
    let (mut state, mut texts) = create_and_start_queued_run(state, texts);
    let rename = Command::RenameThread(RenameThread {
        command_id: "cmd-rename".to_string(),
        event_id: "evt-rename".to_string(),
        occurred_at: TIME_2.to_string(),
        thread_id: THREAD_ID.to_string(),
        title: "Renamed".to_string(),
    });
    let rename_decision = decide(&state, &rename).expect("rename");
    assert!(
        read_model_text(
            &rename_decision.read_model_changes,
            THREAD_CATALOG_RECORD_KIND,
            THREAD_ID
        )
        .is_none()
    );
    state = apply_recorded(state, &rename_decision.events, &mut texts);
    let stop = stop_command("cmd-stop", TIME_3);
    let stop_decision = decide_stop_thread(&state, &stop).expect("stop");
    state = apply_run_recorded(state, &stop_decision, &mut texts);
    let ended = TurnEnded {
        command_id: "cmd-end".to_string(),
        event_id: "evt-end".to_string(),
        occurred_at: TIME_3.to_string(),
        run_id: RUN_ID.to_string(),
        attempt_id: ATTEMPT_ID.to_string(),
        state: TurnEndState::Interrupted,
    };
    let end_decision = decide_turn_ended(&state, &ended).expect("ended");
    let live_summary = expect_summary_text(&end_decision.read_model_changes);
    let _ = apply_run_recorded(state, &end_decision, &mut texts);
    let rebuilt = rebuild(&texts).expect("rebuild");
    let rebuilt_changes = thread_catalog_changes(&rebuilt).expect("rebuilt changes");
    assert_eq!(expect_summary_text(&rebuilt_changes), live_summary);
    let summary = read_thread_catalog_summary(&live_summary).expect("summary");
    assert_eq!(summary.last_person_message_at.as_deref(), Some(TIME_2));
    assert_eq!(
        summary.presented_run.expect("presented run").status,
        THREAD_STATUS_INTERRUPTED
    );
}
