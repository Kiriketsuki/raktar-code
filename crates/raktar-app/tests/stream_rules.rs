use std::sync::Arc;
use std::time::{Duration, Instant};

use raktar_app::route_view::{CatalogData, ProjectRow, RouteView, ThreadRow};
use raktar_app::stream_controller::{
    STREAM_RETRY_FIRST, STREAM_RETRY_MAX, StreamAction, StreamController,
};
use raktar_client::{CatalogPhase, CatalogStreamEvent, ProfileStamp, ThreadStreamEvent};
use raktar_wire::{
    CATALOG_CHANGE_THREAD_CHANGED, CatalogChange, CatalogLocation, CatalogSnapshot, CatalogUpdate,
    ErrorPayload, ErrorTag, ThreadSnapshot,
};
use serde_json::json;

const TEST_SERVER_VERSION: &str = "1.2.3";
const TEST_MIGRATION_HEAD: Option<i64> = Some(4);

fn test_profile() -> ProfileStamp {
    ProfileStamp {
        server_version: TEST_SERVER_VERSION.to_string(),
        migration_head: TEST_MIGRATION_HEAD,
    }
}

fn catalog_snapshot(cursor: u64) -> CatalogSnapshot {
    CatalogSnapshot {
        cursor,
        projects: vec![json!({"id": "p1", "title": "Work"})],
        threads: vec![json!({"id": "t1", "project_id": "p1", "title": "Alpha"})],
        retired_threads: Vec::new(),
    }
}

fn thread_snapshot() -> ThreadSnapshot {
    ThreadSnapshot {
        cursor: 7,
        projection: json!({"thread": {"thread_id": "t1", "title": "Alpha"}}),
        older_page_token: None,
        has_older_items: None,
    }
}

fn window_full() -> ErrorPayload {
    ErrorPayload::new(
        ErrorTag::InternalError,
        "the subscription output window is full",
    )
}

#[test]
fn e8_b150_r1_3_catalog_stream_error_stays_and_retries_with_capped_waits() {
    let mut controller = StreamController::new();
    let mut now = Instant::now();
    let _ = controller.start(now);
    controller.set_profile(Some(test_profile()));
    let _ = controller.catalog_event(CatalogStreamEvent::Snapshot(catalog_snapshot(1)), now);
    let _ = controller.catalog_event(CatalogStreamEvent::Marker(None), now);
    let waits = [250, 500, 1000, 2000, 4000, 8000, 16000, 30000, 30000];
    for millis in waits {
        let actions = controller.catalog_event(CatalogStreamEvent::Error(window_full()), now);
        assert!(actions.is_empty());
        assert_eq!(controller.catalog_data().phase, CatalogPhase::Held);
        assert_eq!(controller.catalog_data().threads.len(), 1);
        let wait = Duration::from_millis(millis);
        let before = wait.saturating_sub(Duration::from_millis(1));
        assert!(controller.tick(now + before).is_empty());
        let retry = controller.tick(now + wait);
        assert!(
            retry
                .iter()
                .any(|action| matches!(action, StreamAction::SubscribeCatalog(Some(1))))
        );
        now += wait;
    }
    assert_eq!(waits.last().copied(), Some(30_000));
    assert_eq!(STREAM_RETRY_MAX, Duration::from_secs(30));
}

#[test]
fn e8_r1_3_catalog_stream_item_resets_the_retry_wait() {
    let now = Instant::now();
    let mut controller = StreamController::new();
    let _ = controller.start(now);
    controller.set_profile(Some(test_profile()));
    let _ = controller.catalog_event(CatalogStreamEvent::Snapshot(catalog_snapshot(1)), now);
    let _ = controller.catalog_event(CatalogStreamEvent::Marker(None), now);
    let _ = controller.catalog_event(CatalogStreamEvent::Error(window_full()), now);
    let later = now + STREAM_RETRY_FIRST;
    let _ = controller.tick(later);
    let _ = controller.catalog_event(CatalogStreamEvent::Snapshot(catalog_snapshot(2)), later);
    let _ = controller.catalog_event(CatalogStreamEvent::Error(window_full()), later);
    let before = STREAM_RETRY_FIRST.saturating_sub(Duration::from_millis(1));
    assert!(controller.tick(later + before).is_empty());
    let retry = controller.tick(later + STREAM_RETRY_FIRST);
    assert!(
        retry
            .iter()
            .any(|action| matches!(action, StreamAction::SubscribeCatalog(Some(2))))
    );
}

#[test]
fn e9_r1_3_thread_failure_retries_and_authorization_does_not() {
    let now = Instant::now();
    let mut controller = StreamController::new();
    let _ = controller.start(now);
    let _ = controller.route_changed(Some("t1".to_string()), now);
    let _ = controller.thread_event(ThreadStreamEvent::Snapshot(thread_snapshot()), now);
    let _ = controller.thread_event(ThreadStreamEvent::Marker, now);
    let boom = ErrorPayload::new(ErrorTag::InternalError, "boom");
    let actions = controller.thread_event(ThreadStreamEvent::Error(boom), now);
    assert!(actions.is_empty());
    let data = controller.thread_data().expect("thread data");
    assert_eq!(
        data.failure.as_ref().map(|item| item.cause.as_str()),
        Some("boom")
    );
    assert!(data.has_projection);
    assert!(
        controller
            .tick(now + STREAM_RETRY_FIRST.saturating_sub(Duration::from_millis(1)))
            .is_empty()
    );
    let retry = controller.tick(now + STREAM_RETRY_FIRST);
    assert!(retry.iter().any(|action| matches!(
        action,
        StreamAction::SubscribeThread {
            cursor: Some(7),
            ..
        }
    )));
    let later = now + STREAM_RETRY_FIRST;
    let denied = ErrorPayload::new(ErrorTag::ScopeDenied, "no scope");
    let _ = controller.thread_event(ThreadStreamEvent::Error(denied), later);
    assert!(controller.tick(later + Duration::from_secs(90)).is_empty());
}

#[test]
fn e13_r1_2_unknown_thread_answer_is_absence_not_failure_or_retry() {
    let now = Instant::now();
    let mut controller = StreamController::new();
    let _ = controller.start(now);
    let _ = controller.route_changed(Some("t1".to_string()), now);
    let mut details = serde_json::Map::new();
    details.insert("reason".to_string(), json!("unknown-thread"));
    let payload = ErrorPayload::new(ErrorTag::NotFound, "thread not found").with_details(details);
    let actions = controller.thread_event(ThreadStreamEvent::Error(payload), now);
    assert!(actions.is_empty());
    let data = controller.thread_data().expect("thread data");
    assert!(data.absent);
    assert!(data.failure.is_none());
    assert!(!data.has_projection);
    assert!(controller.tick(now + Duration::from_secs(60)).is_empty());
}

#[test]
fn o7_catalog_revision_changes_only_on_catalog_work() {
    let now = Instant::now();
    let mut controller = StreamController::new();
    let initial = controller.catalog_revision();
    let _ = controller.start(now);
    let started = controller.catalog_revision();
    assert_ne!(started, initial);
    let _ = controller.route_changed(Some("t1".to_string()), now);
    let _ = controller.thread_event(ThreadStreamEvent::Snapshot(thread_snapshot()), now);
    let _ = controller.thread_event(ThreadStreamEvent::Marker, now);
    assert_eq!(controller.catalog_revision(), started);
    let _ = controller.catalog_event(CatalogStreamEvent::Snapshot(catalog_snapshot(1)), now);
    assert_ne!(controller.catalog_revision(), started);
}

#[test]
fn o6_r1_3_closed_streams_end_without_error_and_retry() {
    let now = Instant::now();
    let mut controller = StreamController::new();
    let _ = controller.start(now);
    controller.set_profile(Some(test_profile()));
    let _ = controller.route_changed(Some("t1".to_string()), now);
    let _ = controller.catalog_event(CatalogStreamEvent::Snapshot(catalog_snapshot(1)), now);
    let _ = controller.catalog_event(CatalogStreamEvent::Marker(None), now);
    let _ = controller.thread_event(ThreadStreamEvent::Snapshot(thread_snapshot()), now);
    let _ = controller.thread_event(ThreadStreamEvent::Marker, now);
    assert!(
        controller
            .catalog_event(CatalogStreamEvent::Closed, now)
            .is_empty()
    );
    assert!(
        controller
            .thread_event(ThreadStreamEvent::Closed, now)
            .is_empty()
    );
    let catalog = controller.catalog_data();
    assert_eq!(catalog.threads.len(), 1);
    assert_eq!(catalog.phase, CatalogPhase::Held);
    let thread = controller.thread_data().expect("thread data");
    assert_eq!(thread.phase, raktar_client::ThreadPhase::Held);
    assert!(thread.has_projection);
    let retry = controller.tick(now + STREAM_RETRY_FIRST);
    assert!(
        retry
            .iter()
            .any(|action| matches!(action, StreamAction::SubscribeCatalog(Some(1))))
    );
    assert!(retry.iter().any(|action| matches!(
        action,
        StreamAction::SubscribeThread {
            cursor: Some(7),
            ..
        }
    )));
}

fn add_thread_update(cursor: u64) -> CatalogUpdate {
    CatalogUpdate {
        cursor,
        change: Some(CatalogChange {
            change_type: CATALOG_CHANGE_THREAD_CHANGED.to_string(),
            location: Some(CatalogLocation::Active),
            record: Some(json!({"id": "t1", "project_id": "p1", "title": "Alpha"})),
            id: None,
        }),
    }
}

#[test]
fn q2_r1_2_absent_thread_subscribes_again_when_catalog_lists_it_once() {
    let now = Instant::now();
    let mut controller = StreamController::new();
    let _ = controller.start(now);
    let _ = controller.route_changed(Some("t1".to_string()), now);
    let without_t1 = CatalogSnapshot {
        cursor: 1,
        projects: vec![json!({"id": "p1", "title": "Work"})],
        threads: Vec::new(),
        retired_threads: Vec::new(),
    };
    let _ = controller.catalog_event(CatalogStreamEvent::Snapshot(without_t1), now);
    let _ = controller.catalog_event(CatalogStreamEvent::Marker(None), now);
    let mut details = serde_json::Map::new();
    details.insert("reason".to_string(), json!("unknown-thread"));
    let unknown = ErrorPayload::new(ErrorTag::NotFound, "thread not found").with_details(details);
    let actions = controller.thread_event(ThreadStreamEvent::Error(unknown), now);
    assert!(actions.is_empty());
    assert!(controller.thread_data().expect("thread").absent);
    let actions = controller.catalog_event(CatalogStreamEvent::Update(add_thread_update(2)), now);
    assert_eq!(
        actions
            .iter()
            .filter(|action| matches!(
                action,
                StreamAction::SubscribeThread { thread_id, .. } if thread_id == "t1"
            ))
            .count(),
        1
    );
    assert!(!controller.thread_data().expect("thread").absent);
}

#[test]
fn q2_r1_2_the_same_catalog_update_twice_adds_no_second_subscription() {
    let now = Instant::now();
    let mut controller = StreamController::new();
    let _ = controller.start(now);
    let _ = controller.route_changed(Some("t1".to_string()), now);
    let without_t1 = CatalogSnapshot {
        cursor: 1,
        projects: vec![json!({"id": "p1", "title": "Work"})],
        threads: Vec::new(),
        retired_threads: Vec::new(),
    };
    let _ = controller.catalog_event(CatalogStreamEvent::Snapshot(without_t1), now);
    let _ = controller.catalog_event(CatalogStreamEvent::Marker(None), now);
    let mut details = serde_json::Map::new();
    details.insert("reason".to_string(), json!("unknown-thread"));
    let unknown = ErrorPayload::new(ErrorTag::NotFound, "thread not found").with_details(details);
    let _ = controller.thread_event(ThreadStreamEvent::Error(unknown), now);
    let first = controller.catalog_event(CatalogStreamEvent::Update(add_thread_update(2)), now);
    assert!(
        first
            .iter()
            .any(|action| matches!(action, StreamAction::SubscribeThread { .. }))
    );
    let second = controller.catalog_event(CatalogStreamEvent::Update(add_thread_update(3)), now);
    assert!(second.is_empty());
}

#[test]
fn r1_10_catalog_rows_share_one_allocation_between_readers() {
    let data = CatalogData {
        phase: CatalogPhase::Live,
        projects: vec![ProjectRow {
            project_id: "p1".to_string(),
            title: "Work".to_string(),
            workspace_root: String::new(),
            updated_at: "2027-01-01T00:00:00Z".parse().ok(),
        }]
        .into(),
        threads: vec![ThreadRow {
            thread_id: "t1".to_string(),
            project_id: "p1".to_string(),
            title: "Alpha".to_string(),
            retired: false,
            created_at: "2027-01-01T00:00:00Z".parse().ok(),
            last_person_message_at: None,
            ..Default::default()
        }]
        .into(),
    };
    let copy = data.clone();
    assert!(Arc::ptr_eq(&data.projects, &copy.projects));
    assert!(Arc::ptr_eq(&data.threads, &copy.threads));
    let view = RouteView::new().apply_catalog(data.clone());
    assert!(Arc::ptr_eq(&data.threads, &view.catalog().threads));
}
