mod common;
mod provider_worker_support;
mod turn_support;

use std::time::Duration;

use common::catalog::{BASE_SECONDS, PROJECT_ID, SUBSCRIPTION_ID, subscribe_catalog};
use common::http::{issue_pass, start_session};
use common::rig::{RIG_SECRET, TestClock, token_for_seconds};
use common::ws::{Handshake, WebSocketClient, WsRead, connect};
use provider_worker_support::{
    WorkerRig, agent_settings, args, fake_agent_path, fast_config, save_agent, start_rig, stop_rig,
};
use raktar_core::DeliveryChoice;
use raktar_server::http::{HttpServer, HttpState};
use raktar_server::identity::load_or_create_environment_identity;
use raktar_server::runtime::RuntimeState;
use raktar_wire::{Envelope, EnvelopeKind};
use serde_json::{Value as JsonValue, json};

const THREAD_ID: &str = "thread-1";
const FRAME_TIMEOUT: Duration = Duration::from_secs(10);

struct AgentCatalogRig {
    worker: WorkerRig,
    server: HttpServer,
    port: u16,
}

struct TurnFrames {
    statuses: Vec<String>,
    row_count: usize,
    cursor_only: usize,
    snapshot_after: bool,
}

fn open_socket(port: u16) -> WebSocketClient {
    let token = token_for_seconds(BASE_SECONDS);
    let response = start_session(port, &token);
    assert_eq!(response.status, 200);
    let session = response.json()["payload"]["session_token"]
        .as_str()
        .expect("session token")
        .to_string();
    let response = issue_pass(port, &session);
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

fn recv_frame(client: &mut WebSocketClient) -> Envelope {
    match client.recv(FRAME_TIMEOUT) {
        WsRead::Frame(frame) => frame,
        WsRead::Closed => panic!("socket closed while waiting for a frame"),
        WsRead::Timeout => panic!("timed out waiting for a catalog frame"),
    }
}

fn subscribe_snapshot(client: &mut WebSocketClient) -> JsonValue {
    subscribe_catalog(client, SUBSCRIPTION_ID, json!({}));
    let frame = recv_frame(client);
    assert_eq!(frame.kind, EnvelopeKind::Snapshot);
    assert_eq!(frame.name, "catalog");
    frame.payload
}

async fn start_agent_catalog_rig(name: &str) -> AgentCatalogRig {
    let worker = start_rig(name, fast_config()).await;
    let identity = load_or_create_environment_identity(&worker.home.path).expect("identity");
    let state = HttpState::new(
        worker.home.path.clone(),
        identity,
        RuntimeState::new(RIG_SECRET.to_string()),
        TestClock::new(BASE_SECONDS),
    );
    state.mark_ready(worker.system.handle());
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("bind listener");
    let port = listener.local_addr().expect("local addr").port();
    let server = HttpServer::spawn(listener, state);
    AgentCatalogRig {
        worker,
        server,
        port,
    }
}

async fn shutdown_agent_rig(mut rig: AgentCatalogRig) {
    rig.server.shutdown().await;
    stop_rig(rig.worker).await;
}

fn collect_turn_frames(client: &mut WebSocketClient, cursor: u64) -> TurnFrames {
    let mut outcome = TurnFrames {
        statuses: Vec::new(),
        row_count: 0,
        cursor_only: 0,
        snapshot_after: false,
    };
    let mut last_cursor = cursor;
    loop {
        let frame = recv_frame(client);
        if frame.kind == EnvelopeKind::Snapshot {
            outcome.snapshot_after = true;
            continue;
        }
        assert_eq!(frame.kind, EnvelopeKind::Update);
        let next_cursor = frame.payload["cursor"].as_u64().expect("cursor");
        assert!(next_cursor > last_cursor, "cursor must grow");
        last_cursor = next_cursor;
        let Some(change) = frame.payload.get("change") else {
            outcome.cursor_only += 1;
            continue;
        };
        if change["record"]["id"] != THREAD_ID {
            continue;
        }
        outcome.row_count += 1;
        let status = change["record"]["presented_run"]["status"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        outcome.statuses.push(status.clone());
        if status == "completed" {
            return outcome;
        }
    }
}

async fn fake_turn_frames(name: &str) -> TurnFrames {
    let rig = start_agent_catalog_rig(name).await;
    let binary = fake_agent_path();
    save_agent(
        &rig.worker,
        "cmd-agent",
        agent_settings(&binary, &args(&["--turn-script", "full"])),
    )
    .await;
    turn_support::seed_ready(&rig.worker, PROJECT_ID, THREAD_ID).await;
    let mut client = open_socket(rig.port);
    let snapshot = subscribe_snapshot(&mut client);
    let cursor = snapshot["cursor"].as_u64().expect("cursor");
    let handle = rig.worker.system.handle();
    let _ = turn_support::send_run_id(
        &handle,
        "cmd-send",
        THREAD_ID,
        "message-1",
        "Run one turn",
        DeliveryChoice::Automatic,
    )
    .await;
    let frames = collect_turn_frames(&mut client, cursor);
    shutdown_agent_rig(rig).await;
    frames
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b30_b35_fake_agent_turn_sends_starting_running_and_completed_rows() {
    let frames = fake_turn_frames("catalog-turn-rows").await;
    assert!(!frames.snapshot_after);
    assert_eq!(frames.statuses, vec!["starting", "running", "completed"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b30_long_answer_sends_rows_only_for_run_changes() {
    let frames = fake_turn_frames("catalog-long-answer").await;
    assert_eq!(frames.row_count, 3);
    assert!(frames.cursor_only > 0);
    assert_eq!(frames.statuses, vec!["starting", "running", "completed"]);
}
