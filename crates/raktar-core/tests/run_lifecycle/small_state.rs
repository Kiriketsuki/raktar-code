use super::*;
use raktar_core::{
    ACTIVITY_ITEM_CHANGED_EVENT, ACTIVITY_ITEM_TYPE_MESSAGE, FIRST_ITEM_NUMBER, FIRST_RUN_ORDINAL,
    RUN_ORDINAL_STRIDE, rebuild_with_item_places_and_stream_positions,
};
use raktar_messages::{
    ActivityItemChanged, ActivityItemRecord, FromValue, ToValue, Value, from_text,
};

fn item_event(index: u64, item: &ActivityItemRecord) -> raktar_messages::Event {
    raktar_messages::Event {
        event_sequence: 0,
        event_id: format!("evt-item-{index}"),
        command_id: None,
        stream: raktar_core::thread_stream(THREAD_ID),
        stream_position: 100 + index,
        event_type: ACTIVITY_ITEM_CHANGED_EVENT.to_string(),
        occurred_at: TIME_3.to_string(),
        run_id: Some(RUN_ID.to_string()),
        turn_step_id: None,
        payload: ActivityItemChanged {
            item: item.clone(),
            continues_from: None,
        }
        .to_value(),
    }
}

fn test_item(number: u64, text: String) -> ActivityItemRecord {
    let ordinal = FIRST_RUN_ORDINAL * RUN_ORDINAL_STRIDE + number;
    ActivityItemRecord {
        item_id: format!("agent-item-{number}"),
        thread_id: THREAD_ID.to_string(),
        run_id: Some(RUN_ID.to_string()),
        attempt_id: Some(ATTEMPT_ID.to_string()),
        ordinal,
        item_type: ACTIVITY_ITEM_TYPE_MESSAGE.to_string(),
        status: raktar_core::ACTIVITY_ITEM_STATUS_COMPLETED.to_string(),
        body: Value::Record(vec![("text".to_string(), Value::Text(text))]),
        updated_at: TIME_3.to_string(),
    }
}

#[test]
fn b116_decision_state_holds_no_item_text_for_one_thousand_items() {
    let mut state = create_first_message_state(THREAD_ID);
    for index in 0..1_000_u64 {
        let number = index + FIRST_ITEM_NUMBER + 1;
        let item = test_item(number, format!("agent item text {number}"));
        state = apply(state, &item_event(number, &item)).expect("apply item");
    }
    assert_eq!(
        state.next_item_number(RUN_ID).expect("next number"),
        FIRST_ITEM_NUMBER + 1_001
    );
    let debug = format!("{state:?}");
    assert!(!debug.contains("Hello world"));
    assert!(!debug.contains("agent item text"));
    let item_texts: Vec<String> = (0..1_000_u64)
        .map(|index| format!("agent item text {}", index + FIRST_ITEM_NUMBER + 1))
        .collect();
    assert!(item_texts.iter().all(|text| !debug.contains(text)));
}

#[test]
fn a2_4_rebuild_with_item_places_equals_full_rebuild() {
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
    let mut item_places = Vec::new();
    let mut filtered_texts = Vec::new();
    for text in &texts {
        let event: raktar_messages::Event = from_text(text).expect("decode event");
        if event.event_type == ACTIVITY_ITEM_CHANGED_EVENT {
            let payload =
                ActivityItemChanged::from_value(event.payload).expect("decode item event");
            item_places.push((payload.item.thread_id, payload.item.ordinal));
        } else {
            filtered_texts.push(text.clone());
        }
    }
    assert_eq!(item_places.len(), 1);
    let full = rebuild(&texts).expect("full rebuild");
    let seeded = rebuild_with_item_places_and_stream_positions(&filtered_texts, &item_places, &[])
        .expect("seeded rebuild");
    assert_eq!(seeded, full);
    assert_eq!(seeded, state);
    assert_eq!(
        seeded.next_item_number(RUN_ID).expect("next number"),
        FIRST_ITEM_NUMBER + 1
    );
    assert_eq!(full.next_item_number(RUN_ID).expect("next number"), 2);
}
