//! Pure catalog and thread view rules of spec 14 B11 to B24.

use std::time::{Duration, Instant};

use raktar_client::{
    CATALOG_CLOSE_DELAY, CatalogAction, CatalogEvent, CatalogPhase, CatalogView, NOTE_DELAY,
    NOTE_STAY, SNAPSHOT_RESUME_MAX_AGE, THREAD_KEEP_DELAY, THREAD_TEXT_LIMIT, ThreadAction,
    ThreadEvent, ThreadNote, ThreadPhase, ThreadView,
};
use raktar_wire::{
    ACTIVITY_ITEM_CHANGED_EVENT, CATALOG_CHANGE_PROJECT_CHANGED, CATALOG_CHANGE_PROJECT_REMOVED,
    CATALOG_CHANGE_THREAD_CHANGED, CATALOG_CHANGE_THREAD_REMOVED, CatalogChange, CatalogLocation,
    CatalogSnapshot, CatalogUpdate, THREAD_DELETED_EVENT, THREAD_RENAMED_EVENT,
    THREAD_RETIRED_EVENT, TextChunk, TextChunkTargetKind, ThreadSnapshot, ThreadUpdate, Timestamp,
};
use serde_json::{Value, json};

const VERSION: &str = "0.1.0";
const MIGRATION: Option<i64> = Some(1);

fn row(id: &str, title: &str) -> Value {
    json!({"id": id, "title": title})
}

fn catalog_snapshot(cursor: u64, projects: Vec<Value>, threads: Vec<Value>) -> CatalogSnapshot {
    CatalogSnapshot {
        cursor,
        projects,
        threads,
        retired_threads: Vec::new(),
    }
}

fn snapshot_event(cursor: u64, projects: Vec<Value>, threads: Vec<Value>) -> CatalogEvent {
    CatalogEvent::Snapshot {
        snapshot: catalog_snapshot(cursor, projects, threads),
        server_version: VERSION.to_string(),
        migration_head: MIGRATION,
    }
}

fn change_update(cursor: u64, change: CatalogChange) -> CatalogEvent {
    CatalogEvent::Update(CatalogUpdate {
        cursor,
        change: Some(change),
    })
}

fn changed(
    cursor: u64,
    change_type: &str,
    record: Value,
    location: Option<CatalogLocation>,
) -> CatalogEvent {
    change_update(
        cursor,
        CatalogChange {
            change_type: change_type.to_string(),
            location,
            record: Some(record),
            id: None,
        },
    )
}

fn removed(cursor: u64, change_type: &str, id: &str) -> CatalogEvent {
    change_update(
        cursor,
        CatalogChange {
            change_type: change_type.to_string(),
            location: None,
            record: None,
            id: Some(id.to_string()),
        },
    )
}

fn cursor_update(cursor: u64) -> CatalogEvent {
    CatalogEvent::Update(CatalogUpdate {
        cursor,
        change: None,
    })
}

fn open_catalog(t0: Instant) -> CatalogView {
    let (view, action) = CatalogView::new().apply(CatalogEvent::ViewOpened, t0);
    assert_eq!(action, CatalogAction::Open(None));
    view
}

fn live_catalog(
    t0: Instant,
    cursor: u64,
    projects: Vec<Value>,
    threads: Vec<Value>,
) -> CatalogView {
    let (view, _) = open_catalog(t0).apply(snapshot_event(cursor, projects, threads), t0);
    let (view, action) = view.apply(CatalogEvent::Marker(None), t0);
    assert_eq!(action, CatalogAction::None);
    view
}

#[test]
fn b11_catalog_opens_one_stream_and_closes_thirty_seconds_after_last_view() {
    let t0 = Instant::now();
    let (view, action) = CatalogView::new().apply(CatalogEvent::ViewOpened, t0);
    assert_eq!(action, CatalogAction::Open(None));
    let (view, action) = view.apply(CatalogEvent::ViewOpened, t0);
    assert_eq!(action, CatalogAction::None);
    let (view, action) = view.apply(CatalogEvent::ViewClosed, t0);
    assert_eq!(action, CatalogAction::None);
    let (view, action) = view.apply(CatalogEvent::ViewClosed, t0);
    assert_eq!(action, CatalogAction::None);
    let before = t0 + CATALOG_CLOSE_DELAY - Duration::from_millis(1);
    let (view, action) = view.apply(CatalogEvent::Tick, before);
    assert_eq!(action, CatalogAction::None);
    let (view, action) = view.apply(CatalogEvent::Tick, t0 + CATALOG_CLOSE_DELAY);
    assert_eq!(action, CatalogAction::Close);
    assert_eq!(view.phase(), CatalogPhase::Empty);
}

#[test]
fn b12_b13_catalog_snapshot_and_ordered_cursor_updates() {
    let t0 = Instant::now();
    let (view, action) = open_catalog(t0).apply(
        snapshot_event(
            10,
            vec![row("p1", "one"), row("p2", "two")],
            vec![row("t1", "a")],
        ),
        t0,
    );
    assert_eq!(action, CatalogAction::None);
    assert_eq!(view.phase(), CatalogPhase::Synchronizing);
    assert_eq!(view.cursor(), Some(10));
    assert_eq!(view.projects().len(), 2);
    assert_eq!(view.threads().len(), 1);
    let (view, _) = view.apply(CatalogEvent::Marker(None), t0);
    assert_eq!(view.phase(), CatalogPhase::Live);

    let (view, _) = view.apply(cursor_update(11), t0);
    assert_eq!(view.cursor(), Some(11));
    assert_eq!(view.projects().len(), 2);
    let (view, _) = view.apply(cursor_update(11), t0);
    assert_eq!(view.cursor(), Some(11));
    let (view, _) = view.apply(cursor_update(9), t0);
    assert_eq!(view.cursor(), Some(11));
}

#[test]
fn b14_b30_catalog_row_updates_change_project_and_thread_rows() {
    let t0 = Instant::now();
    let view = live_catalog(
        t0,
        11,
        vec![row("p1", "one"), row("p2", "two")],
        vec![row("t1", "a")],
    );
    let (view, _) = view.apply(
        changed(
            12,
            CATALOG_CHANGE_PROJECT_CHANGED,
            row("p1", "renamed"),
            None,
        ),
        t0,
    );
    assert_eq!(view.cursor(), Some(12));
    assert_eq!(view.projects(), &[row("p1", "renamed"), row("p2", "two")]);
    let (view, _) = view.apply(
        changed(13, CATALOG_CHANGE_THREAD_CHANGED, row("t2", "b"), None),
        t0,
    );
    assert_eq!(view.threads().len(), 2);
    let (view, _) = view.apply(
        changed(
            14,
            CATALOG_CHANGE_THREAD_CHANGED,
            row("t1", "a"),
            Some(CatalogLocation::Retired),
        ),
        t0,
    );
    assert_eq!(view.threads(), &[row("t2", "b")]);
    assert_eq!(view.retired_threads(), &[row("t1", "a")]);
    let (view, _) = view.apply(removed(15, CATALOG_CHANGE_THREAD_REMOVED, "t2"), t0);
    assert!(view.threads().is_empty());
    let (view, _) = view.apply(removed(16, CATALOG_CHANGE_PROJECT_REMOVED, "p9"), t0);
    assert_eq!(view.projects().len(), 2);
    let (view, _) = view.apply(changed(17, "future-type", row("p1", "x"), None), t0);
    assert_eq!(view.projects(), &[row("p1", "renamed"), row("p2", "two")]);
    assert_eq!(view.cursor(), Some(17));
}

#[test]
fn b30_retired_location_moves_row_and_active_location_returns_it() {
    let t0 = Instant::now();
    let view = live_catalog(t0, 5, vec![row("p1", "one")], vec![row("t1", "a")]);
    let (view, _) = view.apply(
        changed(
            6,
            CATALOG_CHANGE_THREAD_CHANGED,
            row("t1", "a"),
            Some(CatalogLocation::Retired),
        ),
        t0,
    );
    assert!(view.threads().is_empty());
    assert_eq!(view.retired_threads(), &[row("t1", "a")]);
    let (view, _) = view.apply(
        changed(
            7,
            CATALOG_CHANGE_THREAD_CHANGED,
            row("t1", "back"),
            Some(CatalogLocation::Active),
        ),
        t0,
    );
    assert_eq!(view.threads(), &[row("t1", "back")]);
    assert!(view.retired_threads().is_empty());
    let (view, _) = view.apply(
        changed(
            8,
            CATALOG_CHANGE_THREAD_CHANGED,
            row("t1", "gone"),
            Some(CatalogLocation::Archived),
        ),
        t0,
    );
    assert!(view.threads().is_empty());
    assert!(view.retired_threads().is_empty());
}

fn retired_thread_update(cursor: u64, id: &str, title: &str) -> CatalogEvent {
    changed(
        cursor,
        CATALOG_CHANGE_THREAD_CHANGED,
        row(id, title),
        Some(CatalogLocation::Retired),
    )
}

/// Spec 14 A47 checks retired moves and unknown retired rows.
#[test]
fn a47_b30_b152_b153_catalog_rows_move_and_add_retired_threads() {
    let t0 = Instant::now();
    let view = live_catalog(t0, 1, vec![row("p1", "one")], vec![row("t1", "a")]);
    let (view, action) = view.apply(
        changed(2, CATALOG_CHANGE_PROJECT_CHANGED, row("p2", "two"), None),
        t0,
    );
    assert_eq!(action, CatalogAction::None);
    assert_eq!(view.projects().len(), 2);
    assert_eq!(view.cursor(), Some(2));
    let (view, action) = view.apply(
        changed(3, CATALOG_CHANGE_THREAD_CHANGED, row("t2", "new"), None),
        t0,
    );
    assert_eq!(action, CatalogAction::None);
    assert_eq!(view.threads().len(), 2);
    assert_eq!(view.cursor(), Some(3));
    let (view, action) = view.apply(removed(4, CATALOG_CHANGE_THREAD_REMOVED, "t9"), t0);
    assert_eq!(action, CatalogAction::None);
    assert_eq!(view.threads().len(), 2);
    assert_eq!(view.cursor(), Some(4));
    let (view, action) = view.apply(retired_thread_update(5, "t2", "new"), t0);
    assert_eq!(action, CatalogAction::None);
    assert_eq!(view.threads(), &[row("t1", "a")]);
    assert_eq!(view.retired_threads(), &[row("t2", "new")]);
    assert_eq!(view.cursor(), Some(5));
    let (view, action) = view.apply(retired_thread_update(6, "t8", "gone"), t0);
    assert_eq!(action, CatalogAction::None);
    assert_eq!(view.threads(), &[row("t1", "a")]);
    assert_eq!(
        view.retired_threads(),
        &[row("t2", "new"), row("t8", "gone")]
    );
    assert_eq!(view.cursor(), Some(6));
    let (view, action) = view.apply(removed(7, CATALOG_CHANGE_PROJECT_REMOVED, "p8"), t0);
    assert_eq!(action, CatalogAction::None);
    assert_eq!(view.projects().len(), 2);
    assert_eq!(view.cursor(), Some(7));
}

#[test]
fn b15_b143_catalog_reconnect_resumes_recent_snapshot_else_fresh_and_marker_finishes() {
    let t0 = Instant::now();
    let view = live_catalog(t0, 5, vec![row("p1", "one")], vec![row("t1", "a")]);
    let (view, _) = view.apply(CatalogEvent::StreamClosed, t0);
    assert_eq!(view.phase(), CatalogPhase::Held);
    let reconnect = CatalogEvent::Reconnect {
        server_version: VERSION.to_string(),
        migration_head: MIGRATION,
    };
    let (view, action) = view
        .clone()
        .apply(reconnect.clone(), t0 + SNAPSHOT_RESUME_MAX_AGE / 2);
    assert_eq!(action, CatalogAction::Open(Some(5)));
    let (view, action) = view.apply(reconnect.clone(), t0 + SNAPSHOT_RESUME_MAX_AGE);
    assert_eq!(action, CatalogAction::Open(None));
    let other_version = CatalogEvent::Reconnect {
        server_version: "9.9.9".to_string(),
        migration_head: MIGRATION,
    };
    let (_, action) = view
        .clone()
        .apply(other_version, t0 + Duration::from_secs(1));
    assert_eq!(action, CatalogAction::Open(None));
    let other_migration = CatalogEvent::Reconnect {
        server_version: VERSION.to_string(),
        migration_head: Some(2),
    };
    let (_, action) = view.apply(other_migration, t0 + Duration::from_secs(1));
    assert_eq!(action, CatalogAction::Open(None));

    let resumed = CatalogView::new();
    let (resumed, _) = resumed.apply(snapshot_event(5, vec![], vec![row("t1", "a")]), t0);
    let (resumed, _) = resumed.apply(CatalogEvent::Marker(None), t0);
    let (resumed, _) = resumed.apply(CatalogEvent::StreamClosed, t0);
    let (resumed, action) = resumed.apply(reconnect, t0 + Duration::from_secs(1));
    assert_eq!(action, CatalogAction::Open(Some(5)));
    let (resumed, _) = resumed.apply(cursor_update(6), t0 + Duration::from_secs(1));
    assert_eq!(resumed.cursor(), Some(6));
    let (resumed, _) = resumed.apply(CatalogEvent::Marker(Some(8)), t0 + Duration::from_secs(1));
    assert_eq!(resumed.cursor(), Some(8));
    assert_eq!(resumed.phase(), CatalogPhase::Live);
}

#[test]
fn b16_catalog_failed_replay_keeps_rows_and_loads_fresh_snapshot() {
    let t0 = Instant::now();
    let view = live_catalog(t0, 5, vec![row("p1", "one")], vec![row("t1", "a")]);
    let (view, action) = view.apply(CatalogEvent::ReplayFailed, t0);
    assert_eq!(action, CatalogAction::Reload);
    assert_eq!(view.phase(), CatalogPhase::Synchronizing);
    assert_eq!(view.projects().len(), 1);
    assert_eq!(view.threads().len(), 1);
    let (view, action) = view.apply(cursor_update(6), t0);
    assert_eq!(action, CatalogAction::None);
    assert_eq!(view.cursor(), Some(5));
    let (view, _) = view.apply(
        snapshot_event(9, vec![row("p2", "fresh")], vec![row("t3", "c")]),
        t0,
    );
    assert_eq!(view.cursor(), Some(9));
    assert_eq!(view.projects(), &[row("p2", "fresh")]);
    let (view, _) = view.apply(CatalogEvent::Marker(None), t0);
    assert_eq!(view.phase(), CatalogPhase::Live);
}

fn projection() -> Value {
    json!({
        "thread": {"thread_id": "thread-1", "title": "One", "retired": false},
        "items": [{
            "item_id": "a1",
            "thread_id": "thread-1",
            "ordinal": 1,
            "type": "message",
            "status": "running",
            "body": {
                "role": "assistant",
                "maker": "agent",
                "text": "Hi 😀",
                "created_at": "2026-12-22T00:00:00Z"
            },
            "updated_at": "2026-12-22T00:00:00Z"
        }]
    })
}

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
            "created_at": "2026-12-22T00:00:00Z"
        },
        "updated_at": updated_at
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

fn text_chunk_update(cursor: u64, target_id: &str, offset: u64, chunk: &str) -> ThreadUpdate {
    text_chunk_update_with(cursor, target_id, offset, chunk, None, None)
}

fn text_chunk_update_with(
    cursor: u64,
    target_id: &str,
    offset: u64,
    chunk: &str,
    is_final: Option<bool>,
    updated_at: Option<&str>,
) -> ThreadUpdate {
    ThreadUpdate {
        cursor,
        event: None,
        text_chunk: Some(TextChunk {
            target_kind: TextChunkTargetKind::ActivityItem,
            target_id: target_id.to_string(),
            offset,
            chunk: chunk.to_string(),
            recorded_at: Timestamp::new("2026-12-22T00:00:00Z").expect("timestamp"),
            is_final,
            updated_at: updated_at.map(|text| Timestamp::new(text).expect("timestamp")),
            pair_updated_at: None,
        }),
    }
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

fn event_update(cursor: u64, event_type: &str) -> ThreadUpdate {
    ThreadUpdate {
        cursor,
        event: Some(json!({"type": event_type})),
        text_chunk: None,
    }
}

fn event_update_with_payload(cursor: u64, event_type: &str, payload: Value) -> ThreadUpdate {
    ThreadUpdate {
        cursor,
        event: Some(json!({"type": event_type, "payload": payload})),
        text_chunk: None,
    }
}

fn opened_thread(t0: Instant) -> ThreadView {
    let (view, action) = ThreadView::new().apply(ThreadEvent::ViewOpened, t0);
    assert_eq!(
        action,
        ThreadAction::Subscribe {
            cursor: None,
            stream_text: true
        }
    );
    view
}

fn live_thread(t0: Instant, cursor: u64) -> ThreadView {
    let (view, _) = opened_thread(t0).apply(
        ThreadEvent::Snapshot(thread_snapshot(cursor, projection())),
        t0,
    );
    let (view, action) = view.apply(ThreadEvent::Marker, t0);
    assert_eq!(action, ThreadAction::None);
    assert_eq!(view.phase(), ThreadPhase::Live);
    view
}

#[test]
fn b17_b18_thread_views_share_one_view_and_keep_it_five_minutes_after_close() {
    let t0 = Instant::now();
    let (view, _) = opened_thread(t0).apply(ThreadEvent::ViewOpened, t0);
    let (view, action) = view.apply(ThreadEvent::Snapshot(thread_snapshot(5, projection())), t0);
    assert_eq!(action, ThreadAction::None);
    let (view, _) = view.apply(ThreadEvent::Marker, t0);
    let (view, action) = view.apply(ThreadEvent::ViewClosed, t0);
    assert_eq!(action, ThreadAction::None);
    let (view, action) = view.apply(ThreadEvent::ViewClosed, t0);
    assert_eq!(action, ThreadAction::Unsubscribe);
    assert_eq!(view.phase(), ThreadPhase::Held);
    assert!(view.projection().is_some());
    let later = t0 + THREAD_KEEP_DELAY - Duration::from_millis(1);
    let (view, _) = view.apply(ThreadEvent::Tick, later);
    assert!(view.projection().is_some());
    let (view, action) = view.apply(ThreadEvent::ViewOpened, later);
    assert_eq!(
        action,
        ThreadAction::Subscribe {
            cursor: Some(5),
            stream_text: true
        }
    );
    assert!(view.projection().is_some());
    let (view, _) = view.apply(ThreadEvent::ViewClosed, later);
    let at = later + THREAD_KEEP_DELAY;
    let (view, _) = view.apply(ThreadEvent::Tick, at);
    assert_eq!(view.phase(), ThreadPhase::Empty);
    assert!(view.projection().is_none());
    assert_eq!(view.cursor(), None);
    let (_, action) = view.apply(ThreadEvent::ViewOpened, at);
    assert_eq!(
        action,
        ThreadAction::Subscribe {
            cursor: None,
            stream_text: true
        }
    );
}

#[test]
fn b19_b20_b18_thread_snapshot_updates_resume_and_replay_failure() {
    let t0 = Instant::now();
    let view = live_thread(t0, 5);
    let (view, action) = view.apply(ThreadEvent::Update(event_update(5, "future.changed")), t0);
    assert_eq!(action, ThreadAction::None);
    assert_eq!(view.cursor(), Some(5));
    let custom: fn(&str) -> bool = |name| name == "future.changed";
    let (custom_view, _) = ThreadView::with_classifier(custom).apply(ThreadEvent::ViewOpened, t0);
    let (custom_view, _) =
        custom_view.apply(ThreadEvent::Snapshot(thread_snapshot(5, projection())), t0);
    let (custom_view, _) = custom_view.apply(ThreadEvent::Marker, t0);
    let (custom_view, _) =
        custom_view.apply(ThreadEvent::Update(event_update(6, "future.changed")), t0);
    let (custom_view, _) =
        custom_view.apply(ThreadEvent::Update(event_update(7, "future.changed")), t0);
    assert_eq!(custom_view.cursor(), Some(7));

    let (view, _) = view.apply(ThreadEvent::Update(event_update(6, "unknown.type")), t0);
    assert_eq!(view.cursor(), Some(6));
    assert_eq!(view.projection(), Some(&projection()));
    let (view, _) = view.apply(ThreadEvent::StreamClosed, t0);
    assert_eq!(view.phase(), ThreadPhase::Held);
    assert!(view.projection().is_some());
    let (view, action) = view.apply(ThreadEvent::Reconnect, t0);
    assert_eq!(
        action,
        ThreadAction::Subscribe {
            cursor: Some(6),
            stream_text: true
        }
    );
    let (view, action) = view.apply(ThreadEvent::ReplayFailed, t0);
    assert_eq!(action, ThreadAction::FreshSnapshot { stream_text: true });
    assert!(view.projection().is_some());
    let (view, _) = view.apply(
        ThreadEvent::Snapshot(thread_snapshot(9, json!({"messages": []}))),
        t0,
    );
    assert_eq!(view.cursor(), Some(9));
    assert_eq!(view.projection(), Some(&json!({"messages": []})));
    let (view, _) = view.apply(ThreadEvent::Marker, t0);
    assert_eq!(view.phase(), ThreadPhase::Live);
}

#[test]
fn b21_text_delta_uses_utf16_offsets_and_ignores_duplicates() {
    let t0 = Instant::now();
    let view = live_thread(t0, 5);
    let (view, action) = view.apply(
        ThreadEvent::Update(text_chunk_update(6, "a1", 5, " there")),
        t0,
    );
    assert_eq!(action, ThreadAction::None);
    assert_eq!(view.cursor(), Some(6));
    assert_eq!(
        view.projection().expect("projection")["items"][0]["body"]["text"],
        "Hi 😀 there"
    );
    let (view, _) = view.apply(
        ThreadEvent::Update(text_chunk_update(6, "a1", 5, " again")),
        t0,
    );
    assert_eq!(view.cursor(), Some(6));
    assert_eq!(
        view.projection().expect("projection")["items"][0]["body"]["text"],
        "Hi 😀 there"
    );
}

#[test]
fn b21_two_text_delta_mismatches_switch_to_full_updates() {
    let t0 = Instant::now();
    let view = live_thread(t0, 5);
    let (view, action) = view.apply(
        ThreadEvent::Update(text_chunk_update(7, "a1", 4, " bad")),
        t0,
    );
    assert_eq!(action, ThreadAction::FreshSnapshot { stream_text: true });
    assert_eq!(view.cursor(), Some(5));
    assert_eq!(THREAD_TEXT_LIMIT, 2);
    assert!(!view.full_updates());

    let (view, _) = view.apply(ThreadEvent::Snapshot(thread_snapshot(8, projection())), t0);
    let (view, _) = view.apply(ThreadEvent::Marker, t0);
    let (view, action) = view.apply(
        ThreadEvent::Update(text_chunk_update(9, "missing", 0, " bad")),
        t0,
    );
    assert_eq!(action, ThreadAction::FreshSnapshot { stream_text: false });
    assert!(view.full_updates());
    assert_eq!(view.cursor(), Some(8));
}

#[test]
fn activity_item_changed_adds_and_replaces_items_in_ordinal_order() {
    let t0 = Instant::now();
    let view = live_thread(t0, 5);
    let earlier = item_value("a0", 0, "Zero", "completed", "2026-12-22T00:00:01Z");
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
    let replaced = item_value("a1", 1, "Changed", "completed", "2026-12-22T00:00:02Z");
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
fn text_chunk_updates_item_meta_on_the_final_chunk() {
    let t0 = Instant::now();
    let snapshot = json!({
        "items": [item_value("a1", 1, "Hel", "running", "2026-12-22T00:00:00Z")]
    });
    let (view, _) =
        opened_thread(t0).apply(ThreadEvent::Snapshot(thread_snapshot(5, snapshot)), t0);
    let (view, _) = view.apply(ThreadEvent::Marker, t0);
    let (view, action) = view.apply(
        ThreadEvent::Update(text_chunk_update_with(
            6,
            "a1",
            3,
            "lo",
            None,
            Some("2026-12-22T00:00:01Z"),
        )),
        t0,
    );
    assert_eq!(action, ThreadAction::None);
    let item = view.projection().expect("projection")["items"][0].clone();
    assert_eq!(item["body"]["text"], "Hello");
    assert_eq!(item["status"], "running");
    assert_eq!(item["updated_at"], "2026-12-22T00:00:01Z");
    let (view, action) = view.apply(
        ThreadEvent::Update(text_chunk_update_with(
            7,
            "a1",
            5,
            " world",
            Some(true),
            Some("2026-12-22T00:00:02Z"),
        )),
        t0,
    );
    assert_eq!(action, ThreadAction::None);
    let item = view.projection().expect("projection")["items"][0].clone();
    assert_eq!(item["body"]["text"], "Hello world");
    assert_eq!(item["status"], "completed");
    assert_eq!(item["updated_at"], "2026-12-22T00:00:02Z");
    assert_eq!(view.cursor(), Some(7));
}

#[test]
fn b23_loading_and_syncing_notes_delay_and_stay() {
    let t0 = Instant::now();
    assert_eq!(NOTE_DELAY, Duration::from_millis(400));
    assert_eq!(NOTE_STAY, Duration::from_millis(400));
    let view = opened_thread(t0);
    let (view, _) = view.apply(ThreadEvent::Tick, t0 + Duration::from_millis(399));
    assert_eq!(view.note(), None);
    let (view, _) = view.apply(ThreadEvent::Tick, t0 + Duration::from_millis(400));
    assert_eq!(view.note(), Some(ThreadNote::Loading));
    let (view, _) = view.apply(
        ThreadEvent::Snapshot(thread_snapshot(5, projection())),
        t0 + Duration::from_millis(500),
    );
    let (view, _) = view.apply(ThreadEvent::Tick, t0 + Duration::from_millis(799));
    assert_eq!(view.note(), Some(ThreadNote::Loading));
    let (view, _) = view.apply(ThreadEvent::Tick, t0 + Duration::from_millis(800));
    assert_eq!(view.note(), None);
    let (view, _) = view.apply(ThreadEvent::Tick, t0 + Duration::from_millis(900));
    assert_eq!(view.note(), Some(ThreadNote::Syncing));
    let (view, _) = view.apply(ThreadEvent::Marker, t0 + Duration::from_millis(1000));
    let (view, _) = view.apply(ThreadEvent::Tick, t0 + Duration::from_millis(1299));
    assert_eq!(view.note(), Some(ThreadNote::Syncing));
    let (view, _) = view.apply(ThreadEvent::Tick, t0 + Duration::from_millis(1300));
    assert_eq!(view.note(), None);
}

#[test]
fn b23_b24_failed_note_and_deletion_drops_the_view() {
    let t0 = Instant::now();
    let view = live_thread(t0, 5);
    let (view, _) = view.apply(
        ThreadEvent::SubscriptionFailed,
        t0 + Duration::from_millis(2000),
    );
    let (view, _) = view.apply(ThreadEvent::Tick, t0 + Duration::from_millis(2399));
    assert_eq!(view.note(), None);
    let (view, _) = view.apply(ThreadEvent::Tick, t0 + Duration::from_millis(2400));
    assert_eq!(view.note(), Some(ThreadNote::Failed));
    let (view, _) = view.apply(
        ThreadEvent::Snapshot(thread_snapshot(6, projection())),
        t0 + Duration::from_millis(2500),
    );
    let (view, _) = view.apply(ThreadEvent::Marker, t0 + Duration::from_millis(2500));
    let (view, _) = view.apply(ThreadEvent::Tick, t0 + Duration::from_millis(2799));
    assert_eq!(view.note(), Some(ThreadNote::Failed));
    let (view, _) = view.apply(ThreadEvent::Tick, t0 + Duration::from_millis(2800));
    assert_eq!(view.note(), None);

    let (view, action) = view.apply(
        ThreadEvent::Update(event_update(7, THREAD_DELETED_EVENT)),
        t0 + Duration::from_millis(2900),
    );
    assert_eq!(action, ThreadAction::Unsubscribe);
    assert_eq!(view.phase(), ThreadPhase::Deleted);
    assert!(view.projection().is_none());
    assert_eq!(view.cursor(), Some(7));
    let (view, action) = view.apply(
        ThreadEvent::Update(event_update(8, "future.type")),
        t0 + Duration::from_millis(3000),
    );
    assert_eq!(action, ThreadAction::None);
    assert_eq!(view.phase(), ThreadPhase::Deleted);
}

#[test]
fn n1_thread_view_applies_renamed_and_retired_to_projection_without_an_event_list() {
    let t0 = Instant::now();
    let initial = json!({
        "thread": {"thread_id": "thread-1", "title": "Old", "retired": false},
        "items": []
    });
    let (view, _) = opened_thread(t0).apply(ThreadEvent::Snapshot(thread_snapshot(5, initial)), t0);
    let (view, _) = view.apply(ThreadEvent::Marker, t0);
    let renamed = json!({"thread_id": "thread-1", "title": "New", "retired": false});
    let (view, action) = view.apply(
        ThreadEvent::Update(event_update_with_payload(6, THREAD_RENAMED_EVENT, renamed)),
        t0,
    );
    assert_eq!(action, ThreadAction::None);
    assert_eq!(view.cursor(), Some(6));
    assert_eq!(
        view.projection().expect("projection")["thread"]["title"],
        "New"
    );
    let retired = json!({"thread_id": "thread-1", "title": "New", "retired": true});
    let (view, action) = view.apply(
        ThreadEvent::Update(event_update_with_payload(7, THREAD_RETIRED_EVENT, retired)),
        t0,
    );
    assert_eq!(action, ThreadAction::None);
    assert_eq!(view.cursor(), Some(7));
    assert_eq!(
        view.projection().expect("projection")["thread"]["retired"],
        true
    );
    let (view, _) = view.apply(ThreadEvent::Update(event_update(8, "unknown.type")), t0);
    assert_eq!(view.cursor(), Some(8));
    assert_eq!(
        view.projection().expect("projection")["thread"]["title"],
        "New"
    );
}
