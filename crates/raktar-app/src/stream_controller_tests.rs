//! Unit tests for the stream controller of spec 14.

use super::*;
use raktar_client::CatalogPhase;
use raktar_wire::{
    CATALOG_CHANGE_THREAD_REMOVED, CatalogChange, CatalogLocation, CatalogSnapshot, CatalogUpdate,
    ErrorTag, TextChunk, TextChunkTargetKind, ThreadSnapshot, Timestamp,
};
use serde_json::json;

fn apply_actions(
    open_catalog: &mut bool,
    open_thread: &mut Option<String>,
    actions: &[StreamAction],
) {
    for action in actions {
        match action {
            StreamAction::SubscribeCatalog(_) | StreamAction::ReloadCatalog => {
                assert!(!*open_catalog, "catalog subscription opened twice");
                *open_catalog = true;
            }
            StreamAction::CloseCatalog => {
                assert!(*open_catalog, "catalog subscription closed twice");
                *open_catalog = false;
            }
            StreamAction::SubscribeThread { thread_id, .. } => {
                assert!(open_thread.is_none(), "thread subscription opened twice");
                *open_thread = Some(thread_id.clone());
            }
            StreamAction::UnsubscribeThread => {
                assert!(open_thread.take().is_some(), "thread closed twice");
            }
        }
    }
}

fn snapshot() -> CatalogSnapshot {
    CatalogSnapshot {
        cursor: 1,
        projects: vec![json!({"id": "p1", "title": "Work"})],
        threads: vec![json!({"id": "t1", "project_id": "p1", "title": "Alpha"})],
        retired_threads: Vec::new(),
    }
}

#[test]
fn b11_b17_r1_7_one_catalog_and_one_thread_subscription_with_no_leak() {
    let now = Instant::now();
    let mut controller = StreamController::new();
    let mut catalog_open = false;
    let mut thread_open: Option<String> = None;
    let start = controller.start(now);
    apply_actions(&mut catalog_open, &mut thread_open, &start);
    assert!(catalog_open);
    assert!(thread_open.is_none());
    let first = controller.route_changed(Some("t1".to_string()), now);
    apply_actions(&mut catalog_open, &mut thread_open, &first);
    assert_eq!(thread_open.as_deref(), Some("t1"));
    for index in 0..20 {
        let route = format!("thread-{index}");
        let actions = controller.route_changed(Some(route.clone()), now);
        assert!(
            actions
                .iter()
                .any(|action| matches!(action, StreamAction::UnsubscribeThread))
        );
        apply_actions(&mut catalog_open, &mut thread_open, &actions);
        assert_eq!(thread_open.as_deref(), Some(route.as_str()));
        assert!(catalog_open);
    }
    let close = controller.route_changed(None, now);
    apply_actions(&mut catalog_open, &mut thread_open, &close);
    assert!(thread_open.is_none());
    assert!(catalog_open);
    let again = controller.route_changed(None, now);
    assert!(again.is_empty());
}

const TEST_SERVER_VERSION: &str = "1.2.3";
const TEST_MIGRATION_HEAD: Option<i64> = Some(4);

fn live_profile() -> raktar_client::ProfileStamp {
    raktar_client::ProfileStamp {
        server_version: TEST_SERVER_VERSION.to_string(),
        migration_head: TEST_MIGRATION_HEAD,
    }
}

fn open_live_thread(controller: &mut StreamController, now: Instant) {
    let _ = controller.start(now);
    controller.set_profile(Some(live_profile()));
    let _ = controller.route_changed(Some("t1".to_string()), now);
    let _ = controller.catalog_event(CatalogStreamEvent::Snapshot(snapshot()), now);
    let _ = controller.catalog_event(CatalogStreamEvent::Marker(None), now);
    let thread_snapshot = ThreadSnapshot {
        cursor: 4,
        projection: json!({"thread": {"thread_id": "t1", "title": "Alpha"}}),
        older_page_token: None,
        has_older_items: None,
    };
    let _ = controller.thread_event(ThreadStreamEvent::Snapshot(thread_snapshot), now);
    let _ = controller.thread_event(ThreadStreamEvent::Marker, now);
}

fn streamed_item_snapshot() -> ThreadSnapshot {
    ThreadSnapshot {
        cursor: 4,
        projection: json!({
            "thread": {"thread_id": "t1", "title": "Alpha"},
            "runs": [{"run_id": "r1", "thread_id": "t1", "ordinal": 1, "status": "running"}],
            "pending_requests": [],
            "items": [{
                "item_id": "m1",
                "thread_id": "t1",
                "run_id": "r1",
                "ordinal": 1,
                "type": "message",
                "status": "running",
                "body": {
                    "role": "assistant",
                    "maker": "agent",
                    "text": "he",
                    "created_at": "2026-12-21T16:00:00Z"
                },
                "updated_at": "2026-12-21T16:00:00Z"
            }]
        }),
        older_page_token: None,
        has_older_items: None,
    }
}

fn appended_text_update() -> raktar_wire::ThreadUpdate {
    let stamp = Timestamp::new("2026-12-21T16:00:01Z").expect("timestamp");
    raktar_wire::ThreadUpdate {
        cursor: 5,
        event: None,
        text_chunk: Some(TextChunk {
            target_kind: TextChunkTargetKind::Message,
            target_id: "m1".to_string(),
            offset: 2,
            chunk: "llo".to_string(),
            recorded_at: stamp.clone(),
            is_final: Some(true),
            updated_at: Some(stamp),
            pair_updated_at: None,
        }),
    }
}

#[test]
fn b17_r1_3_controller_keeps_data_over_a_reconnect() {
    let now = Instant::now();
    let mut controller = StreamController::new();
    open_live_thread(&mut controller, now);
    assert_eq!(controller.catalog_data().phase, CatalogPhase::Live);
    assert_eq!(
        controller.thread_data().and_then(|data| data.title),
        Some("Alpha".to_string())
    );
    let lost = controller.connection_lost(now);
    assert!(lost.is_empty());
    assert_eq!(controller.catalog_data().phase, CatalogPhase::Held);
    let held = controller.thread_data().expect("held thread data");
    assert_eq!(held.phase, ThreadPhase::Held);
    assert!(held.has_projection);
    assert_eq!(controller.catalog_data().threads.len(), 1);
    let ready = controller.connection_ready(now);
    assert!(
        ready
            .iter()
            .any(|action| matches!(action, StreamAction::SubscribeCatalog(Some(1))))
    );
    assert!(ready.iter().any(|action| matches!(
        action,
        StreamAction::SubscribeThread {
            cursor: Some(4),
            ..
        }
    )));
}

#[test]
fn b18_e5_e6_r1_3_controller_reports_thread_failure_and_catalog_removal() {
    let now = Instant::now();
    let mut controller = StreamController::new();
    open_live_thread(&mut controller, now);
    let _ = controller.thread_event(
        ThreadStreamEvent::Error(ErrorPayload::new(ErrorTag::InternalError, "boom")),
        now,
    );
    let failed = controller.thread_data().expect("failed thread data");
    assert_eq!(
        failed.failure.map(|failure| failure.cause),
        Some("boom".to_string())
    );
    let removed = CatalogUpdate {
        cursor: 2,
        change: Some(CatalogChange {
            change_type: CATALOG_CHANGE_THREAD_REMOVED.to_string(),
            location: Some(CatalogLocation::Active),
            record: None,
            id: Some("t1".to_string()),
        }),
    };
    let _ = controller.catalog_event(CatalogStreamEvent::Update(removed), now);
    assert!(controller.catalog_data().thread("t1").is_none());
}

#[test]
fn b16_catalog_rows_and_projection_title_are_plain_data() {
    let value = json!({"id": "t9", "project_id": "p9", "title": "Nine"});
    let row = thread_row(&value).expect("thread row");
    assert_eq!(row.thread_id, "t9");
    assert_eq!(row.project_id, "p9");
    assert_eq!(row.title, "Nine");
    assert!(thread_row(&json!({"title": "No id"})).is_none());
    let title = thread_title(Some(&json!({"thread": {"title": "Renamed"}})));
    assert_eq!(title.as_deref(), Some("Renamed"));
}

#[test]
fn thread_tick_with_no_change_keeps_revision_and_shares_content() {
    let now = Instant::now();
    let mut controller = StreamController::new();
    open_live_thread(&mut controller, now);
    let first = controller.thread_data().expect("thread data");
    let revision = controller.thread_revision();
    let copies = controller.thread_copies();
    let content = first.projection.clone().expect("shared projection");
    for step in 1..=20 {
        assert!(
            controller
                .tick(now + Duration::from_millis(step * 50))
                .is_empty()
        );
    }
    assert_eq!(controller.thread_revision(), revision);
    assert_eq!(controller.thread_copies(), copies);
    let after = controller.thread_data().expect("thread data");
    let after_content = after.projection.clone().expect("shared projection");
    assert!(Arc::ptr_eq(&content, &after_content));
    assert_eq!(after, first);
}

#[test]
fn b23_text_part_keeps_the_shared_thread_and_bumps_the_revision() {
    let now = Instant::now();
    let mut controller = StreamController::new();
    open_live_thread(&mut controller, now);
    let _ = controller.thread_event(ThreadStreamEvent::Snapshot(streamed_item_snapshot()), now);
    let before = controller.thread_data().expect("thread data");
    let copies = controller.thread_copies();
    let revision = controller.thread_revision();
    let _ = controller.thread_event(ThreadStreamEvent::Update(appended_text_update()), now);
    let after = controller.thread_data().expect("thread data");
    assert_eq!(controller.thread_copies(), copies);
    assert_ne!(controller.thread_revision(), revision);
    assert!(
        before
            .projection
            .as_ref()
            .zip(after.projection.as_ref())
            .is_some_and(|(left, right)| Arc::ptr_eq(left, right))
    );
    let overrides = after.item_overrides.as_ref().expect("text overrides");
    let overlay = overrides.get("m1").expect("m1 text override");
    assert_eq!(
        overlay
            .get("body")
            .and_then(|body| body.get("text"))
            .and_then(Value::as_str),
        Some("hello")
    );
    let _ = controller.tick(now + Duration::from_millis(50));
    assert_eq!(controller.thread_revision(), after.revision);
    assert_eq!(controller.thread_copies(), copies);
}

fn two_streamed_items_snapshot() -> ThreadSnapshot {
    ThreadSnapshot {
        cursor: 4,
        projection: json!({
            "thread": {"thread_id": "t1", "title": "Alpha"},
            "runs": [{"run_id": "r1", "thread_id": "t1", "ordinal": 1, "status": "running"}],
            "pending_requests": [],
            "items": [
                {
                    "item_id": "m1",
                    "thread_id": "t1",
                    "run_id": "r1",
                    "ordinal": 1,
                    "type": "message",
                    "status": "running",
                    "body": {"role": "assistant", "maker": "agent", "text": "", "created_at": "2026-12-21T16:00:00Z"},
                    "updated_at": "2026-12-21T16:00:00Z"
                },
                {
                    "item_id": "m2",
                    "thread_id": "t1",
                    "run_id": "r1",
                    "ordinal": 2,
                    "type": "message",
                    "status": "running",
                    "body": {"role": "assistant", "maker": "agent", "text": "", "created_at": "2026-12-21T16:00:01Z"},
                    "updated_at": "2026-12-21T16:00:01Z"
                }
            ]
        }),
        older_page_token: None,
        has_older_items: None,
    }
}

fn streamed_text_update(
    target: &str,
    offset: u64,
    chunk: &str,
    cursor: u64,
) -> raktar_wire::ThreadUpdate {
    let stamp = Timestamp::new("2026-12-21T16:00:02Z").expect("timestamp");
    raktar_wire::ThreadUpdate {
        cursor,
        event: None,
        text_chunk: Some(TextChunk {
            target_kind: TextChunkTargetKind::Message,
            target_id: target.to_string(),
            offset,
            chunk: chunk.to_string(),
            recorded_at: stamp,
            is_final: Some(false),
            updated_at: None,
            pair_updated_at: None,
        }),
    }
}

fn override_text<'a>(data: &'a ThreadData, item_id: &str) -> Option<&'a str> {
    data.item_overrides
        .as_ref()?
        .get(item_id)?
        .get("body")?
        .get("text")?
        .as_str()
}

#[test]
fn z4_item_overrides_keep_the_newer_text_of_each_item() {
    let now = Instant::now();
    let mut controller = StreamController::new();
    open_live_thread(&mut controller, now);
    let _ = controller.thread_event(
        ThreadStreamEvent::Snapshot(two_streamed_items_snapshot()),
        now,
    );
    let before = controller.thread_data().expect("thread data");
    let copies = controller.thread_copies();
    let content = before.projection.clone().expect("shared projection");
    let mut first_a = String::new();
    let mut first_b = String::new();
    let steps = [
        ("m1", 0u64, "a", 5u64),
        ("m2", 0, "b", 6),
        ("m1", 1, "a", 7),
        ("m2", 1, "b", 8),
    ];
    for (target, offset, chunk, cursor) in steps {
        let update = streamed_text_update(target, offset, chunk, cursor);
        let _ = controller.thread_event(ThreadStreamEvent::Update(update), now);
        if target == "m1" {
            first_a.push_str(chunk);
        } else {
            first_b.push_str(chunk);
        }
        let after = controller.thread_data().expect("text thread data");
        assert_eq!(override_text(&after, "m1"), Some(first_a.as_str()));
        let expected_b = if first_b.is_empty() {
            None
        } else {
            Some(first_b.as_str())
        };
        assert_eq!(override_text(&after, "m2"), expected_b);
        assert!(
            before
                .projection
                .as_ref()
                .zip(after.projection.as_ref())
                .is_some_and(|(left, right)| Arc::ptr_eq(left, right))
        );
        assert_eq!(controller.thread_copies(), copies);
        assert!(Arc::ptr_eq(
            &content,
            after.projection.as_ref().expect("shared projection")
        ));
    }
}

#[test]
fn thread_update_bumps_revision_and_replaces_shared_content() {
    let now = Instant::now();
    let mut controller = StreamController::new();
    open_live_thread(&mut controller, now);
    let before = controller.thread_data().expect("thread data");
    let before_revision = controller.thread_revision();
    let copies = controller.thread_copies();
    let item = json!({
        "item_id": "m1",
        "thread_id": "t1",
        "ordinal": 1,
        "type": "message",
        "status": "completed",
        "body": {
            "role": "user",
            "maker": "user",
            "text": "hi",
            "created_at": "2026-12-21T16:00:00Z"
        },
        "updated_at": "2026-12-21T16:00:00Z"
    });
    let update = raktar_wire::ThreadUpdate {
        cursor: 5,
        event: Some(json!({
            "type": "activity_item.changed",
            "payload": {"item": item}
        })),
        text_chunk: None,
    };
    let _ = controller.thread_event(ThreadStreamEvent::Update(update), now);
    let after = controller.thread_data().expect("thread data");
    assert_ne!(controller.thread_revision(), before_revision);
    assert_eq!(controller.thread_copies(), copies + 1);
    assert!(
        !before
            .projection
            .as_ref()
            .zip(after.projection.as_ref())
            .is_some_and(|(left, right)| Arc::ptr_eq(left, right))
    );
    let items = after
        .projection
        .as_ref()
        .and_then(|value| value.get("items"))
        .and_then(Value::as_array);
    assert_eq!(items.map(Vec::len), Some(1));
}

#[test]
fn e8_b150_r1_3_catalog_stream_error_keeps_rows_and_retries() {
    let now = Instant::now();
    let mut controller = StreamController::new();
    let _ = controller.start(now);
    let actions = controller.catalog_event(
        CatalogStreamEvent::Failed(ClientError::protocol("bad")),
        now,
    );
    assert!(actions.is_empty());
    assert_eq!(controller.catalog_data().phase, CatalogPhase::Empty);
    let retry = controller.tick(now + STREAM_RETRY_FIRST);
    assert!(
        retry
            .iter()
            .any(|action| matches!(action, StreamAction::SubscribeCatalog(None)))
    );
}

#[test]
fn b18_a8_reopen_after_four_minutes_keeps_content_and_after_six_loads_new() {
    let now = Instant::now();
    let mut controller = StreamController::new();
    let _ = controller.start(now);
    let _ = controller.route_changed(Some("t1".to_string()), now);
    let snapshot = ThreadSnapshot {
        cursor: 4,
        projection: json!({"thread": {"thread_id": "t1", "title": "Alpha"}}),
        older_page_token: None,
        has_older_items: None,
    };
    let _ = controller.thread_event(ThreadStreamEvent::Snapshot(snapshot), now);
    let _ = controller.thread_event(ThreadStreamEvent::Marker, now);
    let _ = controller.route_changed(Some("t2".to_string()), now);
    let four = now + Duration::from_secs(240);
    let _ = controller.tick(four);
    let actions = controller.route_changed(Some("t1".to_string()), four);
    assert!(actions.iter().any(|action| matches!(
        action,
        StreamAction::SubscribeThread {
            thread_id,
            cursor: Some(4),
            stream_text: true
        } if thread_id == "t1"
    )));
    let data = controller.thread_data().expect("cached thread data");
    assert!(data.has_projection);
    assert!(data.projection.is_some());
    let _ = controller.route_changed(Some("t2".to_string()), four);
    let ten = four + Duration::from_secs(360);
    let _ = controller.tick(ten);
    let actions = controller.route_changed(Some("t1".to_string()), ten);
    assert!(actions.iter().any(|action| matches!(
        action,
        StreamAction::SubscribeThread {
            thread_id,
            cursor: None,
            ..
        } if thread_id == "t1"
    )));
    let data = controller.thread_data().expect("fresh thread data");
    assert!(!data.has_projection);
}

#[test]
fn v9_identity_change_drops_closed_thread_views() {
    let now = Instant::now();
    let mut controller = StreamController::new();
    let _ = controller.start(now);
    controller.set_identity(Some("env-a"));
    let _ = controller.route_changed(Some("t1".to_string()), now);
    let snapshot = ThreadSnapshot {
        cursor: 4,
        projection: json!({"thread": {"thread_id": "t1", "title": "Alpha"}}),
        older_page_token: None,
        has_older_items: None,
    };
    let _ = controller.thread_event(ThreadStreamEvent::Snapshot(snapshot), now);
    let _ = controller.thread_event(ThreadStreamEvent::Marker, now);
    let _ = controller.route_changed(Some("t2".to_string()), now);
    controller.set_identity(Some("env-b"));
    let actions = controller.route_changed(Some("t1".to_string()), now + Duration::from_secs(1));
    assert!(actions.iter().any(|action| matches!(
        action,
        StreamAction::SubscribeThread {
            thread_id,
            cursor: None,
            ..
        } if thread_id == "t1"
    )));
}

#[test]
fn k5_thread_removed_only_emits_when_catalog_view_accepts_update() {
    use raktar_wire::{
        CATALOG_CHANGE_THREAD_REMOVED, CatalogChange, CatalogLocation, CatalogSnapshot,
        CatalogUpdate,
    };
    let now = Instant::now();
    let mut controller = StreamController::new();
    let _ = controller.start(now);
    let removed = |cursor: u64, id: &str| {
        CatalogStreamEvent::Update(CatalogUpdate {
            cursor,
            change: Some(CatalogChange {
                change_type: CATALOG_CHANGE_THREAD_REMOVED.to_string(),
                location: Some(CatalogLocation::Active),
                record: None,
                id: Some(id.to_string()),
            }),
        })
    };

    // Ignored while waiting for snapshot (14 B13).
    let _ = controller.catalog_event(removed(5, "t-before-snap"), now);
    assert!(controller.take_deleted_threads().is_empty());

    let _ = controller.catalog_event(
        CatalogStreamEvent::Snapshot(CatalogSnapshot {
            cursor: 10,
            projects: Vec::new(),
            threads: vec![json!({"id": "t-live", "project_id": "p1", "title": "Live"})],
            retired_threads: Vec::new(),
        }),
        now,
    );
    // Ignored for old or equal cursors.
    let _ = controller.catalog_event(removed(9, "t-old"), now);
    let _ = controller.catalog_event(removed(10, "t-same"), now);
    assert!(controller.take_deleted_threads().is_empty());

    // Accepted for strictly newer cursor.
    let _ = controller.catalog_event(removed(11, "t-live"), now);
    assert_eq!(
        controller.take_deleted_threads(),
        vec!["t-live".to_string()]
    );
    assert!(controller.take_deleted_threads().is_empty());
}

#[test]
fn b161_identity_change_drops_thread_cache_catalog_and_retries_while_same_identity_keeps_them() {
    let now = Instant::now();
    let mut controller = StreamController::new();
    controller.set_identity(Some("env-a"));
    open_live_thread(&mut controller, now);
    let data = controller.thread_data().expect("live thread data");
    assert_eq!(data.environment_id.as_deref(), Some("env-a"));
    let rev_before = controller.thread_revision();

    // Same identity and transient None keep all cached views, catalog stamp and cursors (14 B160, B161).
    controller.set_identity(None);
    controller.set_identity(Some("env-a"));
    assert_eq!(controller.thread_revision(), rev_before);
    assert_eq!(controller.catalog_data().phase, CatalogPhase::Live);
    assert!(controller.catalog_stamp().is_some());
    assert!(controller.thread_data().is_some());

    // A pending retry and a deleted thread state must drop on a new identity.
    let _ = controller.thread_event(ThreadStreamEvent::Closed, now);
    let _ = controller.catalog_event(CatalogStreamEvent::Closed, now);
    controller.set_identity(Some("env-b"));
    assert_eq!(controller.identity(), Some("env-b"));
    assert!(controller.thread_data().is_none());
    assert!(controller.catalog_stamp().is_none());
    assert_ne!(controller.thread_revision(), rev_before);
    assert_eq!(controller.catalog_data().phase, CatalogPhase::Empty);
    assert!(controller.catalog_data().threads.is_empty());
    assert!(controller.tick(now + STREAM_RETRY_MAX).is_empty());

    // Connection ready on the new identity starts catalog fresh with no old cursor.
    let actions = controller.connection_ready(now + Duration::from_secs(1));
    assert!(
        actions
            .iter()
            .any(|action| matches!(action, StreamAction::SubscribeCatalog(None)))
    );
    assert!(
        !actions
            .iter()
            .any(|action| matches!(action, StreamAction::SubscribeThread { .. }))
    );
}

#[test]
fn case4_route_changed_while_disconnected_emits_no_subscribe_and_resumes_on_same_identity() {
    let now = Instant::now();
    let mut controller = StreamController::new();
    controller.set_identity(Some("env-a"));
    open_live_thread(&mut controller, now);
    let _ = controller.route_changed(None, now);
    let _ = controller.connection_lost(now);

    let actions = controller.route_changed(Some("t1".to_string()), now);
    assert!(
        !actions
            .iter()
            .any(|action| matches!(action, StreamAction::SubscribeThread { .. }))
    );
    assert!(
        controller
            .tick(now + STREAM_RETRY_MAX)
            .iter()
            .all(|action| !matches!(action, StreamAction::SubscribeThread { .. }))
    );

    let ready = controller.connection_ready(now + Duration::from_secs(1));
    assert!(ready.iter().any(|action| matches!(
        action,
        StreamAction::SubscribeThread {
            thread_id,
            cursor: Some(4),
            ..
        } if thread_id == "t1"
    )));
}

#[test]
fn case4_route_changed_while_disconnected_dropped_on_identity_change() {
    let now = Instant::now();
    let mut controller = StreamController::new();
    controller.set_identity(Some("env-a"));
    open_live_thread(&mut controller, now);
    let _ = controller.route_changed(None, now);
    let _ = controller.connection_lost(now);

    let actions = controller.route_changed(Some("t1".to_string()), now);
    assert!(
        !actions
            .iter()
            .any(|action| matches!(action, StreamAction::SubscribeThread { .. }))
    );
    controller.set_identity(Some("env-b"));

    let ready = controller.connection_ready(now + Duration::from_secs(1));
    assert!(
        ready
            .iter()
            .any(|action| matches!(action, StreamAction::SubscribeCatalog(None)))
    );
    assert!(
        ready
            .iter()
            .all(|action| !matches!(action, StreamAction::SubscribeThread { .. }))
    );
}

#[test]
fn case4_new_disconnected_emits_no_subscribe_on_route_change() {
    let now = Instant::now();
    let mut controller = StreamController::new_disconnected();
    let actions = controller.route_changed(Some("t1".to_string()), now);
    assert!(
        !actions
            .iter()
            .any(|action| matches!(action, StreamAction::SubscribeThread { .. }))
    );
    let ready = controller.connection_ready(now + Duration::from_secs(1));
    assert!(ready.iter().any(|action| matches!(
        action,
        StreamAction::SubscribeThread {
            thread_id,
            cursor: None,
            ..
        } if thread_id == "t1"
    )));
}
