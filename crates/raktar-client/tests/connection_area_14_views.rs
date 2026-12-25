//! Integration tests for spec 14 rules 14-A6-06 and 14-A9-08.

use std::time::{Duration, Instant};

use raktar_client::{
    CatalogAction, CatalogEvent, CatalogPhase, CatalogView, NOTE_DELAY, NOTE_STAY,
    SNAPSHOT_RESUME_MAX_AGE, THREAD_TEXT_LIMIT, ThreadAction, ThreadEvent, ThreadNote, ThreadPhase,
    ThreadView,
};
use raktar_wire::{
    CatalogSnapshot, THREAD_RENAMED_EVENT, TextChunk, TextChunkTargetKind, ThreadSnapshot,
    ThreadUpdate, Timestamp,
};
use serde_json::{Value, json};

const TWELVE_HOURS: Duration = Duration::from_secs(12 * 3_600);
const EXTRA_BREAK: Duration = Duration::from_secs(3_600);
const EXPECTED_NOTE_DURATION: Duration = Duration::from_millis(400);
const ONE_MILLI: Duration = Duration::from_millis(1);
const RECOVERY_DELAY: Duration = Duration::from_millis(100);
const ONE_SECOND: Duration = Duration::from_secs(1);

const SERVER_VERSION: &str = "0.1.0";
const NEW_SERVER_VERSION: &str = "0.2.0";
const MIGRATION_HEAD: Option<i64> = Some(1);
const PROJECT_ID: &str = "project-1";
const PROJECT_TITLE: &str = "Project Alpha";
const THREAD_ID: &str = "thread-1";
const TITLE_ALPHA: &str = "Alpha";
const TITLE_BETA: &str = "Beta";
const ITEM_ID: &str = "a1";
const MISSING_ITEM_ID: &str = "missing-item";
const INITIAL_TEXT: &str = "Hi";
const BAD_CHUNK: &str = " bad";
const RECORDED_AT: &str = "2026-12-22T00:00:00Z";
const MESSAGE_ORDINAL: u64 = 1;
const BASE_CURSOR: u64 = 5;
const UPDATE_CURSOR: u64 = 6;
const FRESH_CURSOR: u64 = 8;
const SECOND_MISMATCH_CURSOR: u64 = 9;
const BAD_OFFSET: u64 = 99;
const ZERO_OFFSET: u64 = 0;
const EXPECTED_TEXT_LIMIT: u8 = 2;

fn thread_projection(title: &str) -> Value {
    json!({
        "thread": {"thread_id": THREAD_ID, "title": title, "retired": false},
        "items": [{
            "item_id": ITEM_ID,
            "thread_id": THREAD_ID,
            "ordinal": MESSAGE_ORDINAL,
            "type": "message",
            "status": "running",
            "body": {
                "role": "assistant",
                "maker": "agent",
                "text": INITIAL_TEXT,
                "created_at": RECORDED_AT
            },
            "updated_at": RECORDED_AT
        }]
    })
}

fn thread_snapshot(cursor: u64, title: &str) -> ThreadSnapshot {
    ThreadSnapshot {
        cursor,
        projection: thread_projection(title),
        older_page_token: None,
        has_older_items: None,
    }
}

fn text_chunk_update(cursor: u64, target_id: &str, offset: u64, chunk: &str) -> ThreadUpdate {
    let recorded_at = Timestamp::new(RECORDED_AT).expect("valid timestamp");
    ThreadUpdate {
        cursor,
        event: None,
        text_chunk: Some(TextChunk {
            target_kind: TextChunkTargetKind::ActivityItem,
            target_id: target_id.to_string(),
            offset,
            chunk: chunk.to_string(),
            recorded_at,
            is_final: None,
            updated_at: None,
            pair_updated_at: None,
        }),
    }
}

fn renamed_update(cursor: u64, title: &str) -> ThreadUpdate {
    let payload = json!({"thread_id": THREAD_ID, "title": title, "retired": false});
    ThreadUpdate {
        cursor,
        event: Some(json!({"type": THREAD_RENAMED_EVENT, "payload": payload})),
        text_chunk: None,
    }
}

fn live_thread(t0: Instant, cursor: u64, title: &str) -> ThreadView {
    let (view, action) = ThreadView::new().apply(ThreadEvent::ViewOpened, t0);
    assert_eq!(
        action,
        ThreadAction::Subscribe {
            cursor: None,
            stream_text: true
        }
    );
    let snapshot = ThreadEvent::Snapshot(thread_snapshot(cursor, title));
    let (view, action) = view.apply(snapshot, t0);
    assert_eq!(action, ThreadAction::None);
    let (view, action) = view.apply(ThreadEvent::Marker, t0);
    assert_eq!(action, ThreadAction::None);
    assert_eq!(view.phase(), ThreadPhase::Live);
    assert_eq!(view.note(), None);
    view
}

fn live_catalog(t0: Instant) -> CatalogView {
    let snapshot = CatalogSnapshot {
        cursor: BASE_CURSOR,
        projects: vec![json!({"id": PROJECT_ID, "title": PROJECT_TITLE})],
        threads: vec![json!({"id": THREAD_ID, "title": TITLE_ALPHA})],
        retired_threads: Vec::new(),
    };
    let (view, action) = CatalogView::new().apply(CatalogEvent::ViewOpened, t0);
    assert_eq!(action, CatalogAction::Open(None));
    let event = CatalogEvent::Snapshot {
        snapshot,
        server_version: SERVER_VERSION.to_string(),
        migration_head: MIGRATION_HEAD,
    };
    let (view, _) = view.apply(event, t0);
    let (view, _) = view.apply(CatalogEvent::Marker(None), t0);
    assert_eq!(view.phase(), CatalogPhase::Live);
    view
}

fn assert_catalog_requires_fresh_snapshot(t0: Instant, after_long_break: Instant) {
    let (held, _) = live_catalog(t0).apply(CatalogEvent::StreamClosed, t0);
    assert_eq!(held.phase(), CatalogPhase::Held);
    let same_version = CatalogEvent::Reconnect {
        server_version: SERVER_VERSION.to_string(),
        migration_head: MIGRATION_HEAD,
    };
    let (_, action) = held.clone().apply(same_version, after_long_break);
    assert_eq!(action, CatalogAction::Open(None));
    let new_version = CatalogEvent::Reconnect {
        server_version: NEW_SERVER_VERSION.to_string(),
        migration_head: MIGRATION_HEAD,
    };
    let (_, action) = held.apply(new_version, t0 + ONE_SECOND);
    assert_eq!(action, CatalogAction::Open(None));
}

fn recover_and_clear_note(
    view: ThreadView,
    cursor: u64,
    mismatch_at: Instant,
) -> (ThreadView, Instant) {
    let shown_at = mismatch_at + NOTE_DELAY;
    let (view, _) = view.apply(ThreadEvent::Tick, shown_at);
    assert_eq!(view.note(), Some(ThreadNote::Syncing));
    let recover_at = shown_at + RECOVERY_DELAY;
    let snapshot = ThreadEvent::Snapshot(thread_snapshot(cursor, TITLE_ALPHA));
    let (view, _) = view.apply(snapshot, recover_at);
    let (view, _) = view.apply(ThreadEvent::Marker, recover_at);
    assert_eq!(view.phase(), ThreadPhase::Live);
    assert_eq!(view.cursor(), Some(cursor));
    let clear_at = shown_at + NOTE_STAY;
    let (view, _) = view.apply(ThreadEvent::Tick, clear_at);
    assert_eq!(view.note(), None);
    (view, clear_at)
}

/// Spec 14 rule 14-A6-06 checks thread reconnect past twelve hours.
#[test]
fn a6_b15_thread_view_resumes_from_cursor_past_twelve_hours_without_snapshot() {
    assert_eq!(SNAPSHOT_RESUME_MAX_AGE, TWELVE_HOURS);
    let t0 = Instant::now();
    let view = live_thread(t0, BASE_CURSOR, TITLE_ALPHA);
    let (view, action) = view.apply(ThreadEvent::StreamClosed, t0);
    assert_eq!(action, ThreadAction::None);
    assert_eq!(view.phase(), ThreadPhase::Held);
    assert!(view.projection().is_some());

    let after_long_break = t0 + SNAPSHOT_RESUME_MAX_AGE + EXTRA_BREAK;
    let (view, action) = view.apply(ThreadEvent::Tick, after_long_break);
    assert_eq!(action, ThreadAction::None);
    assert_eq!(view.phase(), ThreadPhase::Held);
    assert_eq!(view.cursor(), Some(BASE_CURSOR));
    assert!(view.projection().is_some());

    let (view, action) = view.apply(ThreadEvent::Reconnect, after_long_break);
    assert_eq!(
        action,
        ThreadAction::Subscribe {
            cursor: Some(BASE_CURSOR),
            stream_text: true
        }
    );
    assert_eq!(view.phase(), ThreadPhase::Synchronizing);

    let rename = ThreadEvent::Update(renamed_update(UPDATE_CURSOR, TITLE_BETA));
    let (view, action) = view.apply(rename, after_long_break);
    assert_eq!(action, ThreadAction::None);
    let (view, action) = view.apply(ThreadEvent::Marker, after_long_break);
    assert_eq!(action, ThreadAction::None);
    assert_eq!(view.cursor(), Some(UPDATE_CURSOR));
    assert_eq!(view.phase(), ThreadPhase::Live);
    let title = &view.projection().expect("projection")["thread"]["title"];
    assert_eq!(title, TITLE_BETA);

    assert_catalog_requires_fresh_snapshot(t0, after_long_break);
}

/// Spec 14 rule 14-A9-08 checks syncing note timing after a delta mismatch.
#[test]
fn a9_b21_b23_e6_text_delta_mismatch_shows_syncing_note_after_delay() {
    assert_eq!(NOTE_DELAY, EXPECTED_NOTE_DURATION);
    assert_eq!(NOTE_STAY, EXPECTED_NOTE_DURATION);
    let t0 = Instant::now();
    let view = live_thread(t0, BASE_CURSOR, TITLE_ALPHA);
    let t1 = t0 + ONE_SECOND;
    let bad_update = text_chunk_update(UPDATE_CURSOR, ITEM_ID, BAD_OFFSET, BAD_CHUNK);
    let (view, action) = view.apply(ThreadEvent::Update(bad_update), t1);
    assert_eq!(action, ThreadAction::FreshSnapshot { stream_text: true });
    assert_eq!(view.phase(), ThreadPhase::Synchronizing);
    assert!(view.projection().is_some());
    assert_eq!(view.cursor(), Some(BASE_CURSOR));
    assert_eq!(view.note(), None);

    let (view, _) = view.apply(ThreadEvent::Tick, t1 + NOTE_DELAY - ONE_MILLI);
    assert_eq!(view.note(), None);
    let (view, _) = view.apply(ThreadEvent::Tick, t1 + NOTE_DELAY);
    assert_eq!(view.note(), Some(ThreadNote::Syncing));

    let recover_at = t1 + NOTE_DELAY + RECOVERY_DELAY;
    let snapshot = ThreadEvent::Snapshot(thread_snapshot(FRESH_CURSOR, TITLE_ALPHA));
    let (view, _) = view.apply(snapshot, recover_at);
    let (view, _) = view.apply(ThreadEvent::Marker, recover_at);
    assert_eq!(view.phase(), ThreadPhase::Live);
    assert_eq!(view.cursor(), Some(FRESH_CURSOR));

    let before_clear = t1 + NOTE_DELAY + NOTE_STAY - ONE_MILLI;
    let (view, _) = view.apply(ThreadEvent::Tick, before_clear);
    assert_eq!(view.note(), Some(ThreadNote::Syncing));
    let (view, _) = view.apply(ThreadEvent::Tick, t1 + NOTE_DELAY + NOTE_STAY);
    assert_eq!(view.note(), None);
}

/// Spec 14 rules 14-A9-08 and B21 check full updates after two mismatches.
#[test]
fn a9_b21_e6_second_mismatch_missing_target_shows_syncing_note_and_uses_full_updates() {
    assert_eq!(THREAD_TEXT_LIMIT, EXPECTED_TEXT_LIMIT);
    let t0 = Instant::now();
    let view = live_thread(t0, BASE_CURSOR, TITLE_ALPHA);
    let t1 = t0 + ONE_SECOND;
    let first_bad = text_chunk_update(UPDATE_CURSOR, ITEM_ID, BAD_OFFSET, BAD_CHUNK);
    let (view, action) = view.apply(ThreadEvent::Update(first_bad), t1);
    assert_eq!(action, ThreadAction::FreshSnapshot { stream_text: true });
    assert!(!view.full_updates());

    let (view, cleared_at) = recover_and_clear_note(view, FRESH_CURSOR, t1);
    let t2 = cleared_at + ONE_SECOND;
    let missing_target = text_chunk_update(
        SECOND_MISMATCH_CURSOR,
        MISSING_ITEM_ID,
        ZERO_OFFSET,
        BAD_CHUNK,
    );
    let (view, action) = view.apply(ThreadEvent::Update(missing_target), t2);
    assert_eq!(action, ThreadAction::FreshSnapshot { stream_text: false });
    assert!(view.full_updates());
    assert_eq!(view.phase(), ThreadPhase::Synchronizing);
    assert_eq!(view.cursor(), Some(FRESH_CURSOR));
    assert!(view.projection().is_some());
    assert_eq!(view.note(), None);

    let (view, _) = view.apply(ThreadEvent::Tick, t2 + NOTE_DELAY - ONE_MILLI);
    assert_eq!(view.note(), None);
    let (view, _) = view.apply(ThreadEvent::Tick, t2 + NOTE_DELAY);
    assert_eq!(view.note(), Some(ThreadNote::Syncing));
}
