use std::time::Instant;

use raktar_client::{ThreadAction, ThreadEvent, ThreadPhase, ThreadView};
use raktar_wire::{
    ACTIVITY_ITEM_CHANGED_EVENT, TextChunk, TextChunkTargetKind, ThreadSnapshot, ThreadUpdate,
    Timestamp,
};
use serde_json::{Value, json};

const TIME_ZERO: &str = "2026-12-22T00:00:00Z";
const TIME_ONE: &str = "2026-12-22T00:00:01Z";
const TIME_TWO: &str = "2026-12-22T00:00:02Z";

fn item_value(item_id: &str, ordinal: u64, text: &str, status: &str, updated_at: &str) -> Value {
    json!({
        "item_id": item_id,
        "thread_id": "thread-1",
        "ordinal": ordinal,
        "type": "message",
        "status": status,
        "body": {
            "role": "assistant",
            "maker": "agent",
            "text": text,
            "created_at": TIME_ZERO
        },
        "updated_at": updated_at
    })
}

fn projection() -> Value {
    json!({
        "thread": {"thread_id": "thread-1", "title": "One", "retired": false},
        "items": [item_value("a1", 1, "Hi 😀", "running", TIME_ZERO)]
    })
}

fn thread_snapshot(cursor: u64, projection: Value) -> ThreadSnapshot {
    ThreadSnapshot {
        cursor,
        projection,
        older_page_token: None,
        has_older_items: None,
    }
}

fn live_thread(t0: Instant, cursor: u64) -> ThreadView {
    let (view, _) = ThreadView::new().apply(ThreadEvent::ViewOpened, t0);
    let (view, _) = view.apply(
        ThreadEvent::Snapshot(thread_snapshot(cursor, projection())),
        t0,
    );
    let (view, action) = view.apply(ThreadEvent::Marker, t0);
    assert_eq!(action, ThreadAction::None);
    assert_eq!(view.phase(), ThreadPhase::Live);
    view
}

fn activity_item_changed_update(
    cursor: u64,
    item: Value,
    continues_from: Option<u64>,
) -> ThreadUpdate {
    let mut payload = serde_json::Map::new();
    payload.insert("item".to_string(), item);
    if let Some(value) = continues_from {
        payload.insert("continues_from".to_string(), json!(value));
    }
    ThreadUpdate {
        cursor,
        event: Some(json!({
            "type": ACTIVITY_ITEM_CHANGED_EVENT,
            "payload": Value::Object(payload)
        })),
        text_chunk: None,
    }
}

fn text_chunk_update_with(
    cursor: u64,
    target_id: &str,
    offset: u64,
    chunk: &str,
    is_final: Option<bool>,
    updated_at: Option<Timestamp>,
) -> ThreadUpdate {
    ThreadUpdate {
        cursor,
        event: None,
        text_chunk: Some(TextChunk {
            target_kind: TextChunkTargetKind::ActivityItem,
            target_id: target_id.to_string(),
            offset,
            chunk: chunk.to_string(),
            recorded_at: Timestamp::new(TIME_ZERO).expect("timestamp"),
            is_final,
            updated_at,
            pair_updated_at: None,
        }),
    }
}

#[test]
fn activity_item_changed_adds_and_replaces_items_in_ordinal_order() {
    let t0 = Instant::now();
    let view = live_thread(t0, 5);
    let earlier = item_value("a0", 0, "Zero", "completed", TIME_ONE);
    let (view, action) = view.apply(
        ThreadEvent::Update(activity_item_changed_update(6, earlier, None)),
        t0,
    );
    assert_eq!(action, ThreadAction::None);
    assert_eq!(view.cursor(), Some(6));
    let items = view.projection().expect("projection")["items"]
        .as_array()
        .expect("items")
        .clone();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["item_id"], "a0");
    assert_eq!(items[1]["item_id"], "a1");
    let replaced = item_value("a1", 1, "Changed", "completed", TIME_TWO);
    let (view, action) = view.apply(
        ThreadEvent::Update(activity_item_changed_update(7, replaced, Some(5))),
        t0,
    );
    assert_eq!(action, ThreadAction::None);
    assert_eq!(view.cursor(), Some(7));
    let items = view.projection().expect("projection")["items"]
        .as_array()
        .expect("items")
        .clone();
    assert_eq!(items.len(), 2);
    assert_eq!(items[1]["item_id"], "a1");
    assert_eq!(items[1]["body"]["text"], "Changed");
    assert_eq!(items[1]["status"], "completed");
}

#[test]
fn activity_item_changed_orders_gapped_ordinals() {
    const RUN_GAP: u64 = 1_u64 << 32;
    let t0 = Instant::now();
    let view = live_thread(t0, 5);
    let later_run = item_value("run-2", 2 * RUN_GAP + 19, "Two", "completed", TIME_TWO);
    let (view, _) = view.apply(
        ThreadEvent::Update(activity_item_changed_update(6, later_run, None)),
        t0,
    );
    let earlier_run = item_value("run-1", RUN_GAP + 7, "One", "completed", TIME_ONE);
    let (view, action) = view.apply(
        ThreadEvent::Update(activity_item_changed_update(7, earlier_run, None)),
        t0,
    );
    assert_eq!(action, ThreadAction::None);
    let items = view.projection().expect("projection")["items"]
        .as_array()
        .expect("items")
        .clone();
    assert_eq!(items.len(), 3);
    assert_eq!(items[0]["item_id"], "a1");
    assert_eq!(items[1]["item_id"], "run-1");
    assert_eq!(items[2]["item_id"], "run-2");
    assert_eq!(items[1]["ordinal"], RUN_GAP + 7);
    assert_eq!(items[2]["ordinal"], 2 * RUN_GAP + 19);
}

#[test]
fn text_chunk_updates_item_meta_on_the_final_chunk() {
    let t0 = Instant::now();
    let view = live_thread(t0, 5);
    let (view, action) = view.apply(
        ThreadEvent::Update(text_chunk_update_with(6, "a1", 5, " there", None, None)),
        t0,
    );
    assert_eq!(action, ThreadAction::None);
    let item = view.projection().expect("projection")["items"][0].clone();
    assert_eq!(item["body"]["text"], "Hi 😀 there");
    assert_eq!(item["status"], "running");
    let updated = Some(Timestamp::new(TIME_ONE).expect("timestamp"));
    let (view, action) = view.apply(
        ThreadEvent::Update(text_chunk_update_with(
            7,
            "a1",
            11,
            "!",
            Some(true),
            updated,
        )),
        t0,
    );
    assert_eq!(action, ThreadAction::None);
    let item = view.projection().expect("projection")["items"][0].clone();
    assert_eq!(item["body"]["text"], "Hi 😀 there!");
    assert_eq!(item["status"], "completed");
    assert_eq!(item["updated_at"], TIME_ONE);
    assert_eq!(view.cursor(), Some(7));
}
