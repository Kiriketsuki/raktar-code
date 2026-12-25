mod common;

use common::TempHome;
use common::catalog::{
    BASE_SECONDS, PROJECT_ID, SUBSCRIPTION_ID, create_project, create_thread_with_cursor,
    expect_frame, open_socket, seed_ready_project, subscribe_catalog,
};
use common::http::{issue_pass, start_session};
use common::rig::{Rig, TestClock, token_for_seconds};
use common::thread_support::rename_thread;
use common::ws::WebSocketClient;
use raktar_wire::{CATALOG_CHANGE_THREAD_CHANGED, EnvelopeKind};
use serde_json::json;

const THREAD_ID: &str = "thread-1";
const THREAD_SUB_ID: &str = "thread-sub";
const SECOND_PROJECT_ID: &str = "project-2";

fn start_session_token(rig: &Rig) -> String {
    let response = start_session(rig.port, &token_for_seconds(BASE_SECONDS));
    assert_eq!(response.status, 200);
    response.json()["payload"]["session_token"]
        .as_str()
        .expect("session token")
        .to_string()
}

fn attach_socket_for_session(rig: &Rig, session: &str) -> WebSocketClient {
    let response = issue_pass(rig.port, session);
    assert_eq!(response.status, 200);
    let pass = response.json()["payload"]["pass"]
        .as_str()
        .expect("pass")
        .to_string();
    open_socket(rig.port, &pass)
}

fn subscribe_thread(client: &mut WebSocketClient, thread_id: &str) {
    client.send_envelope(
        EnvelopeKind::Subscribe,
        Some(THREAD_SUB_ID),
        "thread",
        json!({"thread_id": thread_id}),
    );
    let snapshot = expect_frame(client);
    assert_eq!(snapshot.kind, EnvelopeKind::Snapshot);
    assert_eq!(snapshot.name, "thread");
}

fn open_catalog_subscription(rig: &Rig, session: &str) -> WebSocketClient {
    let mut client = attach_socket_for_session(rig, session);
    subscribe_catalog(&mut client, SUBSCRIPTION_ID, json!({}));
    let snapshot = expect_frame(&mut client);
    assert_eq!(snapshot.kind, EnvelopeKind::Snapshot);
    assert_eq!(snapshot.name, "catalog");
    client
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn task_515_socket_without_catalog_subscription_skips_store_row_reads() {
    let rig = Rig::spawn_in(
        TempHome::new("catalog-live-row-cost"),
        TestClock::new(BASE_SECONDS),
    )
    .await
    .ready()
    .await;
    seed_ready_project(&rig, PROJECT_ID, "Work").await;
    let handle = rig.system.handle();
    create_thread_with_cursor(&handle, "cmd-thread", THREAD_ID, PROJECT_ID, "First").await;

    let session = start_session_token(&rig);
    let mut thread_socket = attach_socket_for_session(&rig, &session);
    subscribe_thread(&mut thread_socket, THREAD_ID);

    let store = rig.system.store_handle();
    store.reset_thread_row_read_count();
    create_project(&rig, "cmd-project-2", SECOND_PROJECT_ID, "Second").await;
    rename_thread(&handle, "cmd-rename-1", THREAD_ID, "Second").await;
    let thread_update = expect_frame(&mut thread_socket);
    assert_eq!(thread_update.kind, EnvelopeKind::Update);
    assert_eq!(thread_update.name, "thread");
    assert_eq!(store.row_snapshot_read_count(), 0);

    let mut catalog_socket = open_catalog_subscription(&rig, &session);
    store.reset_thread_row_read_count();
    rename_thread(&handle, "cmd-rename-2", THREAD_ID, "Third").await;
    let thread_update = expect_frame(&mut thread_socket);
    assert_eq!(thread_update.kind, EnvelopeKind::Update);
    assert_eq!(thread_update.name, "thread");
    let catalog_update = expect_frame(&mut catalog_socket);
    assert_eq!(catalog_update.kind, EnvelopeKind::Update);
    assert_eq!(catalog_update.name, "catalog");
    assert_eq!(
        catalog_update.payload["change"]["type"],
        CATALOG_CHANGE_THREAD_CHANGED
    );
    assert_eq!(catalog_update.payload["change"]["record"]["title"], "Third");
    assert_eq!(store.row_snapshot_read_count(), 1);

    rig.shutdown().await;
}
