mod common;

use std::fs;
use std::time::Duration;

use common::http::{issue_pass, start_session};
use common::rig::{Rig, TestClock, token_for_seconds};
use common::thread_support::{
    accepted_create, accepted_cursor, create_thread, delete_thread, rename_thread, retire_thread,
    seed_provider,
};
use common::ws::{Handshake, WebSocketClient, WsRead, connect};
use common::{QUIET_WAIT, TempHome, WAIT_TIMEOUT};
use raktar_core::{
    LOCAL_PROVIDER_ID, ProviderCheckResult, THREAD_CREATED_EVENT, THREAD_STATUS_IDLE,
};
use raktar_messages::{Event, ThreadRecord, ToValue, VALUE_VERSION, to_text};
use raktar_server::command_task::{CommandHandle, CommandOutcome, LiveEvent};
use raktar_store::{CommandStatus, CommitRequest, NewEvent, TargetKind};
use raktar_wire::{
    CATALOG_CHANGE_PROJECT_CHANGED, CATALOG_CHANGE_THREAD_CHANGED, CATALOG_CHANGE_THREAD_REMOVED,
    Envelope, EnvelopeKind,
};

const BASE_SECONDS: i64 = 1_798_761_600;
const FRAME_TIMEOUT: Duration = Duration::from_secs(5);
const FIXED_TIME: &str = "2027-01-15T08:00:00Z";
const SUBSCRIPTION_ID: &str = "sub";
const PROJECT_ID: &str = "project-1";
const TARGET_THREAD: &str = "thread-1";
const BLOCKER_THREAD: &str = "blocker-thread";
const BLOCKER_TITLE_BYTES: usize = 4 * 1024 * 1024;
const DEFAULT_MODEL: &str = "default";
const UNRESTRICTED: &str = "unrestricted";
const NORMAL_WORK: &str = "normal_work";

fn open_socket(port: u16, pass: &str) -> WebSocketClient {
    match connect(port, &format!("/v1/socket?pass={pass}")) {
        Handshake::Open(client) => client,
        Handshake::Rejected(response) => panic!("socket rejected: {:?}", response.json()),
    }
}

fn issue_socket_pass(port: u16, startup_token: &str) -> String {
    let response = start_session(port, startup_token);
    assert_eq!(response.status, 200);
    let session = response.json()["payload"]["session_token"]
        .as_str()
        .expect("session token")
        .to_string();
    let response = issue_pass(port, &session);
    assert_eq!(response.status, 200);
    response.json()["payload"]["pass"]
        .as_str()
        .expect("pass")
        .to_string()
}

async fn start_client(home: TempHome) -> (Rig, WebSocketClient) {
    let clock = TestClock::new(BASE_SECONDS);
    let rig = Rig::spawn_in(home, clock).await.ready().await;
    let startup_token = token_for_seconds(BASE_SECONDS);
    let pass = issue_socket_pass(rig.port, &startup_token);
    let client = open_socket(rig.port, &pass);
    (rig, client)
}

fn subscribe_catalog(client: &mut WebSocketClient) {
    client.send_envelope(
        EnvelopeKind::Subscribe,
        Some(SUBSCRIPTION_ID),
        "catalog",
        serde_json::json!({}),
    );
}

fn expect_frame(client: &mut WebSocketClient) -> Envelope {
    match client.recv(FRAME_TIMEOUT) {
        WsRead::Frame(envelope) => envelope,
        WsRead::Closed => panic!("socket closed while waiting for a frame"),
        WsRead::Timeout => panic!("timed out waiting for a frame"),
    }
}

fn expect_snapshot_cursor(client: &mut WebSocketClient) -> u64 {
    let snapshot = expect_frame(client);
    assert_eq!(snapshot.kind, EnvelopeKind::Snapshot);
    assert_eq!(snapshot.id.as_deref(), Some(SUBSCRIPTION_ID));
    assert_eq!(snapshot.name, "catalog");
    snapshot.payload["cursor"]
        .as_u64()
        .expect("snapshot cursor")
}

async fn create_project(rig: &Rig, folder_name: &str) -> i64 {
    let folder = rig.home.path.join(folder_name);
    fs::create_dir_all(&folder).expect("create work folder");
    let root = folder.to_string_lossy().into_owned();
    let reply = tokio::time::timeout(
        WAIT_TIMEOUT,
        rig.system
            .handle()
            .create_project("cmd-project", PROJECT_ID, "Work", &root, false),
    )
    .await
    .expect("project timeout")
    .expect("project result");
    match reply.outcome {
        CommandOutcome::Accepted { cursor, .. } => cursor,
        other => panic!("expected accepted project reply, got {other:?}"),
    }
}

async fn seed_project_and_provider(rig: &Rig) {
    let handle = rig.system.handle();
    seed_provider(
        &handle,
        "cmd-provider",
        ProviderCheckResult::CheckSuccess {
            agent_version: None,
            models: None,
        },
    )
    .await;
    let _ = create_project(rig, "work").await;
}

async fn seed_target_thread(handle: &CommandHandle) -> i64 {
    let reply = create_thread(
        handle,
        "cmd-create",
        Some(TARGET_THREAD),
        PROJECT_ID,
        "First",
    )
    .await;
    let (_, _, cursor) = accepted_create(&reply);
    cursor
}

fn assert_thread_changed(
    frame: &Envelope,
    cursor: i64,
    location: &str,
    title: &str,
    retired: bool,
) {
    assert_eq!(frame.kind, EnvelopeKind::Update);
    assert_eq!(frame.id.as_deref(), Some(SUBSCRIPTION_ID));
    assert_eq!(frame.name, "catalog");
    assert_eq!(
        frame.payload["cursor"],
        u64::try_from(cursor).expect("cursor")
    );
    let change = &frame.payload["change"];
    assert_eq!(change["type"], CATALOG_CHANGE_THREAD_CHANGED);
    assert_eq!(change["location"], location);
    assert_eq!(change["record"]["id"], TARGET_THREAD);
    assert_eq!(change["record"]["title"], title);
    assert_eq!(change["record"]["retired"], retired);
}

fn thread_record(thread_id: &str, title: &str) -> ThreadRecord {
    ThreadRecord {
        thread_id: thread_id.to_string(),
        project_id: PROJECT_ID.to_string(),
        title: title.to_string(),
        status: THREAD_STATUS_IDLE.to_string(),
        provider: LOCAL_PROVIDER_ID.to_string(),
        model: DEFAULT_MODEL.to_string(),
        permission_mode: UNRESTRICTED.to_string(),
        work_style: NORMAL_WORK.to_string(),
        retired: false,
        retired_at: None,
        created_at: FIXED_TIME.to_string(),
        updated_at: FIXED_TIME.to_string(),
        last_visited_at: None,
        deleted_at: None,
    }
}

fn blocker_event(title: &str) -> Event {
    Event {
        event_sequence: 0,
        event_id: "blocker-event".to_string(),
        command_id: None,
        stream: format!("thread:{BLOCKER_THREAD}"),
        stream_position: 1,
        event_type: THREAD_CREATED_EVENT.to_string(),
        occurred_at: FIXED_TIME.to_string(),
        run_id: None,
        turn_step_id: None,
        payload: thread_record(BLOCKER_THREAD, title).to_value(),
    }
}

async fn broadcast_blocker_row(rig: &Rig, sequence: i64) -> i64 {
    let event = blocker_event(&"x".repeat(BLOCKER_TITLE_BYTES));
    let payload = to_text(&event).expect("event text");
    let new_event = NewEvent {
        event_id: event.event_id.clone(),
        stream: event.stream.clone(),
        stream_position: 1,
        event_type: event.event_type.clone(),
        occurred_at: 1,
        run_id: None,
        turn_step_id: None,
        payload,
        schema_version: i64::try_from(VALUE_VERSION).expect("version fits"),
    };
    let request = CommitRequest {
        command_id: "cmd-blocker".to_string(),
        target_kind: TargetKind::Thread,
        target: BLOCKER_THREAD.to_string(),
        target_stream: event.stream.clone(),
        command_name: "seed".to_string(),
        accepted_at: 1,
        status: CommandStatus::Accepted,
        error: None,
        reply_text: None,
        events: vec![new_event],
        read_model_changes: Vec::new(),
        queued_actions: Vec::new(),
    };
    let result = tokio::time::timeout(WAIT_TIMEOUT, rig.system.store_handle().commit(request))
        .await
        .expect("blocker commit timeout")
        .expect("blocker commit");
    assert_eq!(result.outcome_sequence, sequence);
    let mut live_event = event;
    live_event.event_sequence = u64::try_from(sequence).expect("sequence fits");
    assert!(rig.system.handle().broadcast_live_for_test(LiveEvent {
        sequence,
        event: live_event,
    }));
    sequence
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b30_project_created_update_carries_record_and_location() {
    let (rig, mut client) = start_client(TempHome::new("catalog-project")).await;
    subscribe_catalog(&mut client);
    let base = expect_snapshot_cursor(&mut client);
    let cursor = create_project(&rig, "work").await;
    assert_eq!(u64::try_from(cursor).expect("cursor"), base + 1);
    let update = expect_frame(&mut client);
    assert_eq!(update.kind, EnvelopeKind::Update);
    assert_eq!(update.id.as_deref(), Some(SUBSCRIPTION_ID));
    assert_eq!(update.name, "catalog");
    assert_eq!(update.payload["cursor"], base + 1);
    let change = &update.payload["change"];
    assert_eq!(change["type"], CATALOG_CHANGE_PROJECT_CHANGED);
    assert_eq!(change["location"], "active");
    assert!(change.get("id").is_none());
    let root = rig.home.path.join("work").to_string_lossy().into_owned();
    assert_eq!(change["record"]["id"], PROJECT_ID);
    assert_eq!(change["record"]["title"], "Work");
    assert_eq!(change["record"]["workspace_root"], root);
    assert!(change["record"].get("deleted_at").is_none());
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b30_thread_created_and_renamed_updates_carry_active_record() {
    let (rig, mut client) = start_client(TempHome::new("catalog-thread")).await;
    seed_project_and_provider(&rig).await;
    subscribe_catalog(&mut client);
    let base = expect_snapshot_cursor(&mut client);
    let handle = rig.system.handle();
    let created = create_thread(
        &handle,
        "cmd-create",
        Some(TARGET_THREAD),
        PROJECT_ID,
        "First",
    )
    .await;
    let (_, _, create_cursor) = accepted_create(&created);
    assert_eq!(u64::try_from(create_cursor).expect("cursor"), base + 1);
    let created_update = expect_frame(&mut client);
    assert_thread_changed(&created_update, create_cursor, "active", "First", false);
    assert_eq!(
        created_update.payload["change"]["record"]["project_id"],
        PROJECT_ID
    );
    assert!(created_update.payload["change"].get("id").is_none());
    let renamed = rename_thread(&handle, "cmd-rename", TARGET_THREAD, "Second").await;
    let rename_cursor = accepted_cursor(&renamed);
    assert_eq!(rename_cursor, create_cursor + 1);
    let renamed_update = expect_frame(&mut client);
    assert_thread_changed(&renamed_update, rename_cursor, "active", "Second", false);
    assert!(renamed_update.payload["change"].get("id").is_none());
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b30_thread_retired_and_deleted_updates_carry_retired_or_id() {
    let (rig, mut client) = start_client(TempHome::new("catalog-retire")).await;
    seed_project_and_provider(&rig).await;
    let handle = rig.system.handle();
    let create_cursor = seed_target_thread(&handle).await;
    subscribe_catalog(&mut client);
    let base = expect_snapshot_cursor(&mut client);
    assert_eq!(base, u64::try_from(create_cursor).expect("cursor"));
    let retired = retire_thread(&handle, "cmd-retire", TARGET_THREAD).await;
    let retire_cursor = accepted_cursor(&retired);
    let retired_update = expect_frame(&mut client);
    assert_thread_changed(&retired_update, retire_cursor, "retired", "First", true);
    assert!(retired_update.payload["change"].get("id").is_none());
    let deleted = delete_thread(&handle, "cmd-delete", TARGET_THREAD).await;
    let delete_cursor = accepted_cursor(&deleted);
    let deleted_update = expect_frame(&mut client);
    assert_eq!(deleted_update.kind, EnvelopeKind::Update);
    assert_eq!(deleted_update.id.as_deref(), Some(SUBSCRIPTION_ID));
    assert_eq!(deleted_update.name, "catalog");
    assert_eq!(
        deleted_update.payload["cursor"],
        u64::try_from(delete_cursor).expect("cursor")
    );
    let change = &deleted_update.payload["change"];
    assert_eq!(change["type"], CATALOG_CHANGE_THREAD_REMOVED);
    assert_eq!(change["id"], TARGET_THREAD);
    assert_eq!(change["location"], "retired");
    assert!(change.get("record").is_none());
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b210_retired_thread_rename_and_removal_keep_retired_location() {
    let (rig, mut client) = start_client(TempHome::new("catalog-retired-location")).await;
    seed_project_and_provider(&rig).await;
    let handle = rig.system.handle();
    let create_cursor = seed_target_thread(&handle).await;
    subscribe_catalog(&mut client);
    let base = expect_snapshot_cursor(&mut client);
    assert_eq!(base, u64::try_from(create_cursor).expect("cursor"));
    let retired = retire_thread(&handle, "cmd-retire", TARGET_THREAD).await;
    let retired_update = expect_frame(&mut client);
    assert_thread_changed(
        &retired_update,
        accepted_cursor(&retired),
        "retired",
        "First",
        true,
    );
    let renamed = rename_thread(&handle, "cmd-rename", TARGET_THREAD, "Renamed").await;
    let renamed_update = expect_frame(&mut client);
    assert_thread_changed(
        &renamed_update,
        accepted_cursor(&renamed),
        "retired",
        "Renamed",
        true,
    );
    let deleted = delete_thread(&handle, "cmd-delete", TARGET_THREAD).await;
    let deleted_update = expect_frame(&mut client);
    let change = &deleted_update.payload["change"];
    assert_eq!(
        deleted_update.payload["cursor"],
        u64::try_from(accepted_cursor(&deleted)).expect("cursor")
    );
    assert_eq!(change["type"], CATALOG_CHANGE_THREAD_REMOVED);
    assert_eq!(change["id"], TARGET_THREAD);
    assert_eq!(change["location"], "retired");
    assert!(matches!(client.recv(QUIET_WAIT), WsRead::Timeout));
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b7_newer_catalog_row_replaces_older_waiting_row_on_a_slow_reader() {
    let (rig, mut client) = start_client(TempHome::new("catalog-b7")).await;
    seed_project_and_provider(&rig).await;
    let handle = rig.system.handle();
    let create_cursor = seed_target_thread(&handle).await;
    subscribe_catalog(&mut client);
    let base = expect_snapshot_cursor(&mut client);
    assert_eq!(base, u64::try_from(create_cursor).expect("cursor"));
    let blocker_cursor =
        broadcast_blocker_row(&rig, i64::try_from(base).expect("base fits") + 1).await;
    let first = rename_thread(&handle, "cmd-rename-1", TARGET_THREAD, "Second").await;
    let first_cursor = accepted_cursor(&first);
    let second = rename_thread(&handle, "cmd-rename-2", TARGET_THREAD, "Third").await;
    let second_cursor = accepted_cursor(&second);
    assert_eq!(first_cursor, blocker_cursor + 1);
    assert_eq!(second_cursor, blocker_cursor + 2);
    let blocker = expect_frame(&mut client);
    assert_eq!(blocker.kind, EnvelopeKind::Update);
    assert_eq!(
        blocker.payload["cursor"],
        u64::try_from(blocker_cursor).expect("cursor")
    );
    let update = expect_frame(&mut client);
    assert_thread_changed(&update, second_cursor, "active", "Third", false);
    assert!(matches!(client.recv(QUIET_WAIT), WsRead::Timeout));
    rig.shutdown().await;
}
