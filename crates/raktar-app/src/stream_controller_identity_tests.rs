//! Identity-change and disconnect tests for the stream controller.

use super::super::*;
use super::open_live_thread;
use raktar_client::CatalogPhase;
use raktar_wire::{
    CATALOG_CHANGE_THREAD_REMOVED, CatalogChange, CatalogLocation, CatalogSnapshot, CatalogUpdate,
    ThreadSnapshot,
};
use serde_json::json;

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

    // Same identity and transient None keep cached views, catalog stamp, and cursors.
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
