mod common;

use std::time::Instant;

use common::TempHome;
use common::catalog::{
    PROJECT_ID, SUBSCRIPTION_ID, attach_catalog_socket, commit_seed, create_thread_with_cursor,
    expect_frame, expect_quiet, seed_event, seed_ready_project, snapshot_from_payload,
    subscribe_catalog, test_clock,
};
use common::rig::Rig;
use common::thread_support::{accepted_cursor, rename_thread, retire_thread};
use common::ws::WebSocketClient;
use raktar_client::{CatalogAction, CatalogEvent, CatalogPhase, CatalogView};
use raktar_core::{
    LOCAL_PROVIDER_ID, PERMISSION_MODE_UNRESTRICTED, PROJECT_RECORD_KIND, THREAD_RECORD_KIND,
    THREAD_STATUS_IDLE, WORK_STYLE_NORMAL,
};
use raktar_messages::{ProjectRecord, ThreadRecord, to_text};
use raktar_store::ReadModelChange;
use raktar_wire::{
    CATALOG_CHANGE_THREAD_CHANGED, CATALOG_REPLAY_MAX_EVENTS, CatalogSnapshot, CatalogUpdate,
    Envelope, EnvelopeKind, MAX_SOCKET_FRAME_BYTES, SnapshotJoin, SnapshotJoiner, encode_socket,
    snapshot_part_from_payload,
};
use serde_json::{Value as JsonValue, json};

const ACTIVE_THREAD: &str = "thread-active";
const RETIRED_THREAD: &str = "thread-retired";
const FIXED_TIME: &str = "2027-01-01T00:00:00Z";
const A41_ROW_COUNT: usize = 50;
const A41_TITLE_BYTES: usize = 100 * 1024;
const RETIRED_SEED_COUNT: usize = 27;
const RETIRED_SNAPSHOT_LIMIT: usize = 25;

async fn start_rig_and_client(home: TempHome) -> (Rig, WebSocketClient) {
    let clock = test_clock();
    let rig = Rig::spawn_in(home, clock).await.ready().await;
    let client = attach_catalog_socket(&rig);
    (rig, client)
}

async fn seed_project_and_threads(rig: &Rig) -> (String, i64) {
    seed_ready_project(rig, PROJECT_ID, "Work").await;
    let handle = rig.system.handle();
    create_thread_with_cursor(&handle, "cmd-active", ACTIVE_THREAD, PROJECT_ID, "Active").await;
    create_thread_with_cursor(
        &handle,
        "cmd-retired",
        RETIRED_THREAD,
        PROJECT_ID,
        "Retired",
    )
    .await;
    let retired = retire_thread(&handle, "cmd-retire", RETIRED_THREAD).await;
    let root = rig
        .home
        .path
        .join(PROJECT_ID)
        .to_string_lossy()
        .into_owned();
    (root, accepted_cursor(&retired))
}

fn assert_snapshot_rows(snapshot: &CatalogSnapshot, root: &str) {
    assert_eq!(snapshot.projects.len(), 1);
    let project = &snapshot.projects[0];
    assert_eq!(project["id"], PROJECT_ID);
    assert_eq!(project["title"], "Work");
    assert_eq!(project["workspace_root"], root);
    assert!(project["created_at"].is_string());
    assert!(project.get("deleted_at").is_none());
    assert_eq!(snapshot.threads.len(), 1);
    let thread = &snapshot.threads[0];
    assert_eq!(thread["id"], ACTIVE_THREAD);
    assert_eq!(thread["title"], "Active");
    assert_eq!(thread["retired"], false);
    assert_eq!(snapshot.retired_threads.len(), 1);
    let retired = &snapshot.retired_threads[0];
    assert_eq!(retired["id"], RETIRED_THREAD);
    assert_eq!(retired["title"], "Retired");
    assert_eq!(retired["retired"], true);
    assert!(retired["retired_at"].is_string());
}

fn assert_rename_row_update(frame: &Envelope, rename_cursor: i64, snapshot_row: &JsonValue) {
    assert_eq!(frame.kind, EnvelopeKind::Update);
    assert_eq!(frame.id.as_deref(), Some(SUBSCRIPTION_ID));
    assert_eq!(frame.name, "catalog");
    assert_eq!(
        frame.payload["cursor"],
        u64::try_from(rename_cursor).expect("cursor")
    );
    let change = &frame.payload["change"];
    assert_eq!(change["type"], CATALOG_CHANGE_THREAD_CHANGED);
    assert_eq!(change["location"], "active");
    assert_eq!(change["record"]["id"], ACTIVE_THREAD);
    assert_eq!(change["record"]["title"], "Renamed");
    assert_eq!(change["record"]["retired"], false);
    let mut snapshot_keys: Vec<&String> = snapshot_row
        .as_object()
        .expect("snapshot row")
        .keys()
        .collect();
    let mut update_keys: Vec<&String> = change["record"]
        .as_object()
        .expect("update record")
        .keys()
        .collect();
    snapshot_keys.sort();
    update_keys.sort();
    assert_eq!(snapshot_keys, update_keys);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b30_b192_snapshot_holds_project_active_and_retired_threads_then_rename_updates_row() {
    let (rig, mut client) = start_rig_and_client(TempHome::new("catalog-snapshot-e2e")).await;
    let (root, retire_cursor) = seed_project_and_threads(&rig).await;
    subscribe_catalog(&mut client, SUBSCRIPTION_ID, json!({}));
    let snapshot_frame = expect_frame(&mut client);
    assert_eq!(snapshot_frame.kind, EnvelopeKind::Snapshot);
    let snapshot = snapshot_from_payload(&snapshot_frame.payload);
    assert_eq!(
        snapshot.cursor,
        u64::try_from(retire_cursor).expect("cursor")
    );
    assert_snapshot_rows(&snapshot, &root);
    let renamed = rename_thread(&rig.system.handle(), "cmd-rename", ACTIVE_THREAD, "Renamed").await;
    let rename_cursor = accepted_cursor(&renamed);
    let update_frame = expect_frame(&mut client);
    assert_rename_row_update(&update_frame, rename_cursor, &snapshot.threads[0]);
    expect_quiet(&mut client);
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b33_b192_snapshot_after_replay_gap_holds_rows_and_cursor() {
    let (rig, mut client) = start_rig_and_client(TempHome::new("catalog-snapshot-gap")).await;
    seed_ready_project(&rig, PROJECT_ID, "Work").await;
    let handle = rig.system.handle();
    create_thread_with_cursor(&handle, "cmd-active", ACTIVE_THREAD, PROJECT_ID, "Active").await;
    let events: Vec<_> = (0..=CATALOG_REPLAY_MAX_EVENTS)
        .map(|index| seed_event(&format!("seed-event-{index}")))
        .collect();
    let latest = commit_seed(&rig, "cmd-gap", events, Vec::new()).await;
    subscribe_catalog(&mut client, SUBSCRIPTION_ID, json!({"cursor": 0}));
    let frame = expect_frame(&mut client);
    assert_eq!(frame.kind, EnvelopeKind::Snapshot);
    let snapshot = snapshot_from_payload(&frame.payload);
    assert_eq!(snapshot.cursor, u64::try_from(latest).expect("cursor"));
    assert_eq!(snapshot.projects.len(), 1);
    assert_eq!(snapshot.projects[0]["id"], PROJECT_ID);
    assert_eq!(snapshot.threads.len(), 1);
    assert_eq!(snapshot.threads[0]["id"], ACTIVE_THREAD);
    expect_quiet(&mut client);
    rig.shutdown().await;
}

fn base_thread_record(thread_id: &str, title: &str) -> ThreadRecord {
    ThreadRecord {
        thread_id: thread_id.to_string(),
        project_id: PROJECT_ID.to_string(),
        title: title.to_string(),
        status: THREAD_STATUS_IDLE.to_string(),
        provider: LOCAL_PROVIDER_ID.to_string(),
        model: "default".to_string(),
        permission_mode: PERMISSION_MODE_UNRESTRICTED.to_string(),
        work_style: WORK_STYLE_NORMAL.to_string(),
        retired: false,
        retired_at: None,
        created_at: FIXED_TIME.to_string(),
        updated_at: FIXED_TIME.to_string(),
        last_visited_at: None,
        deleted_at: None,
    }
}

fn seed_project_change(index: usize, title: &str) -> ReadModelChange {
    let project_id = format!("project-{index:02}");
    let record = ProjectRecord {
        project_id: project_id.clone(),
        title: title.to_string(),
        workspace_root: "/work".to_string(),
        created_at: FIXED_TIME.to_string(),
        updated_at: FIXED_TIME.to_string(),
        deleted_at: None,
    };
    ReadModelChange::Put {
        kind: PROJECT_RECORD_KIND.to_string(),
        key: project_id,
        record_text: to_text(&record).expect("project text"),
        thread_id: None,
        place: None,
    }
}

fn seed_thread_change(index: usize, title: &str) -> ReadModelChange {
    let thread_id = format!("thread-{index:02}");
    let record = base_thread_record(&thread_id, title);
    ReadModelChange::Put {
        kind: THREAD_RECORD_KIND.to_string(),
        key: thread_id,
        record_text: to_text(&record).expect("thread text"),
        thread_id: None,
        place: None,
    }
}

fn read_snapshot_parts(client: &mut WebSocketClient) -> (Vec<Envelope>, Envelope) {
    let mut parts = Vec::new();
    loop {
        let frame = expect_frame(client);
        match frame.kind {
            EnvelopeKind::Snapshot => parts.push(frame),
            EnvelopeKind::Marker => return (parts, frame),
            other => panic!("unexpected frame: {other:?}"),
        }
    }
}

fn join_snapshot(parts: &[Envelope]) -> CatalogSnapshot {
    let mut joiner = SnapshotJoiner::new();
    let mut joined = None;
    for frame in parts {
        let part = snapshot_part_from_payload(&frame.payload)
            .expect("part payload")
            .expect("split part");
        match joiner.accept(part).expect("accept part") {
            SnapshotJoin::Pending => {}
            SnapshotJoin::Complete(payload) => {
                joined = Some(serde_json::from_value(payload).expect("joined snapshot"));
            }
        }
    }
    joined.expect("joined snapshot")
}

fn assert_a41_titles(
    snapshot: &CatalogSnapshot,
    latest: i64,
    project_title: &str,
    thread_title: &str,
) {
    assert_eq!(snapshot.cursor, u64::try_from(latest).expect("cursor"));
    assert_eq!(snapshot.projects.len(), A41_ROW_COUNT);
    assert_eq!(snapshot.threads.len(), A41_ROW_COUNT);
    assert!(
        snapshot
            .projects
            .iter()
            .all(|row| row["title"].as_str() == Some(project_title))
    );
    assert!(
        snapshot
            .threads
            .iter()
            .all(|row| row["title"].as_str() == Some(thread_title))
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a41_b192_catalog_snapshot_with_real_rows_splits_and_keeps_full_titles() {
    let (rig, mut client) = start_rig_and_client(TempHome::new("catalog-snapshot-a41")).await;
    let project_title = format!("project-title-{}", "p".repeat(A41_TITLE_BYTES));
    let thread_title = format!("thread-title-{}", "t".repeat(A41_TITLE_BYTES));
    let mut changes: Vec<ReadModelChange> = (0..A41_ROW_COUNT)
        .map(|index| seed_project_change(index, &project_title))
        .collect();
    changes.extend((0..A41_ROW_COUNT).map(|index| seed_thread_change(index, &thread_title)));
    let latest = commit_seed(&rig, "cmd-a41", vec![seed_event("seed-a41")], changes).await;
    subscribe_catalog(
        &mut client,
        SUBSCRIPTION_ID,
        json!({"wait_for_marker": true}),
    );
    let (parts, marker) = read_snapshot_parts(&mut client);
    assert!(parts.len() >= 2);
    for part in &parts {
        assert_eq!(part.kind, EnvelopeKind::Snapshot);
        assert!(encode_socket(part).expect("part fits").len() <= MAX_SOCKET_FRAME_BYTES);
    }
    assert_a41_titles(
        &join_snapshot(&parts),
        latest,
        &project_title,
        &thread_title,
    );
    assert_eq!(marker.kind, EnvelopeKind::Marker);
    assert_eq!(marker.payload, json!({}));
    expect_quiet(&mut client);
    rig.shutdown().await;
}

fn seed_retired_changes() -> Vec<ReadModelChange> {
    let mut changes: Vec<ReadModelChange> = (0..RETIRED_SEED_COUNT)
        .map(|index| {
            let retired_at = format!("2027-01-01T00:00:{index:02}Z");
            let mut record = base_thread_record(&format!("thread-retired-{index:02}"), "Retired");
            record.retired = true;
            record.retired_at = Some(retired_at);
            ReadModelChange::Put {
                kind: THREAD_RECORD_KIND.to_string(),
                key: record.thread_id.clone(),
                record_text: to_text(&record).expect("thread text"),
                thread_id: None,
                place: None,
            }
        })
        .collect();
    let mut deleted = base_thread_record("thread-deleted", "Deleted");
    deleted.retired = true;
    deleted.retired_at = Some("2027-12-31T00:00:00Z".to_string());
    deleted.deleted_at = Some("2028-01-01T00:00:00Z".to_string());
    changes.push(ReadModelChange::Put {
        kind: THREAD_RECORD_KIND.to_string(),
        key: deleted.thread_id.clone(),
        record_text: to_text(&deleted).expect("thread text"),
        thread_id: None,
        place: None,
    });
    changes
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a46_b30_b209_retired_threads_holds_the_25_newest_by_retired_time() {
    let (rig, mut client) = start_rig_and_client(TempHome::new("catalog-snapshot-retired")).await;
    let changes = seed_retired_changes();
    commit_seed(
        &rig,
        "cmd-retired",
        vec![seed_event("seed-retired")],
        changes,
    )
    .await;
    subscribe_catalog(&mut client, SUBSCRIPTION_ID, json!({}));
    let frame = expect_frame(&mut client);
    assert_eq!(frame.kind, EnvelopeKind::Snapshot);
    let snapshot = snapshot_from_payload(&frame.payload);
    assert_eq!(snapshot.retired_threads.len(), RETIRED_SNAPSHOT_LIMIT);
    let ids: Vec<&str> = snapshot
        .retired_threads
        .iter()
        .filter_map(|row| row["id"].as_str())
        .collect();
    assert_eq!(ids[0], "thread-retired-26");
    assert_eq!(ids[24], "thread-retired-02");
    assert!(!ids.contains(&"thread-deleted"));
    assert!(!ids.contains(&"thread-retired-01"));
    assert!(!ids.contains(&"thread-retired-00"));
    assert!(snapshot.threads.is_empty());
    expect_quiet(&mut client);
    rig.shutdown().await;
}

fn view_after_snapshot(snapshot: CatalogSnapshot, t0: Instant) -> CatalogView {
    let (view, action) = CatalogView::new().apply(CatalogEvent::ViewOpened, t0);
    assert_eq!(action, CatalogAction::Open(None));
    let (view, action) = view.apply(
        CatalogEvent::Snapshot {
            snapshot,
            server_version: "test".to_string(),
            migration_head: Some(1),
        },
        t0,
    );
    assert_eq!(action, CatalogAction::None);
    let (view, action) = view.apply(CatalogEvent::Marker(None), t0);
    assert_eq!(action, CatalogAction::None);
    view
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b192_client_catalog_view_reads_snapshot_rows_and_renames_same_row() {
    let (rig, mut client) = start_rig_and_client(TempHome::new("catalog-snapshot-view")).await;
    let (root, _) = seed_project_and_threads(&rig).await;
    subscribe_catalog(
        &mut client,
        SUBSCRIPTION_ID,
        json!({"wait_for_marker": true}),
    );
    let snapshot = snapshot_from_payload(&expect_frame(&mut client).payload);
    let marker = expect_frame(&mut client);
    assert_eq!(marker.kind, EnvelopeKind::Marker);
    let t0 = Instant::now();
    let view = view_after_snapshot(snapshot, t0);
    assert_eq!(view.phase(), CatalogPhase::Live);
    assert_eq!(view.projects().len(), 1);
    assert_eq!(view.projects()[0]["id"], PROJECT_ID);
    assert_eq!(view.projects()[0]["workspace_root"], root);
    assert_eq!(view.threads().len(), 1);
    assert_eq!(view.threads()[0]["id"], ACTIVE_THREAD);
    assert_eq!(view.retired_threads().len(), 1);
    assert_eq!(view.retired_threads()[0]["id"], RETIRED_THREAD);
    let renamed = rename_thread(&rig.system.handle(), "cmd-rename", ACTIVE_THREAD, "Renamed").await;
    let rename_cursor = accepted_cursor(&renamed);
    let update = serde_json::from_value::<CatalogUpdate>(expect_frame(&mut client).payload)
        .expect("catalog update");
    let (view, _) = view.apply(CatalogEvent::Update(update), t0);
    assert_eq!(view.threads().len(), 1);
    assert_eq!(view.threads()[0]["id"], ACTIVE_THREAD);
    assert_eq!(view.threads()[0]["title"], "Renamed");
    assert_eq!(
        view.cursor(),
        Some(u64::try_from(rename_cursor).expect("cursor"))
    );
    assert_eq!(view.retired_threads().len(), 1);
    expect_quiet(&mut client);
    rig.shutdown().await;
}
