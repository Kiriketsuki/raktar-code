mod common;
mod ready_check_support;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use common::http::{Response, issue_pass, send_command, start_session};
use common::ws::{Handshake, WebSocketClient, WsRead, connect};
use common::{
    TempHome, WAIT_TIMEOUT, contains_bytes, derive_token, free_loopback_port, parse_logs,
    spawn_ready_with_token, unique_secret,
};
use raktar_core::LOCAL_PROVIDER_ID;
use raktar_messages::{LocalAgentEnvironmentVariable, LocalAgentSettings, to_text};
use raktar_server::command_task::{CommandSystem, SettingsSaveOutcome};
use raktar_server::identity::load_or_create_environment_identity;
use raktar_server::provider_ready::ReadyCheckHandle;
use raktar_server::state_home;
use raktar_server::timestamp::Clock;
use raktar_server::value_records::read_value_record;
use raktar_store::{EventFilter, Store, StoreOptions};
use raktar_wire::{Envelope, EnvelopeKind, LOCAL_AGENT_SETTINGS_UPDATE};
use serde_json::{Value as JsonValue, json};
use tracing_subscriber::fmt::MakeWriter;

const HOST: &str = "127.0.0.1";
const FRAME_TIMEOUT: Duration = WAIT_TIMEOUT;
const POLL_INTERVAL: Duration = Duration::from_millis(10);
const BUSY_TIMEOUT: Duration = Duration::from_millis(100);
const SUBSCRIPTION_ID: &str = "env-sub";
const ENVIRONMENT_STREAM: &str = "environment";
const PART_LOCAL_AGENT_SETTINGS: &str = "local_agent_settings";
const HELPER_TEST: &str = "helper_agent_reports_environment_digest";
const REPORT_ENV: &str = "RAKTAR_TEST_AGENT_REPORT";
const TARGET_NAME_ENV: &str = "RAKTAR_TEST_TARGET_NAME";
const FORBIDDEN_DIGEST_ENV: &str = "RAKTAR_TEST_FORBIDDEN_DIGEST";
const TARGET_ENV: &str = "RAKTAR_TEST_SECRET";
const PLAIN_VAR: &str = "PLAIN_VAR";
const PLAIN_VALUE: &str = "plain-visible-value";
const SECRET_VAR: &str = "SECRET_VAR";
const SECRET_VALUE_A30: &str = "super-secret-a30-value";

static CAPTURED_LOGS: Mutex<String> = Mutex::new(String::new());

#[derive(Clone, Copy)]
struct CaptureWriter;

impl<'a> MakeWriter<'a> for CaptureWriter {
    type Writer = CaptureWriter;

    fn make_writer(&'a self) -> Self::Writer {
        CaptureWriter
    }
}

impl io::Write for CaptureWriter {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        let text = String::from_utf8_lossy(buffer);
        match CAPTURED_LOGS.lock() {
            Ok(mut logs) => logs.push_str(&text),
            Err(poisoned) => poisoned.into_inner().push_str(&text),
        }
        Ok(buffer.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

async fn lock_log_capture() -> tokio::sync::MutexGuard<'static, ()> {
    static LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
        .lock()
        .await
}

fn install_log_capture() {
    static INIT: OnceLock<()> = OnceLock::new();
    INIT.get_or_init(|| {
        let subscriber = tracing_subscriber::fmt()
            .json()
            .flatten_event(true)
            .with_max_level(tracing::Level::TRACE)
            .with_current_span(false)
            .with_span_list(false)
            .with_target(false)
            .with_ansi(false)
            .with_writer(CaptureWriter)
            .finish();
        tracing::subscriber::set_global_default(subscriber).expect("install log capture");
    });
}

fn clear_logs() {
    match CAPTURED_LOGS.lock() {
        Ok(mut logs) => logs.clear(),
        Err(poisoned) => poisoned.into_inner().clear(),
    }
}

fn captured_logs() -> String {
    match CAPTURED_LOGS.lock() {
        Ok(logs) => logs.clone(),
        Err(poisoned) => poisoned.into_inner().clone(),
    }
}

/// Helper executable path for ready checks that report environment digests.
#[test]
#[ignore]
fn helper_agent_reports_environment_digest() {
    let Ok(report) = std::env::var(REPORT_ENV) else {
        return;
    };
    if let Ok(forbidden) = std::env::var(FORBIDDEN_DIGEST_ENV)
        && let Some((leaked_key, _)) = std::env::vars().find(|(key, val)| {
            key != FORBIDDEN_DIGEST_ENV && digest_hex(val.as_bytes()) == forbidden
        })
    {
        write_report(&report, &format!("LEAK:{leaked_key}"));
        return;
    }
    let names = std::env::var(TARGET_NAME_ENV).unwrap_or_else(|_| TARGET_ENV.to_string());
    let digests: Vec<String> = names
        .split(',')
        .map(|name| {
            let value = std::env::var(name).unwrap_or_default();
            digest_hex(value.as_bytes())
        })
        .collect();
    write_report(&report, &digests.join(","));
}

fn write_report(report: &str, text: &str) {
    if let Some(parent) = Path::new(report).parent() {
        let _ = fs::create_dir_all(parent);
    }
    fs::write(report, text).expect("write agent report");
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
    assert_http_reply_clean(&saved, SECRET_VALUE_A30);

    let mut client = open_socket(port, &session);
    subscribe_environment(&mut client);
    let snapshot = expect_frame(&mut client);
    assert_eq!(snapshot.kind, EnvelopeKind::Snapshot);
    assert_eq!(snapshot.name, ENVIRONMENT_STREAM);
    assert_eq!(snapshot.id.as_deref(), Some(SUBSCRIPTION_ID));
    assert_a30_snapshot_redaction(&snapshot);

    let output = process.stop_in_order_expect_zero(WAIT_TIMEOUT);
    assert_process_output_clean(&output, &[SECRET_VALUE_A30]);
}

/// 15 A55 (B195, recount 15-A55-02): failed save commit keeps earlier secret for next start.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a55_b195_failed_save_commit_keeps_earlier_secret_for_next_agent_start() {
    let _log_guard = lock_log_capture().await;
    install_log_capture();
    clear_logs();

    let home = TempHome::new("task476-a55-commit");
    let clock = ready_check_support::AdvanceClock::new();
    let mut rig = start_ready_rig_with_busy_timeout(home, clock).await;
    let report = rig.home.path.join("agent-report.txt");
    let first_secret = "a55-first-secret-value";
    let new_secret = "a55-new-secret-value";

    let first = settings_with_secret(&report, first_secret);
    let first_ms = advance_clock_ms(&rig);
    let outcome = save_settings(&rig, "cmd-a55-first", first.clone()).await;
    assert!(matches!(outcome, SettingsSaveOutcome::Saved(_)));
    wait_report_digest(&report, &digest_hex(first_secret.as_bytes())).await;
    wait_check_finished_at(&rig.handle, first_ms).await;

    let blocker = open_write_lock(&rig.home.path);
    assert_locked_saves_fail(&rig, &first, first_secret, new_secret).await;
    blocker.execute_batch("ROLLBACK").expect("unlock");
    drop(blocker);

    assert!(files_containing(&rig.home.path, new_secret).is_empty());
    fs::remove_file(&report).expect("clear report");
    let retry_ms = advance_clock_ms(&rig);
    rig.handle.request_check(None).await.expect("check request");
    wait_report_digest(&report, &digest_hex(first_secret.as_bytes())).await;
    wait_check_finished_at(&rig.handle, retry_ms).await;
    assert_eq!(
        read_value_record(&rig.home.path, LOCAL_PROVIDER_ID, TARGET_ENV).expect("read"),
        Some(first_secret.to_string())
    );
    rig.system.shutdown().await;
    let logs = captured_logs();
    assert!(logs.contains("store_commit_failed"));
    assert!(logs.contains("provider_check_exchange_failed"));
    assert!(!logs.contains(first_secret));
    assert!(!logs.contains(new_secret));
}

/// 15 A54 (B192, B193, B194, recount 15-A54-04): three removals block old secret on next start.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a54_b192_b193_b194_unmark_rename_and_empty_hide_old_secret_from_agent() {
    let _log_guard = lock_log_capture().await;
    install_log_capture();
    clear_logs();

    let clock = ready_check_support::AdvanceClock::new();
    let home = TempHome::new("task476-a54-agent");
    let mut rig = start_ready_rig_with_busy_timeout(home, clock).await;
    let report = rig.home.path.join("agent-report.txt");
    let steps = [
        (
            "MARK_VAR",
            "MARK_VAR",
            "a54-mark-secret",
            env_var("MARK_VAR", "", false, true),
            "1",
        ),
        (
            "OLD_VAR",
            "OLD_VAR,RENAMED_VAR",
            "a54-rename-secret",
            env_var("RENAMED_VAR", "", true, true),
            "2",
        ),
        (
            "EMPTY_VAR",
            "EMPTY_VAR",
            "a54-empty-secret",
            env_var("EMPTY_VAR", "", true, false),
            "3",
        ),
    ];
    for (var_name, checked, secret, replacement, step) in steps {
        assert_agent_loses_secret(&rig, &report, var_name, checked, secret, replacement, step)
            .await;
    }
    assert_eq!(
        read_value_record(&rig.home.path, LOCAL_PROVIDER_ID, "RENAMED_VAR").expect("read renamed"),
        None
    );
    rig.system.shutdown().await;
    let logs = captured_logs();
    assert!(logs.contains("provider_check_exchange_failed"));
    for secret in ["a54-mark-secret", "a54-rename-secret", "a54-empty-secret"] {
        assert!(!logs.contains(secret));
    }
}

struct StreamRemovalCase {
    label: &'static str,
    secret: &'static str,
    next_vars: JsonValue,
    expected_var: Option<(&'static str, bool)>,
}

fn a54_stream_cases() -> [StreamRemovalCase; 4] {
    [
        StreamRemovalCase {
            label: "remove",
            secret: "a54-stream-remove-secret",
            next_vars: json!([]),
            expected_var: None,
        },
        StreamRemovalCase {
            label: "unmark",
            secret: "a54-stream-unmark-secret",
            next_vars: json!([{"name": SECRET_VAR, "value": "", "sensitive": false, "redacted": true}]),
            expected_var: Some((SECRET_VAR, false)),
        },
        StreamRemovalCase {
            label: "rename",
            secret: "a54-stream-rename-secret",
            next_vars: json!([{"name": "RENAMED_VAR", "value": "", "sensitive": true, "redacted": true}]),
            expected_var: Some(("RENAMED_VAR", true)),
        },
        StreamRemovalCase {
            label: "empty",
            secret: "a54-stream-empty-secret",
            next_vars: json!([{"name": SECRET_VAR, "value": "", "sensitive": true, "redacted": false}]),
            expected_var: Some((SECRET_VAR, true)),
        },
    ]
}

/// 15 A54 (B192, B193, B194, recount 15-A54-02): live stream updates carry no secret value.
#[test]
fn a54_b192_b193_b194_live_stream_updates_carry_no_secret_value() {
    let home = TempHome::new("task476-a54-stream");
    let port = free_loopback_port(HOST);
    let server_secret = unique_secret("task476-a54-secret");
    let token = derive_token(&server_secret);
    let process = spawn_ready_with_token(&home.path, HOST, port, &server_secret, &token);
    let port = process.port();
    let session = session_token(port, &token);
    let mut client = open_socket(port, &session);
    subscribe_environment(&mut client);
    assert_eq!(
        expect_frame(&mut client).payload["local_agent_settings"],
        json!([])
    );

    let cases = a54_stream_cases();
    for case in &cases {
        assert_http_stream_removal_hides_secret(port, &session, &mut client, case);
    }
    let output = process.stop_in_order_expect_zero(WAIT_TIMEOUT);
    let secrets: Vec<&str> = cases.iter().map(|case| case.secret).collect();
    assert_process_output_clean(&output, &secrets);
    assert_store_and_home_clean(&home.path, &secrets);
}

fn save_a30_settings_http(port: u16, session: &str) -> Response {
    save_local_agent_http(
        port,
        session,
        "cmd-a30-save",
        json!([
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
        ]),
    )
}

fn save_local_agent_http(
    port: u16,
    session: &str,
    command_id: &str,
    variables: JsonValue,
) -> Response {
    send_command(
        port,
        session,
        command_id,
        LOCAL_AGENT_SETTINGS_UPDATE,
        json!({
            "enabled": true,
            "executable": "agent",
            "arguments": [],
            "environment_variables": variables,
        }),
    )
}

fn assert_http_reply_clean(response: &Response, secret: &str) {
    assert_eq!(response.status, 200);
    assert!(!response.json().to_string().contains(secret));
    assert!(!format!("{response:?}").contains(secret));
}

fn assert_process_output_clean(output: &common::ProcessOutput, secrets: &[&str]) {
    let logs = parse_logs(&output.stderr);
    assert!(!logs.is_empty(), "server stderr wrote no JSON log records");
    for secret in secrets {
        for entry in &logs {
            assert!(!entry.to_string().contains(secret));
        }
        for line in &output.stderr {
            assert!(!line.contains(secret));
        }
        for line in &output.stdout {
            assert!(!line.contains(secret));
        }
    }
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
    assert_eq!(err.tag(), "busy");
    assert!(!err.message().contains(first_secret));
    assert!(!format!("{err:?}").contains(first_secret));
    assert!(!err.message().contains(new_secret));
    assert!(!format!("{err:?}").contains(new_secret));
}

async fn assert_agent_loses_secret(
    rig: &ready_check_support::ReadyRig,
    report: &Path,
    var_name: &str,
    checked_names: &str,
    secret: &str,
    replacement: LocalAgentEnvironmentVariable,
    step: &str,
) {
    let initial = settings_with_named_secret(report, var_name, secret);
    let set_ms = advance_clock_ms(rig);
    let outcome = save_settings(rig, &format!("cmd-a54-set-{step}"), initial).await;
    assert!(matches!(outcome, SettingsSaveOutcome::Saved(_)));
    wait_report_digest(report, &digest_hex(secret.as_bytes())).await;
    wait_check_finished_at(&rig.handle, set_ms).await;
    fs::remove_file(report).expect("clear report");

    let mut next = helper_settings(report);
    next.environment
        .push(env_var(TARGET_NAME_ENV, checked_names, false, false));
    next.environment.push(env_var(
        FORBIDDEN_DIGEST_ENV,
        &digest_hex(secret.as_bytes()),
        false,
        false,
    ));
    next.environment.push(replacement);
    let drop_ms = advance_clock_ms(rig);
    let outcome = save_settings(rig, &format!("cmd-a54-drop-{step}"), next).await;
    let SettingsSaveOutcome::Saved(saved) = outcome else {
        panic!("removal save must pass");
    };
    assert!(!to_text(&saved).expect("saved text").contains(secret));
    assert!(!format!("{saved:?}").contains(secret));
    let expected: Vec<String> = checked_names.split(',').map(|_| digest_hex(b"")).collect();
    wait_report_digest(report, &expected.join(",")).await;
    wait_check_finished_at(&rig.handle, drop_ms).await;
    assert_eq!(
        read_value_record(&rig.home.path, LOCAL_PROVIDER_ID, var_name).expect("read"),
        None
    );
}

fn assert_http_stream_removal_hides_secret(
    port: u16,
    session: &str,
    client: &mut WebSocketClient,
    case: &StreamRemovalCase,
) {
    let set_reply = save_local_agent_http(
        port,
        session,
        &format!("cmd-stream-set-{}", case.label),
        json!([{"name": SECRET_VAR, "value": case.secret, "sensitive": true, "redacted": false}]),
    );
    assert_http_reply_clean(&set_reply, case.secret);
    let set_frame = wait_local_agent_update_without_secret(client, case.secret);
    let set_vars = set_frame.payload["value"][0]["environment_variables"]
        .as_array()
        .expect("set vars");
    assert_eq!(
        set_vars,
        &vec![json!({"name": SECRET_VAR, "sensitive": true, "redacted": true})]
    );

    let drop_reply = save_local_agent_http(
        port,
        session,
        &format!("cmd-stream-drop-{}", case.label),
        case.next_vars.clone(),
    );
    assert_http_reply_clean(&drop_reply, case.secret);
    let drop_frame = wait_local_agent_update_without_secret(client, case.secret);
    let drop_vars = drop_frame.payload["value"][0]["environment_variables"]
        .as_array()
        .expect("drop vars");
    assert_removed_variable_shape(drop_vars, case.expected_var);
}

fn assert_removed_variable_shape(vars: &[JsonValue], expected_var: Option<(&str, bool)>) {
    let Some((name, sensitive)) = expected_var else {
        assert!(vars.is_empty());
        return;
    };
    assert_eq!(vars.len(), 1);
    assert_eq!(vars[0]["name"], name);
    assert_eq!(vars[0]["sensitive"], sensitive);
    if sensitive {
        assert!(vars[0].get("value").is_none());
    } else {
        assert_eq!(vars[0]["value"], "");
        assert_eq!(vars[0]["redacted"], false);
    }
}

fn wait_local_agent_update_without_secret(client: &mut WebSocketClient, secret: &str) -> Envelope {
    loop {
        let frame = expect_frame(client);
        assert!(!frame.payload.to_string().contains(secret));
        assert!(!format!("{frame:?}").contains(secret));
        if frame.kind == EnvelopeKind::Update
            && frame.name == ENVIRONMENT_STREAM
            && frame.payload["part"] == PART_LOCAL_AGENT_SETTINGS
        {
            return frame;
        }
    }
}

fn assert_store_and_home_clean(home: &Path, secrets: &[&str]) {
    let store = Store::open(state_home::database_path(home)).expect("open store");
    let events = store
        .read_events(&EventFilter::default())
        .expect("read events");
    let records = store.command_records().expect("read command records");
    for secret in secrets {
        for event in &events {
            assert!(!event.payload.contains(secret));
        }
        for record in &records {
            if let Some(reply) = &record.reply_text {
                assert!(!reply.contains(secret));
            }
        }
        assert!(files_containing(home, secret).is_empty());
    }
    assert_eq!(
        read_value_record(home, LOCAL_PROVIDER_ID, SECRET_VAR).expect("read"),
        None
    );
    assert_eq!(
        read_value_record(home, LOCAL_PROVIDER_ID, "RENAMED_VAR").expect("read renamed"),
        None
    );
}

async fn start_ready_rig_with_busy_timeout(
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
    wait_check_finished_at(&handle, ready_check_support::BASE_MILLIS).await;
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

async fn wait_report_digest(report: &Path, expected: &str) {
    let deadline = Instant::now() + WAIT_TIMEOUT;
    loop {
        if fs::read_to_string(report).ok().as_deref() == Some(expected) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for agent digest {expected}"
        );
        tokio::time::sleep(POLL_INTERVAL).await;
    }
}

fn advance_clock_ms(rig: &ready_check_support::ReadyRig) -> i64 {
    rig.clock.advance_seconds(1);
    rig.clock.now().expect("clock now").unix_millis
}

async fn wait_check_finished_at(handle: &ReadyCheckHandle, expected_ms: i64) {
    let deadline = Instant::now() + WAIT_TIMEOUT;
    while handle
        .status()
        .last_check_finished_ms
        .is_none_or(|finished| finished < expected_ms)
    {
        assert!(Instant::now() < deadline, "timed out waiting for check");
        tokio::time::sleep(POLL_INTERVAL).await;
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
