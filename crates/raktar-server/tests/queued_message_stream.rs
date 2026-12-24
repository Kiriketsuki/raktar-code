//! Real local server stream tests for requeued queued message edit, removal and start.

mod common;
mod provider_worker_support;

use std::path::Path;
use std::time::{Duration, Instant};

use common::TempHome;
use common::catalog::BASE_SECONDS;
use common::http::{issue_pass, send_command, start_session};
use common::rig::{HOST, RIG_SECRET, TestClock, token_for_seconds};
use common::ws::{Handshake, WebSocketClient, WsRead, connect};
use provider_worker_support::{agent_settings, args, fake_agent_path, fast_config};
use raktar_client::{ThreadEvent, ThreadView};
use raktar_core::{
    ACTIVITY_ITEM_CHANGED_EVENT, ATTEMPT_STATUS_CANCELLED, DeliveryChoice, LOCAL_PROVIDER_ID,
    PERMISSION_MODE_UNRESTRICTED, ProviderCheckResult, RecordProviderCheck, RunReply,
    THREAD_STATUS_CANCELLED, THREAD_STATUS_COMPLETED, THREAD_STATUS_IDLE, THREAD_STATUS_QUEUED,
    WORK_STYLE_NORMAL,
};
use raktar_server::command_task::{
    CommandSystem, CreateThreadInput, RunCommandOutcome, SettingsSaveOutcome,
};
use raktar_server::follow_up_task::FollowUpConfig;
use raktar_server::http::{HttpServer, HttpState};
use raktar_server::identity::load_or_create_environment_identity;
use raktar_server::provider_worker::ProviderWorkerHandle;
use raktar_server::runtime::RuntimeState;
use raktar_server::state_home;
use raktar_server::thread_parts::{ThreadProjection, thread_projection};
use raktar_store::Store;
use raktar_wire::{
    EDIT_QUEUED_MESSAGE, Envelope, EnvelopeKind, REMOVE_QUEUED_MESSAGE, SEND_MESSAGE,
    ThreadSnapshot, ThreadUpdate,
};
use serde_json::{Value, json};

const PROJECT_ID: &str = "project-1";
const THREAD_ID: &str = "thread-1";
const MODEL: &str = "default";
const FIXED_TIME: &str = "2027-01-01T00:00:00Z";
const FRAME_TIMEOUT: Duration = common::WAIT_TIMEOUT;
const EDITED_TEXT: &str = "Edited after restart";

struct RestartedServer {
    _home: TempHome,
    system: CommandSystem,
    _workers: Option<ProviderWorkerHandle>,
    server: HttpServer,
    port: u16,
    session: String,
    run_id: String,
}

impl RestartedServer {
    async fn shutdown(mut self) {
        self.server.shutdown().await;
        self.system.shutdown().await;
    }
}

async fn seed_provider_and_thread(
    handle: &raktar_server::command_task::CommandHandle,
    workspace: &Path,
) {
    handle
        .record_provider_check(RecordProviderCheck {
            command_id: "cmd-provider".to_string(),
            event_id: "evt-provider".to_string(),
            stream: String::new(),
            occurred_at: FIXED_TIME.to_string(),
            provider_id: LOCAL_PROVIDER_ID.to_string(),
            checked_at: FIXED_TIME.to_string(),
            result: ProviderCheckResult::CheckSuccess {
                agent_version: None,
                models: None,
            },
        })
        .await
        .expect("provider check");
    let root = workspace.to_string_lossy().into_owned();
    handle
        .create_project("cmd-project", PROJECT_ID, "Project", &root, false)
        .await
        .expect("create project");
    handle
        .create_thread(CreateThreadInput {
            command_id: "cmd-thread",
            thread_id: Some(THREAD_ID),
            project_id: PROJECT_ID,
            title: "Thread",
            provider: LOCAL_PROVIDER_ID,
            model: MODEL,
            permission_mode: PERMISSION_MODE_UNRESTRICTED,
            work_style: WORK_STYLE_NORMAL,
        })
        .await
        .expect("create thread");
}

async fn seed_single_starting_run(home: &Path, save_end_turn_agent: bool) -> String {
    let workspace = home.join("workspace");
    std::fs::create_dir_all(&workspace).expect("create workspace");
    let identity = load_or_create_environment_identity(home).expect("identity");
    let store = Store::open(state_home::database_path(home)).expect("open store");
    let mut system = CommandSystem::start(store, identity).expect("start system");
    let handle = system.handle();
    seed_provider_and_thread(&handle, &workspace).await;
    if save_end_turn_agent {
        let settings = agent_settings(&fake_agent_path(), &args(&["--turn-script", "end-turn"]));
        let saved = handle
            .save_local_agent_settings("cmd-agent", settings)
            .await
            .expect("save local agent settings");
        assert!(matches!(saved, SettingsSaveOutcome::Saved(_)));
    }
    let sent = handle
        .send_message(
            "cmd-send-1",
            THREAD_ID,
            "message-1",
            "Only queued run",
            DeliveryChoice::Automatic,
        )
        .await
        .expect("send message");
    let run_id = match sent.outcome {
        RunCommandOutcome::Accepted {
            reply: RunReply::MessageSent { run_id, .. },
            ..
        } => run_id,
        other => panic!("expected MessageSent, got {other:?}"),
    };
    system.shutdown().await;
    run_id
}

async fn start_restarted_server(name: &str, with_workers: bool) -> RestartedServer {
    let home = TempHome::new(name);
    let run_id = seed_single_starting_run(&home.path, with_workers).await;
    let clock = TestClock::new(BASE_SECONDS);
    let identity = load_or_create_environment_identity(&home.path).expect("identity");
    let store = Store::open(state_home::database_path(&home.path)).expect("reopen store");
    let (system, workers) = if with_workers {
        let mut system =
            CommandSystem::start_with_follow_up(store, identity.clone(), FollowUpConfig::default())
                .expect("restart system with follow up");
        let workers = system.start_provider_workers(fast_config());
        (system, Some(workers))
    } else {
        let system = CommandSystem::start(store, identity.clone()).expect("restart system");
        (system, None)
    };
    let state = HttpState::new(
        home.path.clone(),
        identity,
        RuntimeState::new(RIG_SECRET.to_string()),
        clock,
    );
    state.mark_ready(system.handle());
    let listener = tokio::net::TcpListener::bind((HOST, 0))
        .await
        .expect("bind listener");
    let port = listener.local_addr().expect("local addr").port();
    let server = HttpServer::spawn(listener, state);
    let session =
        start_session(port, &token_for_seconds(BASE_SECONDS)).json()["payload"]["session_token"]
            .as_str()
            .expect("session token")
            .to_string();
    RestartedServer {
        _home: home,
        system,
        _workers: workers,
        server,
        port,
        session,
        run_id,
    }
}

async fn start_restarted_requeued_server(name: &str) -> RestartedServer {
    start_restarted_server(name, false).await
}

async fn run_blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    tokio::task::spawn_blocking(work)
        .await
        .expect("blocking task")
}

fn open_socket(port: u16, session: &str) -> WebSocketClient {
    let response = issue_pass(port, session);
    assert_eq!(response.status, 200);
    let pass = response.json()["payload"]["pass"]
        .as_str()
        .expect("pass")
        .to_string();
    match connect(port, &format!("/v1/socket?pass={pass}")) {
        Handshake::Open(client) => client,
        Handshake::Rejected(response) => panic!("socket rejected: {:?}", response.json()),
    }
}

fn expect_frame(client: &mut WebSocketClient) -> Envelope {
    match client.recv(FRAME_TIMEOUT) {
        WsRead::Frame(envelope) => envelope,
        WsRead::Closed => panic!("socket closed while waiting for frame"),
        WsRead::Timeout => panic!("timed out waiting for frame"),
    }
}

fn subscribe_live(port: u16, session: &str) -> (WebSocketClient, ThreadSnapshot) {
    let mut client = open_socket(port, session);
    client.send_envelope(
        EnvelopeKind::Subscribe,
        Some("sub-live"),
        "thread",
        json!({"thread_id": THREAD_ID, "wait_for_marker": true}),
    );
    let snapshot_frame = expect_frame(&mut client);
    assert_eq!(snapshot_frame.kind, EnvelopeKind::Snapshot);
    let snapshot: ThreadSnapshot =
        serde_json::from_value(snapshot_frame.payload).expect("thread snapshot");
    let marker_frame = expect_frame(&mut client);
    assert_eq!(marker_frame.kind, EnvelopeKind::Marker);
    (client, snapshot)
}

fn read_updates_until(
    mut client: WebSocketClient,
    target_cursor: u64,
) -> (WebSocketClient, Vec<ThreadUpdate>) {
    let mut updates = Vec::new();
    loop {
        let frame = expect_frame(&mut client);
        assert_eq!(frame.kind, EnvelopeKind::Update);
        let update: ThreadUpdate = serde_json::from_value(frame.payload).expect("thread update");
        let reached = update.cursor >= target_cursor;
        updates.push(update);
        if reached {
            return (client, updates);
        }
    }
}

fn read_replay_updates(port: u16, session: &str, cursor: u64) -> Vec<ThreadUpdate> {
    let mut client = open_socket(port, session);
    client.send_envelope(
        EnvelopeKind::Subscribe,
        Some("sub-replay"),
        "thread",
        json!({"thread_id": THREAD_ID, "cursor": cursor, "wait_for_marker": true}),
    );
    let mut updates = Vec::new();
    loop {
        let frame = expect_frame(&mut client);
        match frame.kind {
            EnvelopeKind::Update => {
                let update: ThreadUpdate =
                    serde_json::from_value(frame.payload).expect("replayed thread update");
                updates.push(update);
            }
            EnvelopeKind::Marker => return updates,
            other => panic!("unexpected replay frame kind: {other:?}"),
        }
    }
}

fn init_view(snapshot: ThreadSnapshot) -> ThreadView {
    let now = Instant::now();
    let (view, _) = ThreadView::new().apply(ThreadEvent::ViewOpened, now);
    let (view, _) = view.apply(ThreadEvent::Snapshot(snapshot), now);
    let (view, _) = view.apply(ThreadEvent::Marker, now);
    view
}

fn apply_updates_checking_no_item_events(
    mut view: ThreadView,
    updates: Vec<ThreadUpdate>,
) -> ThreadView {
    let now = Instant::now();
    for update in updates {
        let event_type = update
            .event
            .as_ref()
            .and_then(|event| event.get("type"))
            .and_then(Value::as_str);
        assert_ne!(
            event_type,
            Some(ACTIVITY_ITEM_CHANGED_EVENT),
            "hidden run must not emit activity_item.changed on thread stream"
        );
        let (next, _) = view.apply(ThreadEvent::Update(update), now);
        view = next;
    }
    view
}

fn reply_cursor(port: u16, session: &str, cmd_id: &str, name: &str, payload: Value) -> u64 {
    let response = send_command(port, session, cmd_id, name, payload);
    assert_eq!(
        response.status,
        200,
        "unexpected body: {}",
        String::from_utf8_lossy(&response.body)
    );
    let cursor = response.json()["payload"]["cursor"]
        .as_i64()
        .expect("reply cursor");
    u64::try_from(cursor).expect("positive cursor")
}

async fn fresh_snapshot_json(system: &CommandSystem) -> Value {
    let store = system.store_handle();
    let projection: ThreadProjection = thread_projection(&store, THREAD_ID)
        .await
        .expect("projection result")
        .expect("projection present");
    serde_json::to_value(&projection).expect("projection json")
}

fn assert_view_matches_snapshot(view: &ThreadView, fresh: &Value, expected_status: &str) {
    let live = view.projection().expect("live projection");
    assert_eq!(live["items"], json!([]));
    assert_eq!(fresh["items"], json!([]));
    assert_eq!(live["thread"]["status"], expected_status);
    assert_eq!(fresh["thread"]["status"], expected_status);
    assert_eq!(live["runs"], fresh["runs"]);
    assert_eq!(live["position"], fresh["position"]);
}

async fn assert_edit_then_remove_stream(
    rig: &RestartedServer,
    client: WebSocketClient,
    view: ThreadView,
) -> Value {
    let edit_cursor = reply_cursor(
        rig.port,
        &rig.session,
        "cmd-edit-requeued",
        EDIT_QUEUED_MESSAGE,
        json!({"thread_id": THREAD_ID, "run_id": &rig.run_id, "text": EDITED_TEXT}),
    );
    let (client, edit_updates) =
        run_blocking(move || read_updates_until(client, edit_cursor)).await;
    let view = apply_updates_checking_no_item_events(view, edit_updates);
    let after_edit = fresh_snapshot_json(&rig.system).await;
    assert_eq!(
        view.projection().expect("projection")["runs"][0]["queued_message"]["text"],
        EDITED_TEXT
    );
    assert_view_matches_snapshot(&view, &after_edit, THREAD_STATUS_IDLE);

    let remove_cursor = reply_cursor(
        rig.port,
        &rig.session,
        "cmd-remove-requeued",
        REMOVE_QUEUED_MESSAGE,
        json!({"thread_id": THREAD_ID, "run_id": &rig.run_id}),
    );
    let (_client, remove_updates) =
        run_blocking(move || read_updates_until(client, remove_cursor)).await;
    let view = apply_updates_checking_no_item_events(view, remove_updates);
    let after_remove = fresh_snapshot_json(&rig.system).await;
    assert!(
        view.projection().expect("projection")["runs"][0]
            .get("on_hold")
            .is_none()
    );
    assert_view_matches_snapshot(&view, &after_remove, THREAD_STATUS_CANCELLED);
    after_remove
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b118_b32_a7_live_and_replayed_stream_hide_requeued_edit_and_match_snapshot() {
    let rig = start_restarted_requeued_server("queued-stream-f1").await;
    let port = rig.port;
    let session = rig.session.clone();
    let (client, initial_snapshot) = run_blocking(move || subscribe_live(port, &session)).await;
    let initial_cursor = initial_snapshot.cursor;
    assert_eq!(initial_snapshot.projection["items"], json!([]));
    assert_eq!(
        initial_snapshot.projection["runs"][0]["status"],
        THREAD_STATUS_QUEUED
    );
    assert_eq!(initial_snapshot.projection["runs"][0]["on_hold"], true);

    let view = init_view(initial_snapshot.clone());
    let after_remove = assert_edit_then_remove_stream(&rig, client, view).await;

    let replay_session = rig.session.clone();
    let replayed =
        run_blocking(move || read_replay_updates(port, &replay_session, initial_cursor)).await;
    assert!(!replayed.is_empty());
    let replay_view = apply_updates_checking_no_item_events(init_view(initial_snapshot), replayed);
    assert_view_matches_snapshot(&replay_view, &after_remove, THREAD_STATUS_CANCELLED);
    rig.shutdown().await;
}

fn apply_updates(mut view: ThreadView, updates: Vec<ThreadUpdate>) -> ThreadView {
    let now = Instant::now();
    for update in updates {
        let (next, _) = view.apply(ThreadEvent::Update(update), now);
        view = next;
    }
    view
}

async fn wait_both_runs_completed(system: &CommandSystem) -> Value {
    let deadline = tokio::time::Instant::now() + FRAME_TIMEOUT;
    loop {
        let fresh = fresh_snapshot_json(system).await;
        let done = fresh["runs"].as_array().is_some_and(|runs| {
            runs.len() == 2
                && runs
                    .iter()
                    .all(|run| run["status"] == THREAD_STATUS_COMPLETED)
        });
        if done {
            return fresh;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for requeued run to start and complete"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

fn assert_started_view_shows_edited_message(view: &ThreadView, fresh: &Value, run_id: &str) {
    let live = view.projection().expect("live projection");
    assert_eq!(live["thread"]["status"], THREAD_STATUS_COMPLETED);
    assert_eq!(fresh["thread"]["status"], THREAD_STATUS_COMPLETED);
    assert_eq!(live["runs"], fresh["runs"]);
    assert_eq!(live["items"], fresh["items"]);
    assert_eq!(live["position"], fresh["position"]);
    let edited_item = live["items"]
        .as_array()
        .expect("items array")
        .iter()
        .find(|item| item["item_id"] == "message-1" && item["run_id"] == run_id)
        .expect("edited user message item");
    assert_eq!(edited_item["body"]["text"], EDITED_TEXT);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b118_a7_live_and_replayed_stream_show_edited_requeued_run_after_start() {
    let rig = start_restarted_server("queued-stream-start", true).await;
    let port = rig.port;
    let session = rig.session.clone();
    let (client, initial_snapshot) = run_blocking(move || subscribe_live(port, &session)).await;
    let initial_cursor = initial_snapshot.cursor;
    assert_eq!(initial_snapshot.projection["items"], json!([]));

    let edit_cursor = reply_cursor(
        rig.port,
        &rig.session,
        "cmd-edit-requeued",
        EDIT_QUEUED_MESSAGE,
        json!({"thread_id": THREAD_ID, "run_id": &rig.run_id, "text": EDITED_TEXT}),
    );
    let (client, edit_updates) =
        run_blocking(move || read_updates_until(client, edit_cursor)).await;
    let view =
        apply_updates_checking_no_item_events(init_view(initial_snapshot.clone()), edit_updates);
    assert_eq!(view.projection().expect("projection")["items"], json!([]));

    reply_cursor(
        rig.port,
        &rig.session,
        "cmd-send-release",
        SEND_MESSAGE,
        json!({
            "thread_id": THREAD_ID,
            "message_id": "message-2",
            "text": "Release hold",
            "delivery": "automatic",
        }),
    );
    let final_fresh = wait_both_runs_completed(&rig.system).await;
    let final_cursor = final_fresh["position"].as_u64().expect("final cursor");
    let (_client, start_updates) =
        run_blocking(move || read_updates_until(client, final_cursor)).await;
    let view = apply_updates(view, start_updates);
    assert_started_view_shows_edited_message(&view, &final_fresh, &rig.run_id);

    let replay_session = rig.session.clone();
    let replayed =
        run_blocking(move || read_replay_updates(port, &replay_session, initial_cursor)).await;
    let replay_view = apply_updates(init_view(initial_snapshot), replayed);
    assert_started_view_shows_edited_message(&replay_view, &final_fresh, &rig.run_id);
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a7_b32_e5_remove_only_queued_run_sets_thread_status_cancelled() {
    let rig = start_restarted_requeued_server("queued-e5").await;
    reply_cursor(
        rig.port,
        &rig.session,
        "cmd-remove-only",
        REMOVE_QUEUED_MESSAGE,
        json!({"thread_id": THREAD_ID, "run_id": &rig.run_id}),
    );
    let store = rig.system.store_handle();
    let projection = thread_projection(&store, THREAD_ID)
        .await
        .expect("projection result")
        .expect("projection present");
    let cancelled = projection
        .runs
        .iter()
        .find(|run| run.run_id == rig.run_id)
        .expect("cancelled run");
    assert_eq!(cancelled.status, THREAD_STATUS_CANCELLED);
    assert!(!cancelled.on_hold);
    assert!(cancelled.completed_at.is_some());
    assert!(cancelled.queued_message.is_none());
    let attempt = projection
        .attempts
        .iter()
        .find(|attempt| attempt.run_id == rig.run_id)
        .expect("cancelled attempt");
    assert_eq!(attempt.status, ATTEMPT_STATUS_CANCELLED);
    assert!(attempt.completed_at.is_some());
    assert_eq!(projection.thread.status, THREAD_STATUS_CANCELLED);
    assert!(projection.items.is_empty());
    rig.shutdown().await;
}
