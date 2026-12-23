use std::time::Instant;

use raktar_client::{ThreadAction, ThreadEvent, ThreadPhase, ThreadView, default_event_classifier};
use raktar_wire::{
    ACTIVITY_ITEM_CHANGED_EVENT, APPROVAL_REQUEST_ENDED_EVENT, APPROVAL_REQUEST_PENDING_EVENT,
    ATTEMPT_CREATED_EVENT, ATTEMPT_UPDATED_EVENT, RUN_CREATED_EVENT, RUN_UPDATED_EVENT,
    THREAD_CREATED_EVENT, THREAD_DELETED_EVENT, THREAD_EVENT_TYPES, THREAD_REACTIVATED_EVENT,
    THREAD_RENAMED_EVENT, THREAD_RETIRED_EVENT, ThreadSnapshot, ThreadUpdate,
};
use serde_json::{Value, json};

const TIME_ZERO: &str = "2026-12-22T00:00:00Z";
const TIME_ONE: &str = "2026-12-22T00:00:01Z";
const RUN_GAP: u64 = 1_u64 << 32;

fn item_value(item_id: &str, ordinal: u64, text: &str) -> Value {
    json!({
        "item_id": item_id,
        "thread_id": "thread-1",
        "ordinal": ordinal,
        "type": "message",
        "status": "completed",
        "body": {
            "role": "assistant",
            "maker": "agent",
            "text": text,
            "created_at": TIME_ZERO
        },
        "updated_at": TIME_ZERO
    })
}

fn run_value(run_id: &str, ordinal: u64, status: &str) -> Value {
    json!({
        "run_id": run_id,
        "thread_id": "thread-1",
        "ordinal": ordinal,
        "user_message_id": "message-1",
        "status": status,
        "provider": "local-acp",
        "model": "default",
        "requested_at": TIME_ZERO
    })
}

fn attempt_value(attempt_id: &str, run_id: &str, ordinal: u64, status: &str) -> Value {
    json!({
        "attempt_id": attempt_id,
        "run_id": run_id,
        "ordinal": ordinal,
        "status": status,
        "reason": "initial",
        "provider_conversation_id": ""
    })
}

fn request_value(request_id: &str, created_at: &str) -> Value {
    json!({
        "request_id": request_id,
        "kind": "command",
        "created_at": created_at
    })
}

fn thread_value(title: &str, retired: bool) -> Value {
    json!({
        "thread_id": "thread-1",
        "project_id": "project-1",
        "title": title,
        "status": "idle",
        "provider": "local-acp",
        "model": "default",
        "permission_mode": "unrestricted",
        "work_style": "normal_work",
        "retired": retired,
        "created_at": TIME_ZERO,
        "updated_at": TIME_ZERO
    })
}

fn snapshot(
    cursor: u64,
    projection: Value,
    has_older: Option<bool>,
    token: Option<&str>,
) -> ThreadSnapshot {
    ThreadSnapshot {
        cursor,
        projection,
        older_page_token: token.map(str::to_string),
        has_older_items: has_older,
    }
}

fn live_view(initial: ThreadSnapshot) -> ThreadView {
    let t0 = Instant::now();
    let (view, _) = ThreadView::new().apply(ThreadEvent::ViewOpened, t0);
    let (view, _) = view.apply(ThreadEvent::Snapshot(initial), t0);
    let (view, action) = view.apply(ThreadEvent::Marker, t0);
    assert_eq!(action, ThreadAction::None);
    assert_eq!(view.phase(), ThreadPhase::Live);
    view
}

fn event_update(cursor: u64, event_type: &str, payload: Value) -> ThreadUpdate {
    ThreadUpdate {
        cursor,
        event: Some(json!({"type": event_type, "payload": payload})),
        text_chunk: None,
    }
}

fn apply_event(view: ThreadView, cursor: u64, event_type: &str, payload: Value) -> ThreadView {
    let (view, action) = view.apply(
        ThreadEvent::Update(event_update(cursor, event_type, payload)),
        Instant::now(),
    );
    assert_eq!(action, ThreadAction::None);
    assert_eq!(view.cursor(), Some(cursor));
    view
}

fn projection_with(extra: Value) -> Value {
    let mut projection = json!({"thread": thread_value("One", false)});
    if let (Some(target), Some(extra)) = (projection.as_object_mut(), extra.as_object()) {
        for (key, value) in extra {
            target.insert(key.clone(), value.clone());
        }
    }
    projection
}

fn base_runs() -> Value {
    json!([
        {
            "run_id": "run-1",
            "thread_id": "thread-1",
            "ordinal": 1,
            "user_message_id": "message-1",
            "status": "completed",
            "provider": "local-acp",
            "model": "default",
            "requested_at": TIME_ZERO,
            "attempts": [attempt_value("attempt-1", "run-1", 1, "completed")]
        },
        {
            "run_id": "run-2",
            "thread_id": "thread-1",
            "ordinal": 2,
            "user_message_id": "message-2",
            "status": "completed",
            "provider": "local-acp",
            "model": "default",
            "requested_at": TIME_ZERO,
            "attempts": []
        },
        {
            "run_id": "run-3",
            "thread_id": "thread-1",
            "ordinal": 4,
            "user_message_id": "message-3",
            "status": "completed",
            "provider": "local-acp",
            "model": "default",
            "requested_at": TIME_ZERO,
            "attempts": []
        }
    ])
}

#[test]
fn all_table_event_types_are_in_the_default_classifier() {
    let table = [
        THREAD_CREATED_EVENT,
        THREAD_RENAMED_EVENT,
        THREAD_RETIRED_EVENT,
        THREAD_REACTIVATED_EVENT,
        THREAD_DELETED_EVENT,
        RUN_CREATED_EVENT,
        RUN_UPDATED_EVENT,
        ATTEMPT_CREATED_EVENT,
        ATTEMPT_UPDATED_EVENT,
        APPROVAL_REQUEST_PENDING_EVENT,
        APPROVAL_REQUEST_ENDED_EVENT,
        ACTIVITY_ITEM_CHANGED_EVENT,
    ];
    for event_type in table {
        assert!(THREAD_EVENT_TYPES.contains(&event_type), "{event_type}");
        assert!(default_event_classifier(event_type), "{event_type}");
    }
}

#[test]
fn run_events_replace_the_run_by_id_and_keep_its_attempts() {
    let projection = projection_with(json!({
        "runs": base_runs(),
        "pending_requests": [],
        "items": []
    }));
    let view = live_view(snapshot(5, projection, Some(false), None));
    let view = apply_event(view, 6, RUN_UPDATED_EVENT, run_value("run-1", 1, "running"));
    let runs = view.projection().expect("projection")["runs"]
        .as_array()
        .expect("runs")
        .clone();
    assert_eq!(runs[0]["status"], "running");
    assert_eq!(runs[0]["attempts"][0]["attempt_id"], "attempt-1");
    let view = apply_event(
        view,
        7,
        RUN_CREATED_EVENT,
        run_value("run-4", 3, "starting"),
    );
    let runs = view.projection().expect("projection")["runs"]
        .as_array()
        .expect("runs")
        .clone();
    assert_eq!(runs.len(), 4);
    assert_eq!(runs[1]["run_id"], "run-4");
    assert_eq!(runs[1]["attempts"], json!([]));
}

#[test]
fn attempt_events_replace_the_attempt_by_id_in_its_run() {
    let projection = projection_with(json!({
        "runs": base_runs(),
        "pending_requests": [],
        "items": []
    }));
    let view = live_view(snapshot(5, projection, Some(false), None));
    let view = apply_event(
        view,
        8,
        ATTEMPT_UPDATED_EVENT,
        attempt_value("attempt-1", "run-1", 1, "failed"),
    );
    let view = apply_event(
        view,
        9,
        ATTEMPT_CREATED_EVENT,
        attempt_value("attempt-2", "run-1", 2, "pending"),
    );
    let attempts = view.projection().expect("projection")["runs"][0]["attempts"].clone();
    assert_eq!(attempts[0]["status"], "failed");
    assert_eq!(attempts[1]["attempt_id"], "attempt-2");
}

#[test]
fn request_events_add_replace_and_remove_pending_requests_by_id() {
    let projection = projection_with(json!({
        "runs": [],
        "pending_requests": [request_value("request-1", TIME_ZERO)],
        "items": []
    }));
    let view = live_view(snapshot(5, projection, Some(false), None));
    let view = apply_event(
        view,
        10,
        APPROVAL_REQUEST_PENDING_EVENT,
        request_value("request-2", TIME_ONE),
    );
    let view = apply_event(
        view,
        11,
        APPROVAL_REQUEST_ENDED_EVENT,
        json!({"request_id": "request-1", "outcome": "resolved"}),
    );
    let requests = view.projection().expect("projection")["pending_requests"].clone();
    assert_eq!(requests, json!([request_value("request-2", TIME_ONE)]));
}

#[test]
fn thread_events_replace_the_record() {
    let projection = projection_with(json!({
        "runs": [],
        "pending_requests": [],
        "items": []
    }));
    let view = live_view(snapshot(5, projection, Some(false), None));
    let view = apply_event(
        view,
        12,
        THREAD_RENAMED_EVENT,
        thread_value("Renamed", false),
    );
    assert_eq!(
        view.projection().expect("projection")["thread"]["title"],
        "Renamed"
    );
    let view = apply_event(
        view,
        13,
        THREAD_RETIRED_EVENT,
        thread_value("Renamed", true),
    );
    let view = apply_event(
        view,
        14,
        THREAD_REACTIVATED_EVENT,
        thread_value("Renamed", false),
    );
    assert_eq!(
        view.projection().expect("projection")["thread"]["retired"],
        false
    );
    let view = apply_event(
        view,
        15,
        THREAD_CREATED_EVENT,
        thread_value("Created", false),
    );
    assert_eq!(
        view.projection().expect("projection")["thread"]["title"],
        "Created"
    );
}

#[test]
fn thread_deleted_event_ends_the_view() {
    let projection = projection_with(json!({
        "runs": [],
        "pending_requests": [],
        "items": []
    }));
    let view = live_view(snapshot(5, projection, Some(false), None));
    let (view, action) = view.apply(
        ThreadEvent::Update(event_update(
            16,
            THREAD_DELETED_EVENT,
            thread_value("Created", false),
        )),
        Instant::now(),
    );
    assert_eq!(action, ThreadAction::Unsubscribe);
    assert_eq!(view.phase(), ThreadPhase::Deleted);
    assert!(view.projection().is_none());
}

#[test]
fn run_updated_new_ordinal_moves_the_run_in_order() {
    let projection = projection_with(json!({
        "runs": base_runs(),
        "pending_requests": [],
        "items": []
    }));
    let view = live_view(snapshot(5, projection, Some(false), None));
    let view = apply_event(
        view,
        6,
        RUN_UPDATED_EVENT,
        run_value("run-2", 5, "starting"),
    );
    let runs = view.projection().expect("projection")["runs"]
        .as_array()
        .expect("runs")
        .clone();
    let ids: Vec<&str> = runs
        .iter()
        .filter_map(|run| run["run_id"].as_str())
        .collect();
    assert_eq!(ids, vec!["run-1", "run-3", "run-2"]);
    assert_eq!(runs[2]["ordinal"], 5);
}

#[test]
fn unknown_item_older_than_the_oldest_loaded_one_stays_out_until_its_page_loads() {
    let projection = projection_with(json!({
        "runs": [],
        "pending_requests": [],
        "items": [
            item_value("item-10", 10, "Ten"),
            item_value("item-20", 20, "Twenty")
        ]
    }));
    let view = live_view(snapshot(5, projection.clone(), Some(true), Some("10")));
    let view = apply_event(
        view,
        6,
        ACTIVITY_ITEM_CHANGED_EVENT,
        json!({"item": item_value("item-5", 5, "Five")}),
    );
    let items = view.projection().expect("projection")["items"].clone();
    assert_eq!(items.as_array().expect("items").len(), 2);
    let view = apply_event(
        view,
        7,
        ACTIVITY_ITEM_CHANGED_EVENT,
        json!({"item": item_value("item-15", 15, "Fifteen")}),
    );
    let items = view.projection().expect("projection")["items"]
        .as_array()
        .expect("items")
        .clone();
    let ids: Vec<&str> = items
        .iter()
        .filter_map(|item| item["item_id"].as_str())
        .collect();
    assert_eq!(ids, vec!["item-10", "item-15", "item-20"]);
    let view = apply_event(
        view,
        8,
        ACTIVITY_ITEM_CHANGED_EVENT,
        json!({"item": item_value("item-10", 10, "Changed")}),
    );
    assert_eq!(
        view.projection().expect("projection")["items"][0]["body"]["text"],
        "Changed"
    );
}

#[test]
fn unknown_item_older_than_the_oldest_loaded_one_is_added_when_no_older_page_exists() {
    let projection = projection_with(json!({
        "runs": [],
        "pending_requests": [],
        "items": [
            item_value("item-10", 10, "Ten"),
            item_value("item-20", 20, "Twenty")
        ]
    }));
    let view = live_view(snapshot(5, projection, Some(false), None));
    let view = apply_event(
        view,
        6,
        ACTIVITY_ITEM_CHANGED_EVENT,
        json!({"item": item_value("item-5", 5, "Five")}),
    );
    let items = view.projection().expect("projection")["items"]
        .as_array()
        .expect("items")
        .clone();
    let ids: Vec<&str> = items
        .iter()
        .filter_map(|item| item["item_id"].as_str())
        .collect();
    assert_eq!(ids, vec!["item-5", "item-10", "item-20"]);
}

#[test]
fn gapped_item_ordinals_sort_by_order_only() {
    let projection = projection_with(json!({
        "runs": [],
        "pending_requests": [],
        "items": [item_value("item-late", 2 * RUN_GAP + 1, "Late")]
    }));
    let view = live_view(snapshot(5, projection, Some(false), None));
    let view = apply_event(
        view,
        6,
        ACTIVITY_ITEM_CHANGED_EVENT,
        json!({"item": item_value("item-early", RUN_GAP + 7, "Early")}),
    );
    let items = view.projection().expect("projection")["items"]
        .as_array()
        .expect("items")
        .clone();
    let ids: Vec<&str> = items
        .iter()
        .filter_map(|item| item["item_id"].as_str())
        .collect();
    assert_eq!(ids, vec!["item-early", "item-late"]);
}
