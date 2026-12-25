use super::*;
use std::sync::atomic::{AtomicU64, Ordering};

use raktar_core::{
    ACTIVITY_ITEM_CHANGED_EVENT, ACTIVITY_ITEM_RECORD_KIND, ACTIVITY_ITEM_STATUS_COMPLETED,
    ACTIVITY_ITEM_STATUS_RUNNING, ACTIVITY_ITEM_TYPE_MESSAGE, ACTIVITY_ITEM_TYPE_REASONING,
    ActivityItemUpdate, ID_MAX_LENGTH, MESSAGE_MAKER_AGENT, MESSAGE_ROLE_ASSISTANT,
    stored_activity_item_id, utf16_length,
};
use raktar_messages::{ActivityItemRecord, FromValue, Value, record_field};

const PROVIDER_ITEM_ID: &str = "turn-1:item-1";
static NEXT_UPDATE_ID: AtomicU64 = AtomicU64::new(0);

fn item_ordinal(run_ordinal: u64, item_number: u64) -> u64 {
    run_ordinal * raktar_core::RUN_ORDINAL_STRIDE + item_number
}

fn message_body(text: &str, created_at: &str) -> Value {
    Value::Record(vec![
        (
            "role".to_string(),
            Value::Text(MESSAGE_ROLE_ASSISTANT.to_string()),
        ),
        (
            "maker".to_string(),
            Value::Text(MESSAGE_MAKER_AGENT.to_string()),
        ),
        ("text".to_string(), Value::Text(text.to_string())),
        (
            "created_at".to_string(),
            Value::Text(created_at.to_string()),
        ),
    ])
}

fn update(
    item_id: &str,
    status: &str,
    body: Value,
    occurred_at: &str,
    previous: Option<ActivityItemRecord>,
) -> ActivityItemUpdate {
    let update_id = NEXT_UPDATE_ID.fetch_add(1, Ordering::Relaxed);
    ActivityItemUpdate {
        command_id: format!("cmd-{update_id}-{status}"),
        event_id: format!("evt-{update_id}-{status}"),
        occurred_at: occurred_at.to_string(),
        thread_id: THREAD_ID.to_string(),
        run_id: RUN_ID.to_string(),
        attempt_id: Some(ATTEMPT_ID.to_string()),
        item_id: item_id.to_string(),
        item_type: ACTIVITY_ITEM_TYPE_MESSAGE.to_string(),
        status: status.to_string(),
        body,
        previous,
    }
}

fn item_row(decision: &RunDecision, item_id: &str) -> ActivityItemRecord {
    let text = read_model_text(
        &decision.read_model_changes,
        ACTIVITY_ITEM_RECORD_KIND,
        item_id,
    )
    .expect("item row");
    raktar_core::read_activity_item_record(&text).expect("decode item")
}

fn item_payload(decision: &RunDecision) -> raktar_messages::ActivityItemChanged {
    let event = decision
        .events
        .iter()
        .find(|event| event.event_type == ACTIVITY_ITEM_CHANGED_EVENT)
        .expect("item event");
    raktar_messages::ActivityItemChanged::from_value(event.payload.clone()).expect("payload")
}

fn body_text(item: &ActivityItemRecord) -> &str {
    match record_field(&item.body, "text") {
        Ok(Value::Text(text)) => text.as_str(),
        other => panic!("missing text: {other:?}"),
    }
}

#[test]
fn b140_b141_provider_activity_item_gets_ordinal_body_and_row() {
    let state = running_state();
    let input = update(
        PROVIDER_ITEM_ID,
        "running",
        message_body("Hel", TIME_2),
        TIME_2,
        None,
    );
    let decision = decide_activity_item_changed(&state, &input).expect("activity item");
    assert_eq!(
        decision.reply,
        RunReply::ActivityItemChanged {
            item_id: PROVIDER_ITEM_ID.to_string()
        }
    );
    assert_eq!(decision.events.len(), 1);
    assert_eq!(decision.read_model_changes.len(), 1);
    let payload = item_payload(&decision);
    let item = &payload.item;
    assert_eq!(item.item_id, PROVIDER_ITEM_ID);
    assert_eq!(item.thread_id, THREAD_ID);
    assert_eq!(item.run_id.as_deref(), Some(RUN_ID));
    assert_eq!(item.ordinal, item_ordinal(1, 2));
    assert_eq!(item.item_type, ACTIVITY_ITEM_TYPE_MESSAGE);
    assert_eq!(item.status, "running");
    assert_eq!(item.updated_at, TIME_2);
    assert_eq!(body_text(item), "Hel");
    assert_eq!(payload.continues_from, None);
    assert_eq!(
        read_model_placement(
            &decision.read_model_changes,
            ACTIVITY_ITEM_RECORD_KIND,
            PROVIDER_ITEM_ID
        ),
        Some((Some(THREAD_ID.to_string()), Some(item_ordinal(1, 2))))
    );
    assert_eq!(item_row(&decision, PROVIDER_ITEM_ID), *item);
    let next = apply_run(state, &decision);
    assert_eq!(next.highest_item_number(RUN_ID), Some(2));
}

#[test]
fn b140_continues_from_only_for_a_text_step() {
    let mut state = running_state();
    let first = decide_activity_item_changed(
        &state,
        &update(
            PROVIDER_ITEM_ID,
            "running",
            message_body("Hel", TIME_2),
            TIME_2,
            None,
        ),
    )
    .expect("first step");
    assert_eq!(item_payload(&first).continues_from, None);
    let first_item = item_row(&first, PROVIDER_ITEM_ID);
    state = apply_run(state, &first);

    let second = decide_activity_item_changed(
        &state,
        &update(
            PROVIDER_ITEM_ID,
            "running",
            message_body("Hello", TIME_2),
            TIME_2,
            Some(first_item.clone()),
        ),
    )
    .expect("continuation");
    assert_eq!(item_payload(&second).continues_from, Some(3));
    let second_item = item_row(&second, PROVIDER_ITEM_ID);
    assert_eq!(second_item.ordinal, first_item.ordinal);
    state = apply_run(state, &second);

    let complete = decide_activity_item_changed(
        &state,
        &update(
            PROVIDER_ITEM_ID,
            ACTIVITY_ITEM_STATUS_COMPLETED,
            message_body("Hello!", TIME_2),
            TIME_3,
            Some(second_item.clone()),
        ),
    )
    .expect("completed step");
    assert_eq!(item_payload(&complete).continues_from, Some(5));
    let complete_item = item_row(&complete, PROVIDER_ITEM_ID);
    state = apply_run(state, &complete);

    let same_text = decide_activity_item_changed(
        &state,
        &update(
            PROVIDER_ITEM_ID,
            ACTIVITY_ITEM_STATUS_COMPLETED,
            message_body("Hello!", TIME_2),
            TIME_3,
            Some(complete_item.clone()),
        ),
    )
    .expect("completed same text");
    assert_eq!(item_payload(&same_text).continues_from, None);

    for status in ["interrupted", "failed", "cancelled"] {
        let stopped = decide_activity_item_changed(
            &state,
            &update(
                PROVIDER_ITEM_ID,
                status,
                message_body("Hello again", TIME_3),
                TIME_3,
                Some(second_item.clone()),
            ),
        )
        .expect("stopped step");
        assert_eq!(item_payload(&stopped).continues_from, None, "{status}");
    }

    let replaced = decide_activity_item_changed(
        &state,
        &update(
            PROVIDER_ITEM_ID,
            "running",
            message_body("Bye", TIME_3),
            TIME_3,
            Some(second_item.clone()),
        ),
    )
    .expect("replaced text");
    assert_eq!(item_payload(&replaced).continues_from, None);

    let changed_maker = Value::Record(vec![
        (
            "role".to_string(),
            Value::Text(MESSAGE_ROLE_ASSISTANT.to_string()),
        ),
        ("maker".to_string(), Value::Text("system".to_string())),
        ("text".to_string(), Value::Text("Hello".to_string())),
        ("created_at".to_string(), Value::Text(TIME_2.to_string())),
    ]);
    let other_body = decide_activity_item_changed(
        &state,
        &update(
            PROVIDER_ITEM_ID,
            "running",
            changed_maker,
            TIME_3,
            Some(second_item.clone()),
        ),
    )
    .expect("changed maker");
    assert_eq!(item_payload(&other_body).continues_from, None);

    let same_running = decide_activity_item_changed(
        &state,
        &update(
            PROVIDER_ITEM_ID,
            "running",
            message_body("Hello", TIME_3),
            TIME_3,
            Some(second_item),
        ),
    )
    .expect("same running text");
    assert_eq!(item_payload(&same_running).continues_from, None);
}

fn message_update(
    status: &str,
    text: &str,
    occurred_at: &str,
    previous: Option<ActivityItemRecord>,
) -> ActivityItemUpdate {
    update(
        PROVIDER_ITEM_ID,
        status,
        message_body(text, TIME_2),
        occurred_at,
        previous,
    )
}

fn reasoning_update(
    item_id: &str,
    status: &str,
    text: &str,
    occurred_at: &str,
    previous: Option<ActivityItemRecord>,
) -> ActivityItemUpdate {
    let body = Value::Record(vec![
        ("text".to_string(), Value::Text(text.to_string())),
        ("created_at".to_string(), Value::Text(TIME_2.to_string())),
    ]);
    let mut item = update(item_id, status, body, occurred_at, previous);
    item.item_type = ACTIVITY_ITEM_TYPE_REASONING.to_string();
    item
}

#[test]
fn b32_b140_completed_step_without_text_change_sends_no_continues_from() {
    let state = running_state();
    let msg_in = message_update(ACTIVITY_ITEM_STATUS_RUNNING, "Hello", TIME_2, None);
    let msg_start = decide_activity_item_changed(&state, &msg_in).expect("running message");
    let msg_running = item_row(&msg_start, PROVIDER_ITEM_ID);
    let state = apply_run(state, &msg_start);

    let same_in = message_update(
        ACTIVITY_ITEM_STATUS_COMPLETED,
        "Hello",
        TIME_3,
        Some(msg_running.clone()),
    );
    let msg_same = decide_activity_item_changed(&state, &same_in).expect("unchanged message");
    assert_eq!(item_payload(&msg_same).continues_from, None);

    let grown_in = message_update(
        ACTIVITY_ITEM_STATUS_COMPLETED,
        "Hello!",
        TIME_3,
        Some(msg_running),
    );
    let msg_grown = decide_activity_item_changed(&state, &grown_in).expect("grown message");
    assert_eq!(item_payload(&msg_grown).continues_from, Some(5));

    let reasoning_id = "turn-1:reasoning-1";
    let start_in = reasoning_update(
        reasoning_id,
        ACTIVITY_ITEM_STATUS_RUNNING,
        "Thinking",
        TIME_2,
        None,
    );
    let start = decide_activity_item_changed(&state, &start_in).expect("running reasoning");
    let running = item_row(&start, reasoning_id);
    let state = apply_run(state, &start);

    let done_in = reasoning_update(
        reasoning_id,
        ACTIVITY_ITEM_STATUS_COMPLETED,
        "Thinking",
        TIME_3,
        Some(running),
    );
    let done = decide_activity_item_changed(&state, &done_in).expect("unchanged reasoning");
    assert_eq!(item_payload(&done).continues_from, None);
}

#[test]
fn b116_b140_stream_5000_parts_keeps_decision_state_small() {
    let mut state = running_state();
    let mut text = String::new();
    let mut previous: Option<ActivityItemRecord> = None;
    let initial_state_size = format!("{state:?}").len();
    for part in 0..5_000usize {
        text.push('a');
        let occurred_at = TIME_3;
        let update = update(
            PROVIDER_ITEM_ID,
            "running",
            message_body(&text, TIME_2),
            occurred_at,
            previous.clone(),
        );
        let decision = decide_activity_item_changed(&state, &update).expect("stream part");
        assert_eq!(decision.events.len(), 1);
        assert_eq!(decision.read_model_changes.len(), 1);
        let payload = item_payload(&decision);
        if part == 0 {
            assert_eq!(payload.continues_from, None);
        } else {
            let expected = u64::try_from(utf16_length(&text) - 1).expect("offset");
            assert_eq!(payload.continues_from, Some(expected));
        }
        assert_eq!(payload.item.ordinal, item_ordinal(1, 2));
        assert_eq!(body_text(&payload.item), text);
        previous = Some(payload.item);
        state = apply_run(state, &decision);
    }
    let state_text = format!("{state:?}");
    assert!(state_text.len() < initial_state_size + 32);
    assert!(!state_text.contains("aaaaaaaa"));
    assert_eq!(state.highest_item_number(RUN_ID), Some(2));
}

#[test]
fn b152_long_provider_item_id_is_stored_and_shown() {
    let state = running_state();
    let long_id = format!("turn-1:{}", "a".repeat(2_000));
    let stored = stored_activity_item_id(&long_id);
    assert_ne!(stored, long_id);
    assert!(utf16_length(&stored) <= ID_MAX_LENGTH);
    let decision = decide_activity_item_changed(
        &state,
        &update(
            &long_id,
            "running",
            message_body("Long item", TIME_2),
            TIME_2,
            None,
        ),
    )
    .expect("long item");
    assert_eq!(
        decision.reply,
        RunReply::ActivityItemChanged {
            item_id: stored.clone()
        }
    );
    let payload = item_payload(&decision);
    assert_eq!(payload.item.item_id, stored);
    assert_eq!(body_text(&payload.item), "Long item");
    assert_eq!(item_row(&decision, &stored), payload.item);
}

#[test]
fn b152_long_provider_item_ids_that_differ_at_the_end_are_separate_items() {
    let state = running_state();
    let prefix = "b".repeat(2_000);
    let first_id = format!("turn-1:{prefix}a");
    let second_id = format!("turn-1:{prefix}b");
    assert_ne!(
        stored_activity_item_id(&first_id),
        stored_activity_item_id(&second_id)
    );
    let first = decide_activity_item_changed(
        &state,
        &update(
            &first_id,
            "running",
            message_body("First", TIME_2),
            TIME_2,
            None,
        ),
    )
    .expect("first long item");
    let first_item = item_payload(&first).item;
    let state = apply_run(state, &first);
    let second = decide_activity_item_changed(
        &state,
        &update(
            &second_id,
            "running",
            message_body("Second", TIME_2),
            TIME_2,
            None,
        ),
    )
    .expect("second long item");
    let second_item = item_payload(&second).item;
    assert_ne!(first_item.item_id, second_item.item_id);
    assert_ne!(first_item.ordinal, second_item.ordinal);
    assert!(
        first
            .read_model_changes
            .iter()
            .all(|change| !matches!(change, raktar_messages::ReadModelChange::Put { key, .. } if key == &second_item.item_id))
    );
}

#[test]
fn b152_later_update_with_same_long_provider_item_id_reaches_same_item() {
    let mut state = running_state();
    let long_id = format!("turn-1:{}", "c".repeat(2_000));
    let first = decide_activity_item_changed(
        &state,
        &update(
            &long_id,
            "running",
            message_body("Hel", TIME_2),
            TIME_2,
            None,
        ),
    )
    .expect("first long item");
    let first_item = item_payload(&first).item;
    state = apply_run(state, &first);
    let second = decide_activity_item_changed(
        &state,
        &update(
            &long_id,
            "running",
            message_body("Hello", TIME_2),
            TIME_2,
            Some(first_item.clone()),
        ),
    )
    .expect("later long item update");
    let payload = item_payload(&second);
    assert_eq!(payload.item.item_id, first_item.item_id);
    assert_eq!(payload.item.ordinal, first_item.ordinal);
    assert_eq!(payload.continues_from, Some(3));
    assert_eq!(body_text(&item_row(&second, &first_item.item_id)), "Hello");
}
