pub mod assertions;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use raktar_launch::ServerReport;
use raktar_store::test_support::{durable_state_snapshot, execute_sql_fixture};
use raktar_wire::{Envelope, EnvelopeKind, encode_socket};
use serde_json::{Value, json};

use crate::common::http::{Response, issue_pass, request, send_command, start_session};
use crate::common::stop_output::register_port_secret;
use crate::common::ws::{Handshake, WebSocketClient, WsRead, connect};
use crate::common::{
    ProcessOutput, ServerProcess, TempHome, WAIT_TIMEOUT, derive_token, free_loopback_port,
    parse_logs, spawn_ready_reports_in_folder_with_env, unique_secret,
};
use crate::engine_support::fake_agent_path;
use raktar_server::state_home;

pub const HOST: &str = "127.0.0.1";
pub const CARD_PATH: &str = "/v1/environment/card";
pub const ENVIRONMENT_STREAM: &str = "environment";
pub const CATALOG_STREAM: &str = "catalog";
pub const THREAD_STREAM: &str = "thread";
pub const VALUE_RECORDS_DIR: &str = "sensitive-values";
pub const IDENTITY_FILE_NAME: &str = "environment-identity";
pub const STATE_SQL_FILE_NAME: &str = "state.sql";
pub const WORKSPACE_DIR_NAME: &str = "workspace";
pub const WORKSPACE_PLACEHOLDER: &str = "__RAKTAR_FIXTURE_WORKSPACE__";

pub const V0_1_0_FIXTURE_DIR: &str = "tests/fixtures/v0_1_0";
pub const V0_1_0_IDENTITY: &str = "932b5a73-e3ee-44e4-ba10-e7fdf900cc29";
pub const V0_1_0_DISPLAY_NAME: &str = "Sample v0.1.0 Environment";

pub const MAIN_98E8_FIXTURE_DIR: &str = "tests/fixtures/main_98e89cee";
pub const MAIN_98E8_IDENTITY: &str = "fca5c6cb-fcbb-4dff-a6d9-d0195a7256da";
pub const MAIN_98E8_DISPLAY_NAME: &str = "Sample 98e89cee Environment";
pub const MAIN_98E8_AGENT_NAME: &str = "Sample Local Agent";
pub const MAIN_98E8_AGENT_BIN: &str = "raktar-fake-agent";
pub const MAIN_98E8_MODEL_ID: &str = "sample-model";
pub const MAIN_98E8_PROJECT_ID: &str = "project-fixture-98e8";
pub const MAIN_98E8_PROJECT_TITLE: &str = "Sample Fixture Project";
pub const MAIN_98E8_THREAD_ID: &str = "thread-fixture-98e8";
pub const MAIN_98E8_THREAD_TITLE: &str = "Sample Fixture Thread";
pub const MAIN_98E8_PLAIN_VAR: &str = "SAMPLE_MODE";
pub const MAIN_98E8_PLAIN_VALUE: &str = "fixture";
pub const MAIN_98E8_SECRET_VAR: &str = "SAMPLE_AGENT_SECRET";
pub const MAIN_98E8_SECRET_VALUE: &str = "fixture-secret-value-692";
pub const MAIN_98E8_AGENT_ARGS: [&str; 5] = [
    "--models",
    "sample-model=Sample Model",
    "--turn-script",
    "end-turn",
    "--load-session",
];
pub const MAIN_98E8_MESSAGES: [(&str, &str); 4] = [
    ("user", "First message from 98e89cee."),
    ("assistant", "Done."),
    ("user", "Second message from 98e89cee."),
    ("assistant", "Done."),
];

pub const EXPECTED_MIGRATION_HEAD: i64 = 5;
pub const EXPECTED_SCHEMA_ROWS: [&str; 5] = [
    "I:1 | T:initial schema",
    "I:2 | T:event and command indexes",
    "I:3 | T:follow-up actions",
    "I:4 | T:data migrations",
    "I:5 | T:read model thread and place",
];
pub const EXPECTED_DATA_MIGRATIONS: [&str; 3] = [
    "T:provider-driver-default-v1",
    "T:sensitive-value-records-v1",
    "T:thread-catalog-row-v1",
];
pub const SETTINGS_REJECTED_EVENT: &str = "settings_file_rejected";
pub const ERROR_LOG_LEVEL: &str = "ERROR";
pub const HTTP_OK: u16 = 200;

const ENV_LOG_POLL_INTERVAL: Duration = Duration::from_millis(20);
const LOG_ENV_NAME_FLAG: &str = "--log-env-name";
const LOG_ENV_FILE_FLAG: &str = "--log-env-file";

pub struct StartedServer {
    pub process: ServerProcess,
    pub port: u16,
    pub startup_token: String,
    pub reports: Vec<ServerReport>,
    pub readiness_line: String,
}

pub struct TrafficRecorder {
    http_bodies: Vec<String>,
    ws_frames: Vec<String>,
}

impl TrafficRecorder {
    pub fn new() -> Self {
        Self {
            http_bodies: Vec::new(),
            ws_frames: Vec::new(),
        }
    }

    pub fn record_http(&mut self, response: &Response) {
        self.http_bodies
            .push(String::from_utf8_lossy(&response.body).into_owned());
    }

    pub fn record_frame(&mut self, frame: &Envelope) {
        let bytes = encode_socket(frame).expect("encode received frame");
        self.ws_frames
            .push(String::from_utf8_lossy(&bytes).into_owned());
    }

    pub fn start_session(&mut self, port: u16, startup_token: &str) -> String {
        let response = start_session(port, startup_token);
        self.record_http(&response);
        assert_eq!(response.status, HTTP_OK);
        response.json()["payload"]["session_token"]
            .as_str()
            .expect("session token")
            .to_string()
    }

    pub fn get_card(&mut self, port: u16) -> Value {
        let response = request(port, "GET", CARD_PATH, &[], None);
        self.record_http(&response);
        assert_eq!(response.status, HTTP_OK);
        response.json()["payload"].clone()
    }

    pub fn send_command(
        &mut self,
        port: u16,
        session: &str,
        command_id: &str,
        name: &str,
        payload: Value,
    ) -> Value {
        let response = send_command(port, session, command_id, name, payload);
        self.record_http(&response);
        assert_eq!(
            response.status,
            HTTP_OK,
            "{name} failed: {}",
            String::from_utf8_lossy(&response.body)
        );
        response.json()
    }

    pub fn open_socket(&mut self, port: u16, session: &str) -> WebSocketClient {
        let response = issue_pass(port, session);
        self.record_http(&response);
        assert_eq!(response.status, HTTP_OK);
        let pass = response.json()["payload"]["pass"]
            .as_str()
            .expect("connection pass")
            .to_string();
        register_port_secret(port, &pass);
        match connect(port, &format!("/v1/socket?pass={pass}")) {
            Handshake::Open(client) => client,
            Handshake::Rejected(response) => {
                self.record_http(&response);
                panic!("socket rejected with status {}", response.status);
            }
        }
    }

    pub fn subscribe_snapshot(
        &mut self,
        client: &mut WebSocketClient,
        sub_id: &str,
        stream: &str,
        payload: Value,
    ) -> Value {
        client.send_envelope(EnvelopeKind::Subscribe, Some(sub_id), stream, payload);
        let frame = self.wait_for_frame(client, &format!("{stream} snapshot"), |env| {
            env.kind == EnvelopeKind::Snapshot && env.id.as_deref() == Some(sub_id)
        });
        frame.payload
    }

    pub fn wait_for_frame<F>(
        &mut self,
        client: &mut WebSocketClient,
        label: &str,
        mut pred: F,
    ) -> Envelope
    where
        F: FnMut(&Envelope) -> bool,
    {
        let deadline = Instant::now() + WAIT_TIMEOUT;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            assert!(!remaining.is_zero(), "timed out waiting for {label}");
            match client.recv(remaining) {
                WsRead::Frame(frame) => {
                    self.record_frame(&frame);
                    if pred(&frame) {
                        return frame;
                    }
                }
                WsRead::Closed => panic!("socket closed while waiting for {label}"),
                WsRead::Timeout => panic!("timed out waiting for {label}"),
            }
        }
    }

    pub fn assert_no_secret(&self, secret: &str) {
        for body in &self.http_bodies {
            assert!(!body.contains(secret), "secret leaked in HTTP response");
        }
        for frame in &self.ws_frames {
            assert!(!frame.contains(secret), "secret leaked in WebSocket frame");
        }
    }
}

pub fn fixture_root(relative: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(relative)
}

pub fn load_v0_1_0_fixture(home: &TempHome) {
    let fixture = fixture_root(V0_1_0_FIXTURE_DIR);
    copy_identity_file(&fixture, &home.path);
    let sql = fs::read_to_string(fixture.join(STATE_SQL_FILE_NAME)).expect("read v0.1.0 sql");
    let db_path = state_home::database_path(&home.path);
    execute_sql_fixture(&db_path, &sql).expect("load v0.1.0 fixture sql");
}

pub fn load_main_98e89cee_fixture(home: &TempHome) -> PathBuf {
    let fixture = fixture_root(MAIN_98E8_FIXTURE_DIR);
    let workspace = home.path.join(WORKSPACE_DIR_NAME);
    fs::create_dir_all(&workspace).expect("create fixture workspace");
    let workspace_text = workspace.to_string_lossy();
    let escaped = escape_json_string(workspace_text.as_ref());
    let sql_template =
        fs::read_to_string(fixture.join(STATE_SQL_FILE_NAME)).expect("read 98e89cee sql");
    let sql = sql_template.replace(WORKSPACE_PLACEHOLDER, &escaped);
    let db_path = state_home::database_path(&home.path);
    execute_sql_fixture(&db_path, &sql).expect("load 98e89cee fixture sql");
    copy_identity_file(&fixture, &home.path);
    copy_dir_recursive(
        &fixture.join(VALUE_RECORDS_DIR),
        &home.path.join(VALUE_RECORDS_DIR),
    );
    workspace
}

fn copy_identity_file(fixture_dir: &Path, home_dir: &Path) {
    fs::copy(
        fixture_dir.join(IDENTITY_FILE_NAME),
        home_dir.join(IDENTITY_FILE_NAME),
    )
    .expect("copy environment identity");
}

fn escape_json_string(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\'', "''")
}

fn copy_dir_recursive(source: &Path, target: &Path) {
    fs::create_dir_all(target).expect("create target folder");
    let entries = fs::read_dir(source).expect("read source folder");
    for entry in entries {
        let entry = entry.expect("read folder entry");
        let source_path = entry.path();
        let target_path = target.join(entry.file_name());
        if source_path.is_dir() {
            copy_dir_recursive(&source_path, &target_path);
        } else {
            fs::copy(&source_path, &target_path).expect("copy fixture file");
        }
    }
}

pub fn snapshot_dir_tree(root: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut files = BTreeMap::new();
    collect_dir_tree(root, root, &mut files);
    files
}

fn collect_dir_tree(root: &Path, current: &Path, files: &mut BTreeMap<String, Vec<u8>>) {
    let entries = fs::read_dir(current).expect("read snapshot folder");
    for entry in entries {
        let path = entry.expect("read snapshot entry").path();
        if path.is_dir() {
            collect_dir_tree(root, &path, files);
        } else {
            let relative = path
                .strip_prefix(root)
                .expect("strip root prefix")
                .to_string_lossy()
                .replace('\\', "/");
            let bytes = fs::read(&path).expect("read snapshot file");
            files.insert(relative, bytes);
        }
    }
}

pub fn path_with_fake_agent() -> String {
    let binary = fake_agent_path();
    let folder = binary.parent().expect("fake agent parent folder");
    let mut paths = vec![folder.to_path_buf()];
    if let Some(existing) = std::env::var_os("PATH") {
        paths.extend(std::env::split_paths(&existing));
    }
    std::env::join_paths(paths)
        .expect("join PATH entries")
        .into_string()
        .expect("PATH is UTF-8")
}

pub fn start_server(
    home: &TempHome,
    folder: Option<&Path>,
    env: &[(&str, &str)],
    secret_to_register: Option<&str>,
) -> StartedServer {
    let port = free_loopback_port(HOST);
    let startup_secret = unique_secret("upgrade-data-secret");
    let startup_token = derive_token(&startup_secret);
    let (process, reports, readiness_line) = spawn_ready_reports_in_folder_with_env(
        &home.path,
        folder,
        HOST,
        port,
        &startup_secret,
        &startup_token,
        env,
    );
    if let Some(secret) = secret_to_register {
        process.register_secret(secret);
    }
    let port = process.port();
    StartedServer {
        process,
        port,
        startup_token,
        reports,
        readiness_line,
    }
}

pub fn stop_and_check_logs(process: ServerProcess) -> ProcessOutput {
    let output = process.stop_in_order_expect_zero(WAIT_TIMEOUT);
    assert_clean_logs(&output.stderr);
    output
}

pub fn assert_clean_logs(stderr: &[String]) {
    let logs = parse_logs(stderr);
    let rejected = logs
        .iter()
        .filter(|entry| entry["event"] == SETTINGS_REJECTED_EVENT)
        .count();
    let errors = logs
        .iter()
        .filter(|entry| entry["level"] == ERROR_LOG_LEVEL)
        .count();
    assert_eq!(rejected, 0, "unexpected settings_file_rejected event");
    assert_eq!(errors, 0, "unexpected ERROR log event");
}

pub fn assert_no_secret_in_run(
    secret: &str,
    recorder: &TrafficRecorder,
    reports: &[ServerReport],
    readiness_line: &str,
    output: &ProcessOutput,
    db_snapshot: &str,
) {
    recorder.assert_no_secret(secret);
    let reports_text = format!("{reports:?}");
    assert!(!reports_text.contains(secret), "secret leaked in reports");
    assert!(
        !readiness_line.contains(secret),
        "secret leaked in readiness line"
    );
    for line in &output.stdout {
        assert!(!line.contains(secret), "secret leaked in stdout");
    }
    for line in &output.stderr {
        assert!(!line.contains(secret), "secret leaked in stderr");
    }
    assert!(
        !db_snapshot.contains(secret),
        "secret leaked in durable database snapshot"
    );
}

pub fn db_snapshot(home: &TempHome) -> String {
    let db_path = state_home::database_path(&home.path);
    durable_state_snapshot(&db_path).expect("read durable state snapshot")
}

pub fn read_identity_bytes(home: &TempHome) -> Vec<u8> {
    fs::read(home.path.join(IDENTITY_FILE_NAME)).expect("read environment identity bytes")
}

pub fn agent_settings_with_env_log(env_log_path: &Path) -> Value {
    let mut args: Vec<String> = MAIN_98E8_AGENT_ARGS
        .iter()
        .map(|arg| (*arg).to_string())
        .collect();
    args.push(LOG_ENV_NAME_FLAG.to_string());
    args.push(MAIN_98E8_SECRET_VAR.to_string());
    args.push(LOG_ENV_FILE_FLAG.to_string());
    args.push(env_log_path.to_string_lossy().into_owned());
    json!({
        "enabled": true,
        "display_name": MAIN_98E8_AGENT_NAME,
        "executable": MAIN_98E8_AGENT_BIN,
        "arguments": args,
        "environment_variables": [
            {
                "name": MAIN_98E8_PLAIN_VAR,
                "value": MAIN_98E8_PLAIN_VALUE,
                "sensitive": false,
            },
            {
                "name": MAIN_98E8_SECRET_VAR,
                "value": "",
                "sensitive": true,
                "redacted": true,
            },
        ],
    })
}

pub fn wait_for_env_log_line(path: &Path) -> String {
    let deadline = Instant::now() + WAIT_TIMEOUT;
    loop {
        if let Ok(text) = fs::read_to_string(path)
            && text.contains('\n')
        {
            return text;
        }
        assert!(Instant::now() < deadline, "timed out waiting for env log");
        std::thread::sleep(ENV_LOG_POLL_INTERVAL);
    }
}
