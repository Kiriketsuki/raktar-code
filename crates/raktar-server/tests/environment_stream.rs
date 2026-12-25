mod common;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use common::http::{issue_pass, request, send_command, start_session};
use common::rig::{Rig, TestClock, token_for_seconds};
use common::ws::{Handshake, WebSocketClient, WsRead, connect};
use common::{QUIET_WAIT, TempHome, read_identity};
use raktar_core::{
    DISPLAY_NAME_KEY, DISPLAY_NAME_LIMIT, ENVIRONMENT_SETTING_KIND, LOCAL_PROVIDER_ID,
    PROVIDER_NOT_CONFIGURED_MESSAGE, PROVIDER_RECORD_SAVED_EVENT, ProviderCheckResult,
    RecordProviderCheck, StartupReportRecord,
};
use raktar_messages::{Event, LocalAgentEnvironmentVariable, LocalAgentSettings, Value};
use raktar_server::command_task::{LiveEvent, SettingsSaveOutcome};
use raktar_server::machine_name::{MachineNameLookup, MachinePlatform, QueryOutcome, WslInfo};
use raktar_server::profile::{
    build_environment_profile_with_display_name, install_machine_name_override,
};
use raktar_server::state_home;
use raktar_store::Store;
use raktar_wire::{
    Envelope, EnvelopeKind, KEYBOARD_BINDING_SAVE, SERVER_SETTINGS_RESET, SERVER_SETTINGS_SAVE,
    SETTINGS_FILE_REJECTED,
};
use serde_json::{Value as JsonValue, json};

const BASE_SECONDS: i64 = 1_798_761_600;
const FRAME_TIMEOUT: Duration = common::WAIT_TIMEOUT;
const SUBSCRIPTION_ID: &str = "env-sub";
const THREAD_ACTION: &str = "new_thread";
const OTHER_CHORD: &str = "primary+m";
const OLD_CHORD: &str = "primary+n";
const THREAD_CONDITION: &str = "terminal_not_focused";
const BAD_DISPLAY_NAME: &str = "SECRET-BAD-DISPLAY-NAME";

fn session_token(port: u16) -> String {
    let response = start_session(port, &token_for_seconds(BASE_SECONDS));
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

fn expect_frame(client: &mut WebSocketClient) -> Envelope {
    match client.recv(FRAME_TIMEOUT) {
        WsRead::Frame(envelope) => envelope,
        WsRead::Closed => panic!("socket closed while waiting for a frame"),
        WsRead::Timeout => panic!("timed out waiting for a frame"),
    }
}

fn expect_timeout(client: &mut WebSocketClient) {
    match client.recv(QUIET_WAIT) {
        WsRead::Timeout => {}
        WsRead::Frame(envelope) => panic!("unexpected frame: {envelope:?}"),
        WsRead::Closed => panic!("socket closed while expecting quiet"),
    }
}

fn subscribe_environment(client: &mut WebSocketClient, payload: JsonValue) {
    client.send_envelope(
        EnvelopeKind::Subscribe,
        Some(SUBSCRIPTION_ID),
        "environment",
        payload,
    );
}

fn expect_snapshot(client: &mut WebSocketClient) -> JsonValue {
    let snapshot = expect_frame(client);
    assert_eq!(snapshot.kind, EnvelopeKind::Snapshot);
    assert_eq!(snapshot.name, "environment");
    assert_eq!(snapshot.id.as_deref(), Some(SUBSCRIPTION_ID));
    assert!(snapshot.payload.get("cursor").is_none());
    snapshot.payload
}

fn expect_update(client: &mut WebSocketClient) -> (String, JsonValue) {
    let update = expect_frame(client);
    assert_eq!(update.kind, EnvelopeKind::Update);
    assert_eq!(update.name, "environment");
    assert_eq!(update.id.as_deref(), Some(SUBSCRIPTION_ID));
    assert!(update.payload.get("cursor").is_none());
    let part = update.payload["part"]
        .as_str()
        .expect("update part")
        .to_string();
    (part, update.payload["value"].clone())
}

async fn spawn_rig(name: &str) -> Rig {
    let clock = TestClock::new(BASE_SECONDS);
    Rig::spawn(name, Arc::clone(&clock)).await.ready().await
}

fn rule(action: &str, chord: &str) -> JsonValue {
    json!({"action": action, "chord": chord, "condition": THREAD_CONDITION})
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a26_b148_b150_b151_b152_b153_b166_environment_snapshot_has_all_parts_and_no_marker() {
    let rig = spawn_rig("environment-snapshot").await;
    let session = session_token(rig.port);
    let mut client = open_socket(rig.port, &session);
    subscribe_environment(&mut client, json!({"wait_for_marker": true}));
    let payload = expect_snapshot(&mut client);
    let profile =
        build_environment_profile_with_display_name(&rig.home.path, None).expect("profile");
    assert_eq!(
        payload["environment_profile"],
        serde_json::to_value(&profile).expect("profile value")
    );
    assert_eq!(
        payload["environment_profile"]["environment_identity"],
        read_identity(&rig.home.path)
    );
    assert_eq!(payload["server_settings"], json!({"display_name": ""}));
    assert_eq!(payload["keyboard_bindings"]["problems"], json!([]));
    assert_eq!(
        payload["keyboard_bindings"]["effective"]
            .as_array()
            .expect("effective bindings")
            .len(),
        6
    );
    assert_eq!(payload["provider_records"], json!([]));
    assert_eq!(payload["local_agent_settings"], json!([]));
    assert_eq!(payload["startup_report"], JsonValue::Null);
    expect_timeout(&mut client);
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b149_environment_stream_requires_state_read_scope() {
    let rig = spawn_rig("environment-scope").await;
    rig.state
        .install_test_session("operate-only", &["state-operate"], BASE_SECONDS + 1_000)
        .await;
    let mut client = open_socket(rig.port, "operate-only");
    subscribe_environment(&mut client, json!({}));
    let error = expect_frame(&mut client);
    assert_eq!(error.kind, EnvelopeKind::Error);
    assert_eq!(error.name, "environment");
    assert_eq!(error.id.as_deref(), Some(SUBSCRIPTION_ID));
    assert_eq!(error.payload["tag"], "scope-denied");
    assert_eq!(error.payload["details"]["required_scope"], "state-read");
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a27_b155_b156_b158_b165_environment_sends_updates_for_lane_parts() {
    let rig = spawn_rig("environment-updates").await;
    let session = session_token(rig.port);
    let mut client = open_socket(rig.port, &session);
    subscribe_environment(&mut client, json!({}));
    let snapshot = expect_snapshot(&mut client);
    let identity = snapshot["environment_profile"]["environment_identity"].clone();

    let saved = send_command(
        rig.port,
        &session,
        "cmd-1",
        SERVER_SETTINGS_SAVE,
        json!({"display_name": "Work Desk"}),
    );
    assert_eq!(saved.status, 200);
    let (part, value) = expect_update(&mut client);
    assert_eq!(part, "server_settings");
    assert_eq!(value, json!({"display_name": "Work Desk"}));
    let (part, value) = expect_update(&mut client);
    assert_eq!(part, "environment_profile");
    assert_eq!(value["display_name"], "Work Desk");
    assert_eq!(value["environment_identity"], identity);
    expect_timeout(&mut client);

    let saved = send_command(
        rig.port,
        &session,
        "cmd-2",
        KEYBOARD_BINDING_SAVE,
        json!({
            "binding": rule(THREAD_ACTION, OTHER_CHORD),
            "replaced_binding": rule(THREAD_ACTION, OLD_CHORD),
        }),
    );
    assert_eq!(saved.status, 200);
    let (part, value) = expect_update(&mut client);
    assert_eq!(part, "keyboard_bindings");
    let effective = value["effective"].as_array().expect("effective bindings");
    assert!(
        effective.iter().any(|binding| {
            binding["action"] == THREAD_ACTION && binding["chord"] == OTHER_CHORD
        })
    );
    assert_eq!(value["problems"], json!([]));
    expect_timeout(&mut client);
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a27_b157_provider_record_notice_sends_all_provider_records() {
    let rig = spawn_rig("environment-provider").await;
    let session = session_token(rig.port);
    let mut client = open_socket(rig.port, &session);
    subscribe_environment(&mut client, json!({}));
    let snapshot = expect_snapshot(&mut client);
    assert_eq!(snapshot["provider_records"], json!([]));
    let live = LiveEvent {
        sequence: 1,
        event: Event {
            event_sequence: 0,
            event_id: "provider-event-1".to_string(),
            command_id: None,
            stream: "environment:test".to_string(),
            stream_position: 1,
            event_type: PROVIDER_RECORD_SAVED_EVENT.to_string(),
            occurred_at: "2027-01-01T00:00:00Z".to_string(),
            run_id: None,
            turn_step_id: None,
            payload: Value::Record(Vec::new()),
        },
    };
    assert!(rig.system.handle().broadcast_live_for_test(live));
    let (part, value) = expect_update(&mut client);
    assert_eq!(part, "provider_records");
    assert_eq!(value, json!([]));
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a27_b157_provider_record_update_carries_all_provider_records() {
    let rig = spawn_rig("environment-provider-row").await;
    let session = session_token(rig.port);
    let mut client = open_socket(rig.port, &session);
    subscribe_environment(&mut client, json!({}));
    let snapshot = expect_snapshot(&mut client);
    assert_eq!(snapshot["provider_records"], json!([]));
    let input = RecordProviderCheck {
        command_id: "cmd-provider".to_string(),
        event_id: "event-provider".to_string(),
        stream: String::new(),
        occurred_at: "2027-01-01T00:00:00Z".to_string(),
        provider_id: LOCAL_PROVIDER_ID.to_string(),
        checked_at: "2027-01-01T00:00:00Z".to_string(),
        result: ProviderCheckResult::NotConfigured,
    };
    rig.system
        .handle()
        .record_provider_check(input)
        .await
        .expect("record provider check");
    let (part, value) = expect_update(&mut client);
    assert_eq!(part, "provider_records");
    assert_eq!(value[0]["provider_id"], LOCAL_PROVIDER_ID);
    assert_eq!(value[0]["status"], "warning");
    assert_eq!(value[0]["found"], false);
    assert_eq!(value[0]["sign_in_status"], "unknown");
    assert_eq!(value[0]["message"], PROVIDER_NOT_CONFIGURED_MESSAGE);
    assert_eq!(value[0]["models"][0]["id"], "default");
    assert_eq!(value[0]["models"][0]["default_flag"], true);
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a27_b162_b163_local_agent_settings_update_redacts_secrets() {
    let rig = spawn_rig("environment-local-agent").await;
    let session = session_token(rig.port);
    let mut client = open_socket(rig.port, &session);
    subscribe_environment(&mut client, json!({}));
    let snapshot = expect_snapshot(&mut client);
    assert_eq!(snapshot["local_agent_settings"], json!([]));
    let settings = LocalAgentSettings {
        enabled: true,
        display_name: None,
        executable: "agent".to_string(),
        arguments: vec!["--models".to_string(), "a=Alpha".to_string()],
        environment: vec![
            LocalAgentEnvironmentVariable {
                name: "PLAIN".to_string(),
                value: "visible".to_string(),
                sensitive: false,
                redacted: false,
            },
            LocalAgentEnvironmentVariable {
                name: "SECRET".to_string(),
                value: "hidden".to_string(),
                sensitive: true,
                redacted: false,
            },
        ],
    };
    let outcome = rig
        .system
        .handle()
        .save_local_agent_settings("cmd-local", settings)
        .await
        .expect("save local agent settings");
    assert!(matches!(outcome, SettingsSaveOutcome::Saved(_)));
    let (part, value) = expect_update(&mut client);
    assert_eq!(part, "local_agent_settings");
    assert_eq!(
        value,
        json!([{
            "provider_id": "local-acp",
            "enabled": true,
            "executable": "agent",
            "arguments": ["--models", "a=Alpha"],
            "environment_variables": [
                {"name": "PLAIN", "value": "visible", "sensitive": false, "redacted": false},
                {"name": "SECRET", "sensitive": true, "redacted": true}
            ]
        }])
    );
    assert!(!value.to_string().contains("hidden"));
    rig.shutdown().await;
}

fn sample_startup_report() -> StartupReportRecord {
    StartupReportRecord {
        start_folder: "/work/start".to_string(),
        start_folder_name: "start".to_string(),
        startup_project: Some("project-1".to_string()),
        startup_project_created: Some(true),
        startup_thread: Some("thread-1".to_string()),
        startup_thread_created: Some(true),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a26_b166_startup_report_is_in_snapshot_and_arrives_as_update() {
    let rig = spawn_rig("environment-startup-report").await;
    let session = session_token(rig.port);
    let mut client = open_socket(rig.port, &session);
    subscribe_environment(&mut client, json!({}));
    let snapshot = expect_snapshot(&mut client);
    assert_eq!(snapshot["startup_report"], JsonValue::Null);

    let report = sample_startup_report();
    let saved = rig
        .system
        .handle()
        .record_startup_report(report.clone())
        .await
        .expect("record startup report");
    assert_eq!(saved, report);
    let (part, value) = expect_update(&mut client);
    assert_eq!(part, "startup_report");
    assert_eq!(
        value,
        json!({
            "start_folder": "/work/start",
            "start_folder_name": "start",
            "startup_project": "project-1",
            "startup_project_created": true,
            "startup_thread": "thread-1",
            "startup_thread_created": true
        })
    );

    let mut second = open_socket(rig.port, &session);
    subscribe_environment(&mut second, json!({}));
    let snapshot = expect_snapshot(&mut second);
    assert_eq!(snapshot["startup_report"], value);
    rig.shutdown().await;
}

fn named_agent_settings(display_name: Option<&str>) -> LocalAgentSettings {
    LocalAgentSettings {
        enabled: true,
        display_name: display_name.map(str::to_string),
        executable: "agent".to_string(),
        arguments: Vec::new(),
        environment: Vec::new(),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b159_b168_local_agent_display_name_in_reply_and_stream() {
    let rig = spawn_rig("environment-local-agent-name").await;
    let session = session_token(rig.port);
    let mut client = open_socket(rig.port, &session);
    subscribe_environment(&mut client, json!({}));
    let _ = expect_snapshot(&mut client);
    let handle = rig.system.handle();
    let saved = handle
        .save_local_agent_settings("cmd-name", named_agent_settings(Some("  Work Agent  ")))
        .await
        .expect("save name");
    let SettingsSaveOutcome::Saved(saved) = saved else {
        panic!("display name save must pass");
    };
    assert_eq!(saved.display_name.as_deref(), Some("Work Agent"));
    let (part, value) = expect_update(&mut client);
    assert_eq!(part, "local_agent_settings");
    assert_eq!(value[0]["display_name"], "Work Agent");
    let removed = handle
        .save_local_agent_settings("cmd-name-remove", named_agent_settings(None))
        .await
        .expect("remove name");
    let SettingsSaveOutcome::Saved(removed) = removed else {
        panic!("display name removal must pass");
    };
    assert_eq!(removed.display_name, None);
    let (part, value) = expect_update(&mut client);
    assert_eq!(part, "local_agent_settings");
    assert!(value[0].get("display_name").is_none());
    rig.shutdown().await;
}

fn seed_rejected_settings(home: &TempHome) {
    let path = state_home::database_path(&home.path);
    drop(Store::open(&path).expect("create store schema"));
    let connection = rusqlite::Connection::open(path).expect("open raw db");
    connection
        .execute(
            "INSERT INTO read_models (kind, \"key\", record_text) VALUES (?1, ?2, ?3)",
            rusqlite::params![ENVIRONMENT_SETTING_KIND, DISPLAY_NAME_KEY, BAD_DISPLAY_NAME],
        )
        .expect("seed bad display name");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b163_b181_b184_b188_reset_sends_server_settings_update_with_no_problem() {
    let home = TempHome::new("environment-reset");
    seed_rejected_settings(&home);
    let clock = TestClock::new(BASE_SECONDS);
    let rig = Rig::spawn_in(home, Arc::clone(&clock)).await.ready().await;
    let session = session_token(rig.port);
    let mut client = open_socket(rig.port, &session);
    subscribe_environment(&mut client, json!({}));
    let snapshot = expect_snapshot(&mut client);
    assert_eq!(
        snapshot["server_settings"]["problem"]["kind"],
        SETTINGS_FILE_REJECTED
    );
    assert_eq!(snapshot["server_settings"]["display_name"], "");

    let reset = send_command(
        rig.port,
        &session,
        "cmd-reset",
        SERVER_SETTINGS_RESET,
        json!({}),
    );
    assert_eq!(reset.status, 200);
    assert_eq!(
        reset.json()["payload"]["settings"],
        json!({"display_name": ""})
    );
    assert!(!reset.json().to_string().contains(BAD_DISPLAY_NAME));
    let (part, value) = expect_update(&mut client);
    assert_eq!(part, "server_settings");
    assert_eq!(value, json!({"display_name": ""}));
    assert!(!value.to_string().contains(BAD_DISPLAY_NAME));
    let (part, value) = expect_update(&mut client);
    assert_eq!(part, "provider_records");
    assert_eq!(value, json!([]));
    expect_timeout(&mut client);
    rig.shutdown().await;
}

const STREAM_CARD_PATH: &str = "/v1/environment/card";
const STREAM_WSL_HOST: &str = "studio-wsl";
const STREAM_WSL_DISTRO: &str = "Debian";
const STREAM_EXPECTED_MACHINE_NAME: &str = "studio-wsl (WSL: Debian)";
const STREAM_SAVED_DISPLAY_NAME: &str = "Desk Primary";

struct FakeStreamMachineLookup;

impl MachineNameLookup for FakeStreamMachineLookup {
    fn platform(&self) -> MachinePlatform {
        MachinePlatform::Linux
    }

    fn macos_computer_name(&self, _timeout: Duration) -> QueryOutcome {
        QueryOutcome::Empty
    }

    fn linux_machine_info(&self) -> Option<String> {
        None
    }

    fn linux_hostnamectl_pretty(&self, _timeout: Duration) -> QueryOutcome {
        QueryOutcome::Empty
    }

    fn system_host_name(&self, _timeout: Duration) -> QueryOutcome {
        QueryOutcome::Value(STREAM_WSL_HOST.to_string())
    }

    fn wsl_info(&self) -> WslInfo {
        WslInfo::Wsl {
            distribution: Some(STREAM_WSL_DISTRO.to_string()),
        }
    }

    fn start_folder(&self) -> Option<PathBuf> {
        None
    }
}

fn card_display_name(port: u16) -> String {
    let response = request(port, "GET", STREAM_CARD_PATH, &[], None);
    assert_eq!(response.status, 200);
    response.json()["payload"]["display_name"]
        .as_str()
        .expect("card display name")
        .to_string()
}

fn assert_display_name_updates(
    client: &mut WebSocketClient,
    expected_setting: &str,
    expected_profile: &str,
) {
    let (first_part, first_value) = expect_update(client);
    assert_eq!(first_part, "server_settings");
    assert_eq!(first_value["display_name"], expected_setting);
    let (second_part, second_value) = expect_update(client);
    assert_eq!(second_part, "environment_profile");
    assert_eq!(second_value["display_name"], expected_profile);
}

fn save_stream_display_name(
    port: u16,
    session: &str,
    command_id: &str,
    display_name: &str,
) -> common::http::Response {
    send_command(
        port,
        session,
        command_id,
        SERVER_SETTINGS_SAVE,
        json!({"display_name": display_name}),
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b13_b49_b41_b42_b43_b44_environment_stream_matches_card_machine_name() {
    let rig = spawn_rig("environment-stream-machine-name").await;
    let _guard = install_machine_name_override(&rig.home.path, Arc::new(FakeStreamMachineLookup));
    let session = session_token(rig.port);
    let mut client = open_socket(rig.port, &session);
    subscribe_environment(&mut client, json!({}));

    let snapshot = expect_snapshot(&mut client);
    assert_eq!(snapshot["server_settings"]["display_name"], "");
    assert_eq!(
        snapshot["environment_profile"]["display_name"],
        STREAM_EXPECTED_MACHINE_NAME
    );
    assert_eq!(card_display_name(rig.port), STREAM_EXPECTED_MACHINE_NAME);

    let padded = format!("  {STREAM_SAVED_DISPLAY_NAME}  ");
    assert_eq!(
        save_stream_display_name(rig.port, &session, "cmd-stream-save", &padded).status,
        200
    );
    assert_display_name_updates(
        &mut client,
        STREAM_SAVED_DISPLAY_NAME,
        STREAM_SAVED_DISPLAY_NAME,
    );
    assert_eq!(card_display_name(rig.port), STREAM_SAVED_DISPLAY_NAME);

    let too_long = "a".repeat(DISPLAY_NAME_LIMIT + 1);
    let rejected = save_stream_display_name(rig.port, &session, "cmd-stream-too-long", &too_long);
    assert_eq!(rejected.status, 400);
    assert_eq!(rejected.json()["payload"]["tag"], "invalid-request");
    expect_timeout(&mut client);
    assert_eq!(card_display_name(rig.port), STREAM_SAVED_DISPLAY_NAME);

    assert_eq!(
        save_stream_display_name(rig.port, &session, "cmd-stream-clear", "   ").status,
        200
    );
    assert_display_name_updates(&mut client, "", STREAM_EXPECTED_MACHINE_NAME);
    assert_eq!(card_display_name(rig.port), STREAM_EXPECTED_MACHINE_NAME);
    rig.shutdown().await;
}
