mod common;

use common::TempHome;
use common::catalog::{
    PROJECT_ID, attach_catalog_socket, create_thread_with_cursor, expect_frame, expect_quiet,
    seed_ready_project, snapshot_from_payload, subscribe_catalog, test_clock,
};
use common::rig::Rig;
use common::thread_support::{accepted_cursor, rename_thread};
use common::ws::WebSocketClient;
use raktar_server::test_gates::{CatalogPausePoint, arm_catalog_pause};
use raktar_wire::{CATALOG_CHANGE_THREAD_CHANGED, EnvelopeKind};
use serde_json::json;

const ACTIVE_THREAD: &str = "thread-active";

async fn rig_with_active_thread(home: TempHome) -> (Rig, WebSocketClient) {
    let clock = test_clock();
    let rig = Rig::spawn_in(home, clock).await.ready().await;
    seed_ready_project(&rig, PROJECT_ID, "Work").await;
    create_thread_with_cursor(
        &rig.system.handle(),
        "cmd-active",
        ACTIVE_THREAD,
        PROJECT_ID,
        "First",
    )
    .await;
    let client = attach_catalog_socket(&rig);
    (rig, client)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b30_change_during_subscribe_before_read_is_only_in_the_snapshot() {
    let (rig, mut client) = rig_with_active_thread(TempHome::new("catalog-race-before")).await;
    let mut pause = arm_catalog_pause(CatalogPausePoint::BeforeRead, "race-before").await;
    subscribe_catalog(&mut client, "race-before", json!({}));
    let entered = tokio::time::timeout(common::WAIT_TIMEOUT, pause.wait_entered())
        .await
        .expect("pause entered");
    assert!(entered);
    let renamed = rename_thread(&rig.system.handle(), "cmd-rename", ACTIVE_THREAD, "Renamed").await;
    let rename_cursor = accepted_cursor(&renamed);
    pause.release();
    let frame = expect_frame(&mut client);
    assert_eq!(frame.kind, EnvelopeKind::Snapshot);
    let snapshot = snapshot_from_payload(&frame.payload);
    assert_eq!(
        snapshot.cursor,
        u64::try_from(rename_cursor).expect("cursor")
    );
    assert_eq!(snapshot.threads[0]["title"], "Renamed");
    expect_quiet(&mut client);
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b30_change_during_subscribe_after_read_is_only_in_the_update() {
    let (rig, mut client) = rig_with_active_thread(TempHome::new("catalog-race-after")).await;
    let mut pause = arm_catalog_pause(CatalogPausePoint::AfterRead, "race-after").await;
    subscribe_catalog(&mut client, "race-after", json!({}));
    let entered = tokio::time::timeout(common::WAIT_TIMEOUT, pause.wait_entered())
        .await
        .expect("pause entered");
    assert!(entered);
    let renamed = rename_thread(&rig.system.handle(), "cmd-rename", ACTIVE_THREAD, "Renamed").await;
    let rename_cursor = accepted_cursor(&renamed);
    pause.release();
    let snapshot_frame = expect_frame(&mut client);
    assert_eq!(snapshot_frame.kind, EnvelopeKind::Snapshot);
    let snapshot = snapshot_from_payload(&snapshot_frame.payload);
    assert_eq!(snapshot.threads[0]["title"], "First");
    assert!(snapshot.cursor < u64::try_from(rename_cursor).expect("cursor"));
    let update_frame = expect_frame(&mut client);
    assert_eq!(update_frame.kind, EnvelopeKind::Update);
    assert_eq!(
        update_frame.payload["cursor"],
        u64::try_from(rename_cursor).expect("cursor")
    );
    assert_eq!(
        update_frame.payload["change"]["type"],
        CATALOG_CHANGE_THREAD_CHANGED
    );
    assert_eq!(update_frame.payload["change"]["record"]["title"], "Renamed");
    expect_quiet(&mut client);
    rig.shutdown().await;
}
