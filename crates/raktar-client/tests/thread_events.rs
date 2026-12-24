use std::time::Instant;

use raktar_client::{ThreadAction, ThreadEvent, ThreadPhase, ThreadView};
use raktar_wire::{
    ACTIVITY_ITEM_CHANGED_EVENT, APPROVAL_REQUEST_ENDED_EVENT, APPROVAL_REQUEST_PENDING_EVENT,
    ATTEMPT_CREATED_EVENT, ATTEMPT_UPDATED_EVENT, RUN_CREATED_EVENT, RUN_UPDATED_EVENT,
    THREAD_CREATED_EVENT, THREAD_DELETED_EVENT, THREAD_REACTIVATED_EVENT, THREAD_RENAMED_EVENT,
    THREAD_RETIRED_EVENT, ThreadSnapshot, ThreadUpdate,
};
use serde_json::{Value, json};

const TIME_ZERO: &str = "2026-12-22T00:00:00Z";
const TIME_ONE: &str = "2026-12-22T00:00:01Z";
const FIRST_RUN_MESSAGE_ORDINAL: u64 = 4_294_967_297;
const FIRST_RUN_NOTICE_ORDINAL: u64 = 4_294_967_298;

fn item_value(item_id: &str, ordinal: u64, text: &str) -> Value {
    json!({"item_id": item_id, "ordinal": ordinal, "body": {"text": text}})
}

fn run_item_value(item_id: &str, run_id: &str, ordinal: u64, item_type: &str, text: &str) -> Value {
    json!({
        "item_id": item_id,
        "run_id": run_id,
        "ordinal": ordinal,
        "type": item_type,
        "body": {"text": text}
    })
}

fn single_run_projection(run: Value, items: Vec<Value>) -> Value {
    json!({
        "thread": thread_value("One", false),
        "runs": [run],
        "pending_requests": [],
        "items": items
    })
}

fn run_value(run_id: &str, ordinal: u64, status: &str) -> Value {
    json!({"run_id": run_id, "ordinal": ordinal, "status": status})
}

fn attempt_value(attempt_id: &str, run_id: &str, ordinal: u64, status: &str) -> Value {
    json!({"attempt_id": attempt_id, "run_id": run_id, "ordinal": ordinal, "status": status})
}

fn request_value(request_id: &str, created_at: &str) -> Value {
    json!({"request_id": request_id, "kind": "command", "created_at": created_at})
}

fn thread_value(title: &str, retired: bool) -> Value {
    json!({"thread_id": "thread-1", "title": title, "status": "idle", "retired": retired})
}

fn base_projection() -> Value {
    let mut first = run_value("run-1", 1, "completed");
    first["attempts"] = json!([attempt_value("attempt-1", "run-1", 1, "completed")]);
    json!({
        "thread": thread_value("One", false),
        "runs": [first, run_value("run-2", 2, "completed"), run_value("run-3", 4, "completed")],
        "pending_requests": [],
        "items": []
    })
}

fn snapshot(projection: Value, has_older: bool, token: Option<&str>) -> ThreadSnapshot {
    ThreadSnapshot {
        cursor: 5,
        projection,
        older_page_token: token.map(str::to_string),
        has_older_items: Some(has_older),
    }
}

fn live(initial: ThreadSnapshot) -> ThreadView {
    let t0 = Instant::now();
    let (view, _) = ThreadView::new().apply(ThreadEvent::ViewOpened, t0);
    let (view, _) = view.apply(ThreadEvent::Snapshot(initial), t0);
    let (view, action) = view.apply(ThreadEvent::Marker, t0);
    assert_eq!(action, ThreadAction::None);
    assert_eq!(view.phase(), ThreadPhase::Live);
    view
}

fn update(cursor: u64, event_type: &str, payload: Value) -> ThreadUpdate {
    ThreadUpdate {
        cursor,
        event: Some(json!({"type": event_type, "payload": payload})),
        text_chunk: None,
    }
}

fn apply(view: ThreadView, cursor: u64, event_type: &str, payload: Value) -> ThreadView {
    let (view, action) = view.apply(
        ThreadEvent::Update(update(cursor, event_type, payload)),
        Instant::now(),
    );
    assert_eq!(action, ThreadAction::None);
    assert_eq!(view.cursor(), Some(cursor));
    view
}

fn rows(view: &ThreadView, field: &str) -> Vec<Value> {
    view.projection().expect("projection")[field]
        .as_array()
        .expect("array")
        .clone()
}

fn ids<'a>(rows: &'a [Value], field: &str) -> Vec<&'a str> {
    rows.iter().filter_map(|row| row[field].as_str()).collect()
}

#[test]
fn run_events_replace_keep_attempts_order_and_update_status() {
    let view = live(snapshot(base_projection(), false, None));
    let view = apply(view, 6, RUN_UPDATED_EVENT, run_value("run-1", 1, "running"));
    let runs = rows(&view, "runs");
    assert_eq!(runs[0]["status"], "running");
    assert_eq!(runs[0]["attempts"][0]["attempt_id"], "attempt-1");
    let view = apply(
        view,
        7,
        RUN_CREATED_EVENT,
        run_value("run-4", 5, "starting"),
    );
    let runs = rows(&view, "runs");
    assert_eq!(
        ids(&runs, "run_id"),
        vec!["run-1", "run-2", "run-3", "run-4"]
    );
    assert_eq!(runs[3]["attempts"], json!([]));
    assert_eq!(
        view.projection().expect("projection")["thread"]["status"],
        "starting"
    );
    let view = live(snapshot(base_projection(), false, None));
    let view = apply(
        view,
        6,
        RUN_UPDATED_EVENT,
        run_value("run-2", 5, "starting"),
    );
    let runs = rows(&view, "runs");
    assert_eq!(ids(&runs, "run_id"), vec!["run-1", "run-3", "run-2"]);
    assert_eq!(runs[2]["ordinal"], 5);
}

#[test]
fn attempt_events_replace_the_attempt_by_id_in_its_run() {
    let view = live(snapshot(base_projection(), false, None));
    let view = apply(
        view,
        8,
        ATTEMPT_UPDATED_EVENT,
        attempt_value("attempt-1", "run-1", 1, "failed"),
    );
    let view = apply(
        view,
        9,
        ATTEMPT_CREATED_EVENT,
        attempt_value("attempt-2", "run-1", 2, "pending"),
    );
    let attempts = rows(&view, "runs")[0]["attempts"].clone();
    let attempts = attempts.as_array().expect("attempts").clone();
    assert_eq!(attempts[0]["status"], "failed");
    assert_eq!(attempts[1]["attempt_id"], "attempt-2");
}

#[test]
fn request_events_add_and_remove_pending_requests_by_id() {
    let mut projection = base_projection();
    projection["pending_requests"] = json!([request_value("request-1", TIME_ZERO)]);
    let view = live(snapshot(projection, false, None));
    let view = apply(
        view,
        10,
        APPROVAL_REQUEST_PENDING_EVENT,
        request_value("request-2", TIME_ONE),
    );
    let view = apply(
        view,
        11,
        APPROVAL_REQUEST_ENDED_EVENT,
        json!({"request_id": "request-1", "outcome": "resolved"}),
    );
    assert_eq!(
        rows(&view, "pending_requests"),
        vec![request_value("request-2", TIME_ONE)]
    );
}

#[test]
fn thread_events_replace_the_record_and_delete_ends_the_view() {
    let view = live(snapshot(base_projection(), false, None));
    let view = apply(
        view,
        12,
        THREAD_RENAMED_EVENT,
        thread_value("Renamed", false),
    );
    let view = apply(
        view,
        13,
        THREAD_RETIRED_EVENT,
        thread_value("Renamed", true),
    );
    let view = apply(
        view,
        14,
        THREAD_REACTIVATED_EVENT,
        thread_value("Renamed", false),
    );
    let view = apply(
        view,
        15,
        THREAD_CREATED_EVENT,
        thread_value("Created", false),
    );
    assert_eq!(
        view.projection().expect("projection")["thread"]["title"],
        "Created"
    );
    assert_eq!(
        view.projection().expect("projection")["thread"]["retired"],
        false
    );
    let (view, action) = view.apply(
        ThreadEvent::Update(update(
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
fn unknown_item_older_than_the_oldest_loaded_one_stays_out_until_its_page_loads() {
    let mut projection = base_projection();
    projection["items"] = json!([
        item_value("item-10", 10, "Ten"),
        item_value("item-20", 20, "Twenty")
    ]);
    let view = live(snapshot(projection, true, Some("10")));
    let view = apply(
        view,
        6,
        ACTIVITY_ITEM_CHANGED_EVENT,
        json!({"item": item_value("item-5", 5, "Five")}),
    );
    assert_eq!(rows(&view, "items").len(), 2);
    let view = apply(
        view,
        7,
        ACTIVITY_ITEM_CHANGED_EVENT,
        json!({"item": item_value("item-15", 15, "Fifteen")}),
    );
    let items = rows(&view, "items");
    assert_eq!(
        ids(&items, "item_id"),
        vec!["item-10", "item-15", "item-20"]
    );
    let mut loaded = base_projection();
    loaded["items"] = json!([
        item_value("item-5", 5, "Five"),
        item_value("item-10", 10, "Ten"),
        item_value("item-20", 20, "Twenty")
    ]);
    let (view, _) = view.apply(
        ThreadEvent::Snapshot(snapshot(loaded, false, None)),
        Instant::now(),
    );
    assert_eq!(
        ids(&rows(&view, "items"), "item_id"),
        vec!["item-5", "item-10", "item-20"]
    );
}

fn item_ids_after_run_status(
    initial_status: &str,
    items: Vec<Value>,
    next_status: &str,
) -> Vec<String> {
    let run = run_value("run-1", 1, initial_status);
    let view = live(snapshot(single_run_projection(run, items), false, None));
    let next = run_value("run-1", 1, next_status);
    let view = apply(view, 6, RUN_UPDATED_EVENT, next);
    rows(&view, "items")
        .iter()
        .filter_map(|row| row["item_id"].as_str().map(str::to_string))
        .collect()
}

#[test]
fn b34_b120_b33_preparing_cancel_recovery_keeps_user_message_before_restart_notice() {
    let msg_ord = FIRST_RUN_MESSAGE_ORDINAL;
    let note_ord = FIRST_RUN_NOTICE_ORDINAL;
    let message = run_item_value("message-1", "run-1", msg_ord, "message", "Build the fix");
    let proj = single_run_projection(run_value("run-1", 1, "preparing"), vec![message]);
    let view = live(snapshot(proj, false, None));
    let cancelled = run_value("run-1", 1, "cancelled");
    let view = apply(view, 6, RUN_UPDATED_EVENT, cancelled);
    let notice = run_item_value(
        "run-1:restart-notice",
        "run-1",
        note_ord,
        "notice",
        "Server restarted",
    );
    let view = apply(
        view,
        7,
        ACTIVITY_ITEM_CHANGED_EVENT,
        json!({"item": notice}),
    );
    assert_eq!(
        ids(&rows(&view, "items"), "item_id"),
        vec!["message-1", "run-1:restart-notice"]
    );
}

#[test]
fn b118_b32_a7_hidden_run_items_are_ignored_on_edit_and_stay_hidden_on_cancel() {
    let mut queued = run_value("run-1", 1, "queued");
    queued["on_hold"] = json!(true);
    let proj = single_run_projection(queued, Vec::new());
    let view = live(snapshot(proj, false, None));
    let ord = FIRST_RUN_MESSAGE_ORDINAL;
    let edited = run_item_value("message-1", "run-1", ord, "message", "Edited");
    let view = apply(
        view,
        6,
        ACTIVITY_ITEM_CHANGED_EVENT,
        json!({"item": edited.clone()}),
    );
    assert!(rows(&view, "items").is_empty());
    let mut cancelled = run_value("run-1", 1, "cancelled");
    cancelled["on_hold"] = json!(false);
    let view = apply(view, 7, RUN_UPDATED_EVENT, cancelled);
    let view = apply(
        view,
        8,
        ACTIVITY_ITEM_CHANGED_EVENT,
        json!({"item": edited}),
    );
    assert!(rows(&view, "items").is_empty());
}

#[test]
fn b118_b32_run_update_prunes_queued_items_and_accepts_started_items() {
    let msg_ord = FIRST_RUN_MESSAGE_ORDINAL;
    let message = run_item_value("message-1", "run-1", msg_ord, "message", "Hi");
    assert!(item_ids_after_run_status("starting", vec![message], "queued").is_empty());
    let proj = single_run_projection(run_value("run-1", 1, "queued"), Vec::new());
    let view = live(snapshot(proj, false, None));
    let starting = run_value("run-1", 1, "starting");
    let view = apply(view, 6, RUN_UPDATED_EVENT, starting);
    let started = run_item_value("message-1", "run-1", msg_ord, "message", "Hello");
    let view = apply(
        view,
        7,
        ACTIVITY_ITEM_CHANGED_EVENT,
        json!({"item": started}),
    );
    assert_eq!(ids(&rows(&view, "items"), "item_id"), vec!["message-1"]);
}
