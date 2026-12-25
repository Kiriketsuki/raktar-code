mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use common::http::{request, send_command, start_session};
use common::rig::{Rig, TestClock, token_for_seconds};
use common::{
    QUIET_WAIT, TempHome, WAIT_TIMEOUT, derive_token, free_loopback_port, parse_logs,
    state_home_contains, unique_secret,
};
use raktar_core::DISPLAY_NAME_LIMIT;
use raktar_launch::{
    MIGRATION_FINISH_STATE, MIGRATION_START_STATE, MIGRATION_STEP_STATE, ServerReport,
};
use raktar_messages::{VALUE_VERSION, Value, write};
use raktar_server::machine_name::{MachineNameLookup, MachinePlatform, QueryOutcome, WslInfo};
use raktar_server::profile::{
    build_environment_profile_with_display_name, install_machine_name_override,
};
use raktar_server::state_home;
use raktar_store::{CommandStatus, CommitRequest, ReadModelChange, Store, TargetKind};
use raktar_wire::{ENVIRONMENT_CARD_REQUEST, SERVER_SETTINGS_SAVE};
use serde_json::json;

#[test]
fn a12_launch_secrets_never_appear_in_output_or_profile() {
    let home = TempHome::new("a12");
    let port = free_loopback_port("127.0.0.1");
    let secret = unique_secret("SUPER-SECRET-VALUE");
    let token = derive_token(&secret);
    let (process, _, readiness) =
        common::spawn_ready_reports(&home.path, "127.0.0.1", port, &secret, &token);
    common::assert_ready_line(&readiness);
    let ready_log = process.wait_for_stderr_line("server_ready", WAIT_TIMEOUT);
    assert!(!readiness.contains(&secret));
    assert!(!readiness.contains(&token));

    let profile =
        build_environment_profile_with_display_name(&home.path, None).expect("build profile");
    let profile_json = serde_json::to_string(&profile).expect("serialize profile");
    assert_eq!(
        profile.environment_identity,
        common::read_identity(&home.path)
    );
    assert!(!profile.display_name.is_empty());
    assert_eq!(profile.platform.os, std::env::consts::OS);
    assert_eq!(profile.platform.architecture, std::env::consts::ARCH);
    assert_eq!(profile.server_version, env!("CARGO_PKG_VERSION"));
    assert_eq!(profile.protocol_version, 1);
    assert_eq!(profile.migration_head, Some(5));
    assert!(!profile_json.contains(&secret));
    assert!(!profile_json.contains(&token));

    let output = process.finish();
    assert!(!state_home_contains(&home.path, &secret));
    assert!(!state_home_contains(&home.path, &token));
    assert!(
        output.stdout.is_empty(),
        "extra stdout: {:?}",
        output.stdout
    );
    let mut stderr_lines = vec![ready_log];
    stderr_lines.extend(output.stderr);
    assert_logs_redact(&stderr_lines, &secret, &token);
}

fn assert_logs_redact(lines: &[String], secret: &str, token: &str) {
    for line in lines {
        assert!(!line.contains(secret), "secret in stderr: {line}");
        assert!(!line.contains(token), "token in stderr: {line}");
    }
    let logs = parse_logs(lines);
    for log in &logs {
        assert!(log.get("timestamp").is_some(), "missing timestamp: {log}");
        assert!(log.get("level").is_some(), "missing level: {log}");
        assert_eq!(log["component"], "server");
        assert!(log.get("event").is_some(), "missing event: {log}");
        assert!(
            log.get("environment_identity").is_some(),
            "missing identity: {log}"
        );
    }
}

#[test]
fn a14_readiness_report_is_one_line_on_stdout() {
    let home = TempHome::new("a14");
    let port = free_loopback_port("127.0.0.1");
    let secret = unique_secret("observe-a14");
    let token = derive_token(&secret);
    let (mut process, reports, readiness) =
        common::spawn_ready_reports(&home.path, "127.0.0.1", port, &secret, &token);
    common::assert_ready_line(&readiness);
    assert_eq!(
        reports.len(),
        2,
        "fresh state home must send start and finish only"
    );
    assert_migration_start(&reports[0]);
    assert_migration_finish(&reports[1]);
    assert!(process.is_running());
    let extra = process.wait_for_stdout_line(QUIET_WAIT);
    assert!(extra.is_err(), "unexpected extra stdout line: {extra:?}");
    let output = process.finish();
    assert!(
        output.stdout.is_empty(),
        "extra stdout: {:?}",
        output.stdout
    );
    // The finish kill ends the server by signal on Unix, so it has no exit code.
    #[cfg(windows)]
    assert!(output.exit_code.is_some());
    #[cfg(unix)]
    assert!(output.exit_code.is_none());
}

#[test]
fn a21_pending_migrations_send_start_step_and_finish_reports() {
    let home = TempHome::new("a21-pending");
    let db_path = state_home::database_path(&home.path);
    assert_eq!(
        Store::open(&db_path)
            .expect("create schema")
            .schema_version(),
        5
    );
    rollback_database_to_schema_one(&db_path);
    let port = free_loopback_port("127.0.0.1");
    let secret = unique_secret("observe-a21");
    let token = derive_token(&secret);
    let (process, reports, readiness) =
        common::spawn_ready_reports(&home.path, "127.0.0.1", port, &secret, &token);
    common::assert_ready_line(&readiness);
    assert_eq!(reports.len(), 6, "unexpected reports: {reports:?}");
    assert_migration_start(&reports[0]);
    assert_migration_step(&reports[1], 1, 4, false);
    assert_migration_step(&reports[2], 2, 4, false);
    assert_migration_step(&reports[3], 3, 4, false);
    assert_migration_step(&reports[4], 4, 4, false);
    assert_migration_finish(&reports[5]);
    let extra = process.wait_for_stdout_line(QUIET_WAIT);
    assert!(extra.is_err(), "unexpected extra stdout line: {extra:?}");
    let output = process.finish();
    assert!(
        output.stdout.is_empty(),
        "extra stdout: {:?}",
        output.stdout
    );
}

fn assert_migration_start(report: &ServerReport) {
    match report {
        ServerReport::MigrationStart(report) => {
            assert_eq!(report.protocol_version, 1);
            assert_eq!(report.state, MIGRATION_START_STATE);
        }
        other => panic!("expected migration start report, got {other:?}"),
    }
}

fn assert_migration_step(
    report: &ServerReport,
    step_number: u32,
    step_count: u32,
    long_step: bool,
) {
    match report {
        ServerReport::MigrationStep(report) => {
            assert_eq!(report.protocol_version, 1);
            assert_eq!(report.state, MIGRATION_STEP_STATE);
            assert_eq!(report.step_number, step_number);
            assert_eq!(report.step_count, step_count);
            assert_eq!(report.long_step, long_step);
        }
        other => panic!("expected migration step report, got {other:?}"),
    }
}

fn assert_migration_finish(report: &ServerReport) {
    match report {
        ServerReport::MigrationFinish(report) => {
            assert_eq!(report.protocol_version, 1);
            assert_eq!(report.state, MIGRATION_FINISH_STATE);
        }
        other => panic!("expected migration finish report, got {other:?}"),
    }
}

fn rollback_database_to_schema_one(db_path: &Path) {
    let connection = rusqlite::Connection::open(db_path).expect("raw open");
    connection
        .execute_batch(
            "DROP INDEX events_stream_seq; DROP INDEX events_type_seq; DROP INDEX events_command_id_seq; DROP INDEX command_records_target; DROP INDEX read_models_thread_place; ALTER TABLE read_models DROP COLUMN place; ALTER TABLE read_models DROP COLUMN thread_id; DROP TABLE follow_up_actions; DROP TABLE data_migrations; DELETE FROM schema_migrations WHERE version >= 2;",
        )
        .expect("roll back to schema one");
}

#[test]
fn profile_reflects_current_settings_each_read() {
    let home = TempHome::new("profile");
    let identity = raktar_server::identity::load_or_create_environment_identity(&home.path)
        .expect("create identity");
    let db_path = state_home::database_path(&home.path);
    {
        let mut store = Store::open(&db_path).expect("open store");
        let first =
            build_environment_profile_with_display_name(&home.path, None).expect("first profile");
        assert_eq!(first.environment_identity, identity);
        assert_eq!(first.migration_head, Some(5));
        assert_ne!(first.display_name, "First name");
        set_display_name(&mut store, "cmd-1", "First name");
        let second = build_environment_profile_with_display_name(&home.path, Some("First name"))
            .expect("second profile");
        assert_eq!(second.display_name, "First name");
        set_display_name(&mut store, "cmd-2", "Second name");
        let third = build_environment_profile_with_display_name(&home.path, Some("Second name"))
            .expect("third profile");
        assert_eq!(third.display_name, "Second name");
    }
    fs::remove_file(&db_path).expect("remove database");
    fs::create_dir(&db_path).expect("block database path");
    let unreadable = build_environment_profile_with_display_name(&home.path, None)
        .expect("profile without database");
    assert_eq!(unreadable.migration_head, None);
    assert_eq!(unreadable.environment_identity, identity);
    assert!(!unreadable.display_name.is_empty());
}

fn set_display_name(store: &mut Store, command_id: &str, display_name: &str) {
    let payload = Value::Record(vec![(
        "display_name".to_string(),
        Value::Text(display_name.to_string()),
    )]);
    let record_text = write(&payload, VALUE_VERSION).expect("encode display name");
    let request = CommitRequest {
        command_id: command_id.to_string(),
        target_kind: TargetKind::Project,
        target: "environment".to_string(),
        target_stream: "environment".to_string(),
        command_name: SERVER_SETTINGS_SAVE.to_string(),
        accepted_at: 1,
        status: CommandStatus::Accepted,
        error: None,
        reply_text: None,
        events: Vec::new(),
        read_model_changes: vec![ReadModelChange::Put {
            kind: raktar_core::ENVIRONMENT_SETTING_KIND.to_string(),
            key: raktar_core::DISPLAY_NAME_KEY.to_string(),
            record_text,
            thread_id: None,
            place: None,
        }],
        queued_actions: Vec::new(),
    };
    store.commit(request).expect("commit display name");
}

const CARD_PATH: &str = "/v1/environment/card";
const ROUTE_BASE_SECONDS: i64 = 1_798_761_600;
const ROUTE_WSL_HOST: &str = "dev-workstation";
const ROUTE_WSL_DISTRO: &str = "Ubuntu";
const ROUTE_EXPECTED_MACHINE_NAME: &str = "dev-workstation (WSL: Ubuntu)";
const ROUTE_SAVED_DISPLAY_NAME: &str = "Desk Primary";

struct FakeWslLookup;

impl MachineNameLookup for FakeWslLookup {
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
        QueryOutcome::Value(ROUTE_WSL_HOST.to_string())
    }

    fn wsl_info(&self) -> WslInfo {
        WslInfo::Wsl {
            distribution: Some(ROUTE_WSL_DISTRO.to_string()),
        }
    }

    fn start_folder(&self) -> Option<PathBuf> {
        None
    }
}

fn read_card_display_name(port: u16) -> String {
    let response = request(port, "GET", CARD_PATH, &[], None);
    assert_eq!(response.status, 200);
    let envelope = response.json();
    assert_eq!(envelope["kind"], "reply");
    assert_eq!(envelope["name"], ENVIRONMENT_CARD_REQUEST);
    envelope["payload"]["display_name"]
        .as_str()
        .expect("card display name")
        .to_string()
}

fn route_session_token(port: u16) -> String {
    let response = start_session(port, &token_for_seconds(ROUTE_BASE_SECONDS));
    assert_eq!(response.status, 200);
    response.json()["payload"]["session_token"]
        .as_str()
        .expect("session token")
        .to_string()
}

fn save_display_name_route(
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
async fn a29_b14_b15_b49_b41_b42_b43_environment_card_shows_machine_name_then_saved_name() {
    let clock = TestClock::new(ROUTE_BASE_SECONDS);
    let rig = Rig::spawn("card-machine-name", Arc::clone(&clock))
        .await
        .ready()
        .await;
    let _override_guard = install_machine_name_override(&rig.home.path, Arc::new(FakeWslLookup));
    assert_eq!(
        read_card_display_name(rig.port),
        ROUTE_EXPECTED_MACHINE_NAME
    );

    let session = route_session_token(rig.port);
    let padded = format!("  {ROUTE_SAVED_DISPLAY_NAME}  ");
    let saved = save_display_name_route(rig.port, &session, "cmd-save-name", &padded);
    assert_eq!(saved.status, 200);
    assert_eq!(read_card_display_name(rig.port), ROUTE_SAVED_DISPLAY_NAME);

    let too_long = "a".repeat(DISPLAY_NAME_LIMIT + 1);
    let rejected = save_display_name_route(rig.port, &session, "cmd-too-long", &too_long);
    assert_eq!(rejected.status, 400);
    assert_eq!(rejected.json()["payload"]["tag"], "invalid-request");
    assert_eq!(read_card_display_name(rig.port), ROUTE_SAVED_DISPLAY_NAME);

    let cleared = save_display_name_route(rig.port, &session, "cmd-clear-name", "   ");
    assert_eq!(cleared.status, 200);
    assert_eq!(
        read_card_display_name(rig.port),
        ROUTE_EXPECTED_MACHINE_NAME
    );
    rig.shutdown().await;
}
