mod common;
mod ready_check_support;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::http::{issue_pass, send_command, start_session};
use common::rig::{Rig, TestClock, token_for_seconds};
use common::ws::{Handshake, WebSocketClient, WsRead, connect};
use common::{
    TempHome, WAIT_TIMEOUT, contains_bytes, derive_token, free_loopback_port, parse_logs,
    spawn_ready_with_token, unique_secret,
};
use raktar_core::{
    LOCAL_PROVIDER_ID, PROVIDER_RECORD_KIND, ProviderCheckResult, RecordProviderCheck,
    default_model_entry,
};
use raktar_messages::{
    LocalAgentEnvironmentVariable, LocalAgentSettings, ProviderRecord, ProviderStatus,
    SignInStatus, to_text,
};
use raktar_server::command_task::{CommandSystem, SettingsSaveOutcome};
use raktar_server::identity::load_or_create_environment_identity;
use raktar_server::provider_ready::ReadyCheckHandle;
use raktar_server::state_home;
use raktar_server::value_records::read_value_record;
use raktar_store::{EventFilter, Store, StoreOptions};
use raktar_wire::{Envelope, EnvelopeKind, LOCAL_AGENT_SETTINGS_UPDATE};
use serde_json::json;

const HOST: &str = "127.0.0.1";
const BASE_SECONDS: i64 = 1_798_761_600;
const FRAME_TIMEOUT: Duration = WAIT_TIMEOUT;
const POLL_INTERVAL: Duration = Duration::from_millis(10);
const BUSY_TIMEOUT: Duration = Duration::from_millis(100);
const SUBSCRIPTION_ID: &str = "env-sub";
const ENVIRONMENT_STREAM: &str = "environment";
const PART_LOCAL_AGENT_SETTINGS: &str = "local_agent_settings";
const PART_PROVIDER_RECORDS: &str = "provider_records";
const HELPER_TEST: &str = "helper_agent_reports_environment_digest";
const REPORT_ENV: &str = "RAKTAR_TEST_AGENT_REPORT";
const TARGET_NAME_ENV: &str = "RAKTAR_TEST_TARGET_NAME";
const TARGET_ENV: &str = "RAKTAR_TEST_SECRET";
const PLAIN_VAR: &str = "PLAIN_VAR";
const PLAIN_VALUE: &str = "plain-visible-value";
const SECRET_VAR: &str = "SECRET_VAR";
const SECRET_VALUE_A30: &str = "super-secret-a30-value";
const SECOND_PROVIDER_ID: &str = "second-acp";
const FIXED_TIME: &str = "2027-01-01T00:00:00Z";
const UPDATED_TIME: &str = "2027-01-02T00:00:00Z";
const UPDATED_VERSION: &str = "2.0.0";
const SEED_VERSION: &str = "1.0.0";
const UPSERT_ROW: &str = "INSERT INTO read_models (kind, \"key\", record_text) VALUES (?1, ?2, ?3) ON CONFLICT(kind, \"key\") DO UPDATE SET record_text = excluded.record_text";

/// Helper executable path for ready checks that report an environment digest.
#[test]
#[ignore]
fn helper_agent_reports_environment_digest() {
    let Ok(report) = std::env::var(REPORT_ENV) else {
        return;
    };
    let target_name = std::env::var(TARGET_NAME_ENV).unwrap_or_else(|_| TARGET_ENV.to_string());
    let value = std::env::var(target_name).unwrap_or_default();
    if let Some(parent) = Path::new(&report).parent() {
        let _ = fs::create_dir_all(parent);
    }
    fs::write(report, digest_hex(value.as_bytes())).expect("write agent report");
}

/// 02 A30 (B162, B163): first environment snapshot redacts secrets and shows plain values.
#[test]
fn a30_b162_b163_environment_snapshot_redacts_secret_and_shows_plain_value() {
    let home = TempHome::new("task476-a30");
    let port = free_loopback_port(HOST);
    let secret = unique_secret("task476-a30-secret");
    let token = derive_token(&secret);
    let process = spawn_ready_with_token(&home.path, HOST, port, &secret, &token);
    let port = process.port();
    let session = session_token(port, &token);
    let saved = save_a30_settings_http(port, &session);
    assert_eq!(saved.status, 200);
    assert!(!saved.json().to_string().contains(SECRET_VALUE_A30));

    let mut client = open_socket(port, &session);
    subscribe_environment(&mut client);
    let snapshot = expect_frame(&mut client);
    assert_eq!(snapshot.kind, EnvelopeKind::Snapshot);
    assert_eq!(snapshot.name, ENVIRONMENT_STREAM);
    assert_eq!(snapshot.id.as_deref(), Some(SUBSCRIPTION_ID));
    assert_a30_snapshot_redaction(&snapshot);

    let output = process.stop_in_order_expect_zero(WAIT_TIMEOUT);
    let logs = parse_logs(&output.stderr);
    for entry in &logs {
        assert!(!entry.to_string().contains(SECRET_VALUE_A30));
    }
    for line in &output.stderr {
        assert!(!line.contains(SECRET_VALUE_A30));
    }
}

/// 15 A55 (B195, recount 15-A55-02): failed save commit keeps earlier secret for next start.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a55_b195_failed_save_commit_keeps_earlier_secret_for_next_agent_start() {
    let home = TempHome::new("task476-a55-commit");
    let clock = ready_check_support::AdvanceClock::new();
    let mut rig = start_ready_rig_with_busy_timeout(home, clock);
    let report = rig.home.path.join("agent-report.txt");
    let first_secret = "a55-first-secret-value";
    let new_secret = "a55-new-secret-value";

    let first = settings_with_secret(&report, first_secret);
    let outcome = save_settings(&rig, "cmd-a55-first", first.clone()).await;
    assert!(matches!(outcome, SettingsSaveOutcome::Saved(_)));
    wait_report_digest(&report, &digest_hex(first_secret.as_bytes()));
    wait_check_finished(&rig.handle);

    let blocker = open_write_lock(&rig.home.path);
    assert_locked_saves_fail(&rig, &first, first_secret, new_secret).await;
    blocker.execute_batch("ROLLBACK").expect("unlock");
    drop(blocker);

    fs::remove_file(&report).expect("clear report");
    rig.handle.request_check(None).await.expect("check request");
    wait_report_digest(&report, &digest_hex(first_secret.as_bytes()));
    assert_eq!(
        read_value_record(&rig.home.path, LOCAL_PROVIDER_ID, TARGET_ENV).expect("read"),
        Some(first_secret.to_string())
    );
    rig.system.shutdown().await;
}

/// 15 A54 (B192, B193, B194, recount 15-A54-04): three removals block old secret on next start.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a54_b192_b193_b194_unmark_rename_and_empty_hide_old_secret_from_agent() {
    let clock = ready_check_support::AdvanceClock::new();
    let home = TempHome::new("task476-a54-agent");
    let mut rig = start_ready_rig_with_busy_timeout(home, clock);
    let report = rig.home.path.join("agent-report.txt");

    let unmark = env_var("MARK_VAR", "", false, true);
    assert_agent_loses_secret(&rig, &report, "MARK_VAR", "a54-mark-secret", unmark, "1").await;

    let rename = env_var("RENAMED_VAR", "", true, true);
    assert_agent_loses_secret(&rig, &report, "OLD_VAR", "a54-rename-secret", rename, "2").await;
    assert_eq!(
        read_value_record(&rig.home.path, LOCAL_PROVIDER_ID, "RENAMED_VAR").expect("read renamed"),
        None
    );

    let empty = env_var("EMPTY_VAR", "", true, false);
    assert_agent_loses_secret(&rig, &report, "EMPTY_VAR", "a54-empty-secret", empty, "3").await;

    rig.system.shutdown().await;
}

/// 15 A54 (B192, B193, B194, recount 15-A54-02): live stream updates carry no secret value.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a54_b192_b193_b194_live_stream_updates_carry_no_secret_value() {
    let clock = TestClock::new(BASE_SECONDS);
    let rig = Rig::spawn("task476-a54-stream", Arc::clone(&clock))
        .await
        .ready()
        .await;
    let session = session_token(rig.port, &token_for_seconds(BASE_SECONDS));
    let mut client = open_socket(rig.port, &session);
    subscribe_environment(&mut client);
    let snapshot = expect_frame(&mut client);
    assert_eq!(snapshot.payload["local_agent_settings"], json!([]));

    let cases = [
        ("remove", "a54-stream-remove-secret", None),
        (
            "unmark",
            "a54-stream-unmark-secret",
            Some(env_var(SECRET_VAR, "", false, true)),
        ),
        (
            "rename",
            "a54-stream-rename-secret",
            Some(env_var("RENAMED_VAR", "", true, true)),
        ),
        (
            "empty",
            "a54-stream-empty-secret",
            Some(env_var(SECRET_VAR, "", true, false)),
        ),
    ];
    for (label, secret, replacement) in cases {
        assert_stream_removal_hides_secret(&rig, &mut client, label, secret, replacement).await;
    }
    rig.shutdown().await;
}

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

fn save_a30_settings_http(port: u16, session: &str) -> common::http::Response {
    send_command(
        port,
        session,
        "cmd-a30-save",
        LOCAL_AGENT_SETTINGS_UPDATE,
        json!({
            "enabled": true,
            "executable": "agent",
            "arguments": [],
            "environment_variables": [
                {
                    "name": PLAIN_VAR,
                    "value": PLAIN_VALUE,
                    "sensitive": false,
                    "redacted": false
                },
                {
                    "name": SECRET_VAR,
                    "value": SECRET_VALUE_A30,
                    "sensitive": true,
                    "redacted": false
                }
            ]
        }),
    )
}

fn assert_a30_snapshot_redaction(snapshot: &Envelope) {
    let vars = snapshot.payload["local_agent_settings"][0]["environment_variables"]
        .as_array()
        .expect("environment variables");
    assert_eq!(vars.len(), 2);
    assert_eq!(vars[0]["name"], PLAIN_VAR);
    assert_eq!(vars[0]["value"], PLAIN_VALUE);
    assert_eq!(vars[0]["sensitive"], false);
    assert_eq!(vars[0]["redacted"], false);
    assert_eq!(vars[1]["name"], SECRET_VAR);
    assert_eq!(vars[1]["sensitive"], true);
    assert_eq!(vars[1]["redacted"], true);
    assert!(vars[1].get("value").is_none());
    assert!(!snapshot.payload.to_string().contains(SECRET_VALUE_A30));
    assert!(!format!("{snapshot:?}").contains(SECRET_VALUE_A30));
}

async fn assert_locked_saves_fail(
    rig: &ready_check_support::ReadyRig,
    first: &LocalAgentSettings,
    first_secret: &str,
    new_secret: &str,
) {
    let handle = rig.system.handle();
    let mut second = first.clone();
    second.environment[1].value = new_secret.to_string();
    let err = handle
        .save_local_agent_settings("cmd-a55-new", second)
        .await
        .expect_err("new secret commit must fail");
    assert_eq!(err.tag(), "busy");
    assert!(!err.message().contains(new_secret));
    assert!(!format!("{err:?}").contains(new_secret));
    assert!(!err.message().contains(first_secret));
    assert!(!format!("{err:?}").contains(first_secret));

    let mut removal = first.clone();
    removal.environment[1].value.clear();
    removal.environment[1].redacted = false;
    let err = handle
        .save_local_agent_settings("cmd-a55-remove", removal)
        .await
        .expect_err("removal commit must fail");
    assert!(!err.tag().is_empty());
    assert!(!err.message().contains(first_secret));
    assert!(!format!("{err:?}").contains(first_secret));
}

async fn assert_agent_loses_secret(
    rig: &ready_check_support::ReadyRig,
    report: &Path,
    var_name: &str,
    secret: &str,
    replacement: LocalAgentEnvironmentVariable,
    step: &str,
) {
    let initial = settings_with_named_secret(report, var_name, secret);
    let outcome = save_settings(rig, &format!("cmd-a54-set-{step}"), initial).await;
    assert!(matches!(outcome, SettingsSaveOutcome::Saved(_)));
    wait_report_digest(report, &digest_hex(secret.as_bytes()));
    fs::remove_file(report).expect("clear report");

    let mut next = helper_settings(report);
    next.environment
        .push(env_var(TARGET_NAME_ENV, var_name, false, false));
    next.environment.push(replacement);
    let outcome = save_settings(rig, &format!("cmd-a54-drop-{step}"), next).await;
    let SettingsSaveOutcome::Saved(saved) = outcome else {
        panic!("removal save must pass");
    };
    assert!(!to_text(&saved).expect("saved text").contains(secret));
    assert!(!format!("{saved:?}").contains(secret));
    wait_report_digest(report, &digest_hex(b""));
    assert_eq!(
        read_value_record(&rig.home.path, LOCAL_PROVIDER_ID, var_name).expect("read"),
        None
    );
}

async fn assert_stream_removal_hides_secret(
    rig: &Rig,
    client: &mut WebSocketClient,
    label: &str,
    secret: &str,
    replacement: Option<LocalAgentEnvironmentVariable>,
) {
    let handle = rig.system.handle();
    let mut with_secret = plain_settings("agent");
    with_secret
        .environment
        .push(env_var(SECRET_VAR, secret, true, false));
    let saved = handle
        .save_local_agent_settings(&format!("cmd-stream-set-{label}"), with_secret)
        .await
        .expect("secret save");
    assert_saved_hides_secret(&saved, secret);
    wait_local_agent_update_without_secret(client, secret);

    let mut next = plain_settings("agent");
    if let Some(var) = replacement {
        next.environment.push(var);
    }
    let removed = handle
        .save_local_agent_settings(&format!("cmd-stream-drop-{label}"), next)
        .await
        .expect("removal save");
    assert_saved_hides_secret(&removed, secret);
    wait_local_agent_update_without_secret(client, secret);
    assert_no_secret_in_store_or_files(rig, secret).await;
}

fn assert_saved_hides_secret(outcome: &SettingsSaveOutcome, secret: &str) {
    let SettingsSaveOutcome::Saved(saved) = outcome else {
        panic!("settings save must succeed");
    };
    assert!(!to_text(saved).expect("saved text").contains(secret));
    assert!(!format!("{saved:?}").contains(secret));
}

fn wait_local_agent_update_without_secret(client: &mut WebSocketClient, secret: &str) {
    loop {
        let frame = expect_frame(client);
        assert!(!frame.payload.to_string().contains(secret));
        assert!(!format!("{frame:?}").contains(secret));
        if frame.kind == EnvelopeKind::Update
            && frame.name == ENVIRONMENT_STREAM
            && frame.payload["part"] == PART_LOCAL_AGENT_SETTINGS
        {
            return;
        }
    }
}

async fn assert_no_secret_in_store_or_files(rig: &Rig, secret: &str) {
    let events = rig
        .system
        .handle()
        .read_events(EventFilter::default())
        .await
        .expect("events");
    for event in &events {
        assert!(!event.payload.contains(secret));
    }
    let records = rig
        .system
        .store_handle()
        .read_command_records()
        .await
        .expect("records");
    for record in &records {
        if let Some(reply) = &record.reply_text {
            assert!(!reply.contains(secret));
        }
    }
    assert!(files_containing(&rig.home.path, secret).is_empty());
    assert_eq!(
        read_value_record(&rig.home.path, LOCAL_PROVIDER_ID, SECRET_VAR).expect("read"),
        None
    );
}

fn start_ready_rig_with_busy_timeout(
    home: TempHome,
    clock: Arc<ready_check_support::AdvanceClock>,
) -> ready_check_support::ReadyRig {
    let identity = load_or_create_environment_identity(&home.path).expect("identity");
    let options = StoreOptions {
        busy_timeout: BUSY_TIMEOUT,
    };
    let store =
        Store::open_with_options(state_home::database_path(&home.path), options).expect("store");
    let mut system = CommandSystem::start_with_follow_up(
        store,
        identity,
        ready_check_support::follow_up(clock.clone()),
    )
    .expect("command system");
    let handle = system.start_ready_check(ready_check_support::base_config(clock.clone()));
    ready_check_support::ReadyRig {
        home,
        system,
        clock,
        handle,
    }
}

fn open_write_lock(home: &Path) -> rusqlite::Connection {
    let blocker = rusqlite::Connection::open(state_home::database_path(home)).expect("blocker");
    blocker
        .execute_batch("BEGIN IMMEDIATE")
        .expect("lock write");
    blocker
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

fn env_var(
    name: &str,
    value: &str,
    sensitive: bool,
    redacted: bool,
) -> LocalAgentEnvironmentVariable {
    LocalAgentEnvironmentVariable {
        name: name.to_string(),
        value: value.to_string(),
        sensitive,
        redacted,
    }
}

fn plain_settings(executable: &str) -> LocalAgentSettings {
    LocalAgentSettings {
        enabled: true,
        display_name: None,
        executable: executable.to_string(),
        arguments: Vec::new(),
        environment: Vec::new(),
    }
}

fn helper_settings(report: &Path) -> LocalAgentSettings {
    let exe = std::env::current_exe()
        .expect("current exe")
        .to_string_lossy()
        .into_owned();
    LocalAgentSettings {
        enabled: true,
        display_name: None,
        executable: exe,
        arguments: vec![
            "--ignored".to_string(),
            "--exact".to_string(),
            HELPER_TEST.to_string(),
        ],
        environment: vec![env_var(REPORT_ENV, &report.to_string_lossy(), false, false)],
    }
}

fn settings_with_secret(report: &Path, secret: &str) -> LocalAgentSettings {
    let mut settings = helper_settings(report);
    settings
        .environment
        .push(env_var(TARGET_ENV, secret, true, false));
    settings
}

fn settings_with_named_secret(report: &Path, var_name: &str, secret: &str) -> LocalAgentSettings {
    let mut settings = helper_settings(report);
    settings
        .environment
        .push(env_var(TARGET_NAME_ENV, var_name, false, false));
    settings
        .environment
        .push(env_var(var_name, secret, true, false));
    settings
}

async fn save_settings(
    rig: &ready_check_support::ReadyRig,
    command_id: &str,
    settings: LocalAgentSettings,
) -> SettingsSaveOutcome {
    tokio::time::timeout(
        WAIT_TIMEOUT,
        rig.system
            .handle()
            .save_local_agent_settings(command_id, settings),
    )
    .await
    .expect("save timeout")
    .expect("save outcome")
}

fn digest_hex(bytes: &[u8]) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

fn wait_report_digest(report: &Path, expected: &str) {
    let deadline = Instant::now() + WAIT_TIMEOUT;
    loop {
        if fs::read_to_string(report).ok().as_deref() == Some(expected) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for agent digest {expected}"
        );
        std::thread::sleep(POLL_INTERVAL);
    }
}

fn wait_check_finished(handle: &ReadyCheckHandle) {
    let deadline = Instant::now() + WAIT_TIMEOUT;
    while handle.status().last_check_finished_ms.is_none() {
        assert!(Instant::now() < deadline, "timed out waiting for check");
        std::thread::sleep(POLL_INTERVAL);
    }
}

fn collect_files(path: &Path, files: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(path) else {
        return;
    };
    for entry in entries.flatten() {
        let entry_path = entry.path();
        if entry_path.is_dir() {
            collect_files(&entry_path, files);
        } else if entry_path.is_file() {
            files.push(entry_path);
        }
    }
}

fn files_containing(home: &Path, needle: &str) -> Vec<PathBuf> {
    let mut files = Vec::new();
    collect_files(home, &mut files);
    let bytes = needle.as_bytes();
    files
        .into_iter()
        .filter(|path| fs::read(path).is_ok_and(|data| contains_bytes(&data, bytes)))
        .collect()
}
