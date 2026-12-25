mod common;

use std::sync::Arc;
use std::time::Duration;

use common::http::{issue_pass, start_session};
use common::rig::{Rig, TestClock, token_for_seconds};
use common::ws::{Handshake, WebSocketClient, WsRead, connect};
use common::{TempHome, WAIT_TIMEOUT};
use raktar_core::{
    LOCAL_PROVIDER_ID, PROVIDER_RECORD_KIND, ProviderCheckResult, RecordProviderCheck,
    default_model_entry,
};
use raktar_messages::{ProviderRecord, ProviderStatus, SignInStatus, to_text};
use raktar_server::state_home;
use raktar_store::Store;
use raktar_wire::{Envelope, EnvelopeKind};
use serde_json::json;

const BASE_SECONDS: i64 = 1_798_761_600;
const FRAME_TIMEOUT: Duration = WAIT_TIMEOUT;
const SUBSCRIPTION_ID: &str = "env-sub";
const ENVIRONMENT_STREAM: &str = "environment";
const PART_PROVIDER_RECORDS: &str = "provider_records";
const SECOND_PROVIDER_ID: &str = "second-acp";
const FIXED_TIME: &str = "2027-01-01T00:00:00Z";
const UPDATED_TIME: &str = "2027-01-02T00:00:00Z";
const UPDATED_VERSION: &str = "2.0.0";
const SEED_VERSION: &str = "1.0.0";
const UPSERT_ROW: &str = "INSERT INTO read_models (kind, \"key\", record_text) VALUES (?1, ?2, ?3) ON CONFLICT(kind, \"key\") DO UPDATE SET record_text = excluded.record_text";

/// 02 A27 (B157): updating one of two provider records sends both records in the stream update.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a27_b157_provider_record_update_carries_both_records() {
    let home = TempHome::new("task476-a27-both");
    seed_provider_row(&home, LOCAL_PROVIDER_ID, &seeded_record(SEED_VERSION));
    seed_provider_row(&home, SECOND_PROVIDER_ID, &seeded_record(SEED_VERSION));
    let clock = TestClock::new(BASE_SECONDS);
    let rig = Rig::spawn_in(home, Arc::clone(&clock)).await.ready().await;
    let session = session_token(rig.port, &token_for_seconds(BASE_SECONDS));
    let mut client = open_socket(rig.port, &session);
    subscribe_environment(&mut client);

    let snapshot = expect_frame(&mut client);
    let initial = snapshot.payload["provider_records"]
        .as_array()
        .expect("initial provider records");
    assert_eq!(initial.len(), 2);
    assert_eq!(initial[0]["provider_id"], LOCAL_PROVIDER_ID);
    assert_eq!(initial[1]["provider_id"], SECOND_PROVIDER_ID);

    update_local_provider_record(&rig).await;
    let update = expect_frame(&mut client);
    assert_eq!(update.kind, EnvelopeKind::Update);
    assert_eq!(update.name, ENVIRONMENT_STREAM);
    assert_eq!(update.payload["part"], PART_PROVIDER_RECORDS);
    let records = update.payload["value"]
        .as_array()
        .expect("updated provider records");
    assert_eq!(records.len(), 2);
    assert_eq!(records[0]["provider_id"], LOCAL_PROVIDER_ID);
    assert_eq!(records[0]["version"], UPDATED_VERSION);
    assert_eq!(records[0]["checked_at"], UPDATED_TIME);
    assert_eq!(records[1]["provider_id"], SECOND_PROVIDER_ID);
    assert_eq!(records[1]["version"], SEED_VERSION);
    assert_eq!(records[1]["checked_at"], FIXED_TIME);
    rig.shutdown().await;
}

fn seeded_record(version: &str) -> ProviderRecord {
    ProviderRecord {
        status: ProviderStatus::Ready,
        found: true,
        version: Some(version.to_string()),
        sign_in_status: SignInStatus::Unknown,
        message: None,
        checked_at: FIXED_TIME.to_string(),
        models: vec![default_model_entry()],
        permission_modes: Vec::new(),
    }
}

fn seed_provider_row(home: &TempHome, provider_id: &str, record: &ProviderRecord) {
    let db_path = state_home::database_path(&home.path);
    drop(Store::open(&db_path).expect("create schema"));
    let connection = rusqlite::Connection::open(db_path).expect("open raw db");
    let text = to_text(record).expect("encode provider record");
    connection
        .execute(
            UPSERT_ROW,
            rusqlite::params![PROVIDER_RECORD_KIND, provider_id, text],
        )
        .expect("seed provider row");
}

async fn update_local_provider_record(rig: &Rig) {
    let input = RecordProviderCheck {
        command_id: "cmd-a27-update".to_string(),
        event_id: "evt-a27-update".to_string(),
        stream: String::new(),
        occurred_at: UPDATED_TIME.to_string(),
        provider_id: LOCAL_PROVIDER_ID.to_string(),
        checked_at: UPDATED_TIME.to_string(),
        result: ProviderCheckResult::CheckSuccess {
            agent_version: Some(UPDATED_VERSION.to_string()),
            models: None,
        },
    };
    rig.system
        .handle()
        .record_provider_check(input)
        .await
        .expect("record provider check");
}

fn session_token(port: u16, startup_token: &str) -> String {
    let response = start_session(port, startup_token);
    assert_eq!(response.status, 200);
    response.json()["payload"]["session_token"]
        .as_str()
        .expect("session token")
        .to_string()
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

fn subscribe_environment(client: &mut WebSocketClient) {
    client.send_envelope(
        EnvelopeKind::Subscribe,
        Some(SUBSCRIPTION_ID),
        ENVIRONMENT_STREAM,
        json!({}),
    );
}

fn expect_frame(client: &mut WebSocketClient) -> Envelope {
    match client.recv(FRAME_TIMEOUT) {
        WsRead::Frame(envelope) => envelope,
        WsRead::Closed => panic!("socket closed while waiting for frame"),
        WsRead::Timeout => panic!("timed out waiting for frame"),
    }
}
