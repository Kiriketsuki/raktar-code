mod common;

use std::fs;
use std::sync::{Arc, Barrier};
use std::thread;

use common::{
    TempHome, WAIT_TIMEOUT, derive_token, free_loopback_port, launch_line, owner_record,
    parse_logs, read_identity, spawn_exit, spawn_exit_once, spawn_ready, spawn_ready_with_token,
    spawn_server, spawn_with_secret, unique_secret,
};
use raktar_core::{
    DISPLAY_NAME_KEY, ENVIRONMENT_SETTING_KIND, LOCAL_PROVIDER_ID, PROVIDER_NOT_CONFIGURED_MESSAGE,
    PROVIDER_RECORD_KIND, decode_stored_provider_record,
};
use raktar_launch::{MAX_LAUNCH_MESSAGE_BYTES, MIN_STARTUP_SECRET_LENGTH};
use raktar_messages::{ProviderStatus, SignInStatus};
use raktar_server::error::{
    EXIT_INCOMPATIBLE_DATABASE, EXIT_OWNED_STATE_HOME, EXIT_STARTUP_FAILURE,
};
use raktar_server::state_home;
use raktar_store::Store;

#[test]
fn a1_second_server_refuses_owned_state_home() {
    let home = TempHome::new("a1");
    let port = free_loopback_port("127.0.0.1");
    let mut owner = spawn_ready(&home.path, "127.0.0.1", port);
    let port = owner.port();
    let owner_id = owner.id();
    let mut second = spawn_with_secret(&home.path, "127.0.0.1", port);
    let status = second.wait_exit(WAIT_TIMEOUT).expect("second server exits");
    assert_eq!(status.code(), Some(i32::from(EXIT_OWNED_STATE_HOME)));
    let output = second.finish();
    assert!(output.stdout.is_empty());
    let logs = parse_logs(&output.stderr);
    let owned = logs
        .iter()
        .find(|log| log["error_tag"] == "owned-state-home")
        .expect("owned error log");
    assert_eq!(owned["owner_process_id"], owner_id);
    assert_eq!(owned["owner_port"], port);
    assert!(owner.is_running());
    let _ = owner.finish();
}

#[test]
fn a2_start_after_hard_kill_ignores_stale_owner_record() {
    let home = TempHome::new("a2");
    let port1 = free_loopback_port("127.0.0.1");
    let mut owner = spawn_ready(&home.path, "127.0.0.1", port1);
    let first_pid = owner.id();
    let identity = read_identity(&home.path);
    owner.hard_kill();
    let stale = owner_record(&home.path);
    assert_eq!(stale["process_id"], first_pid);
    let _ = owner.finish();

    let port2 = free_loopback_port("127.0.0.1");
    let next = spawn_ready(&home.path, "127.0.0.1", port2);
    let port2 = next.port();
    assert_ne!(next.id(), first_pid);
    assert_eq!(read_identity(&home.path), identity);
    let record = owner_record(&home.path);
    assert_eq!(record["process_id"], next.id());
    assert_eq!(record["port"], port2);
    let _ = next.finish();
}

#[test]
fn a3_identity_survives_port_and_host_change() {
    let home = TempHome::new("a3");
    let port1 = free_loopback_port("127.0.0.1");
    let first = spawn_ready(&home.path, "127.0.0.1", port1);
    let port1 = first.port();
    let identity = read_identity(&home.path);
    let first_record = owner_record(&home.path);
    assert_eq!(first_record["port"], port1);
    let _ = first.finish();

    let port2 = free_loopback_port("127.0.0.1");
    let second = spawn_ready(&home.path, "localhost", port2);
    let port2 = second.port();
    assert_eq!(read_identity(&home.path), identity);
    let second_record = owner_record(&home.path);
    assert_eq!(second_record["port"], port2);
    assert_eq!(second_record["process_id"], second.id());
    let _ = second.finish();
}

#[test]
fn a4_concurrent_first_initializers_keep_one_identity() {
    let home = TempHome::new("a4");
    let barrier = Arc::new(Barrier::new(2));
    let results: Vec<_> = (0..2)
        .map(|_| {
            let path = home.path.clone();
            let barrier = Arc::clone(&barrier);
            thread::spawn(move || {
                barrier.wait();
                raktar_server::identity::load_or_create_environment_identity(&path)
                    .expect("identity")
            })
        })
        .collect();
    let ids: Vec<String> = results
        .into_iter()
        .map(|handle| handle.join().expect("join initializer"))
        .collect();
    assert_eq!(ids[0], ids[1]);
    assert_eq!(read_identity(&home.path), ids[0]);
    let delayed = raktar_server::identity::load_or_create_environment_identity(&home.path)
        .expect("delayed initializer");
    assert_eq!(delayed, ids[0]);
    assert_eq!(read_identity(&home.path), ids[0]);
}

#[test]
fn a5_missing_identity_with_blocked_write_fails_with_identity_error() {
    let home = TempHome::new("a5");
    let port = free_loopback_port("127.0.0.1");
    let first = spawn_ready(&home.path, "127.0.0.1", port);
    let port = first.port();
    let _ = first.finish();
    let identity_path = home.path.join(state_home::IDENTITY_FILE_NAME);
    fs::remove_file(&identity_path).expect("remove identity");
    fs::create_dir(&identity_path).expect("block identity write");
    let (code, output) = spawn_exit(&home.path, "127.0.0.1", port);
    assert_eq!(code, Some(i32::from(EXIT_STARTUP_FAILURE)));
    assert!(output.stdout.is_empty());
    let logs = parse_logs(&output.stderr);
    let error = logs
        .iter()
        .find(|log| {
            log["message"]
                .as_str()
                .is_some_and(|text| text.to_lowercase().contains("identity"))
        })
        .expect("identity error log");
    assert!(
        error["error_tag"]
            .as_str()
            .is_some_and(|tag| tag.contains("identity"))
    );
}

#[test]
fn a6_incompatible_database_refuses_with_exit_11() {
    for versions in [vec![1_i64, 2, 3, 4, 5, 6], vec![2_i64]] {
        let home = TempHome::new("a6");
        write_schema_history(&state_home::database_path(&home.path), &versions);
        let port = free_loopback_port("127.0.0.1");
        let (code, output) = spawn_exit(&home.path, "127.0.0.1", port);
        assert_eq!(code, Some(i32::from(EXIT_INCOMPATIBLE_DATABASE)));
        assert!(output.stdout.is_empty());
        let logs = parse_logs(&output.stderr);
        assert!(
            logs.iter()
                .any(|log| log["error_tag"] == "incompatible-database")
        );
        assert!(!home.path.join(state_home::OWNER_RUNTIME_FILE_NAME).exists());
    }
}

#[test]
fn a6_listener_binds_before_migrations_run() {
    let home = TempHome::new("a6-bind");
    write_schema_history(&state_home::database_path(&home.path), &[1, 2, 3, 4, 5, 6]);
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("occupy port");
    let port = listener.local_addr().expect("local addr").port();
    let (code, output) = spawn_exit_once(&home.path, "127.0.0.1", port);
    assert_eq!(code, Some(i32::from(EXIT_STARTUP_FAILURE)));
    let logs = parse_logs(&output.stderr);
    assert!(
        logs.iter()
            .any(|log| log["error_tag"] == "listener-bind-failed")
    );
    drop(listener);
}

#[test]
fn b11_pending_migrations_run_before_readiness() {
    let home = TempHome::new("b11");
    let db_path = state_home::database_path(&home.path);
    assert_eq!(
        Store::open(&db_path)
            .expect("create schema")
            .schema_version(),
        5
    );
    {
        let connection = rusqlite::Connection::open(&db_path).expect("raw open");
        connection
            .execute_batch(
                "DROP INDEX events_stream_seq; DROP INDEX events_type_seq; DROP INDEX events_command_id_seq; DROP INDEX command_records_target; DROP INDEX read_models_thread_place; ALTER TABLE read_models DROP COLUMN place; ALTER TABLE read_models DROP COLUMN thread_id; DROP TABLE follow_up_actions; DROP TABLE data_migrations; DELETE FROM schema_migrations WHERE version >= 2;",
            )
            .expect("roll back to schema one");
    }
    let port = free_loopback_port("127.0.0.1");
    let process = spawn_ready(&home.path, "127.0.0.1", port);
    let connection = rusqlite::Connection::open(&db_path).expect("raw read");
    let versions: Vec<i64> = {
        let mut statement = connection
            .prepare("SELECT version FROM schema_migrations ORDER BY version ASC")
            .expect("prepare");
        let rows = statement.query_map([], |row| row.get(0)).expect("query");
        rows.collect::<Result<Vec<_>, _>>().expect("rows")
    };
    assert_eq!(versions, vec![1, 2, 3, 4, 5]);
    let _ = process.finish();
}

#[test]
fn a18_malformed_launch_message_exits_before_readiness() {
    let home = TempHome::new("a18-malformed");
    let port = free_loopback_port("127.0.0.1");
    let secret = unique_secret("a18-secret");
    let token = derive_token(&secret);
    let too_large = format!("{}\n", "x".repeat(MAX_LAUNCH_MESSAGE_BYTES + 1));
    let missing_field = "{}\n".to_string();
    let bad_port = launch_line(&home.path, "127.0.0.1", 0, &secret, &token);
    let bad_host = launch_line(&home.path, "not an address", port, &secret, &token);
    let wrong_type = launch_line(&home.path, "127.0.0.1", port, &secret, &token)
        .replace(&format!("\"port\":{port}"), "\"port\":\"not-a-number\"");
    for input in [
        "not json\n".to_string(),
        missing_field,
        bad_port,
        bad_host,
        wrong_type,
        too_large,
    ] {
        let mut process = spawn_server(Some(&input), &[]);
        let status = process.wait_exit(WAIT_TIMEOUT).expect("server exits");
        assert_eq!(status.code(), Some(i32::from(EXIT_STARTUP_FAILURE)));
        let output = process.finish();
        assert!(output.stdout.is_empty());
        let logs = parse_logs(&output.stderr);
        assert!(logs.iter().any(|log| {
            log["error_tag"]
                .as_str()
                .is_some_and(|tag| tag.contains("launch"))
        }));
        assert!(!home.path.join(state_home::IDENTITY_FILE_NAME).exists());
        assert!(!home.path.join(state_home::STATE_DB_FILE_NAME).exists());
    }
}

#[test]
fn a18_missing_stream_starts_with_defaults_without_readiness() {
    let base = TempHome::new("a18-defaults");
    let key = default_home_env_key();
    let value = base.path.to_str().expect("base path text");
    let process = spawn_server(None, &[(key, value)]);
    let ready_log = process.wait_for_stderr_line("server_ready", WAIT_TIMEOUT);
    let log: serde_json::Value = serde_json::from_str(&ready_log).expect("ready log json");
    assert_eq!(log["readiness_report"], false);
    let stdout = process.wait_for_stdout_line(common::QUIET_WAIT);
    assert!(stdout.is_err(), "unexpected stdout: {stdout:?}");
    let default_home = base.path.join(state_home::DEFAULT_STATE_HOME_FOLDER);
    assert!(default_home.join(state_home::IDENTITY_FILE_NAME).is_file());
    let record = owner_record(&default_home);
    assert_eq!(record["process_id"], process.id());
    assert!(record["port"].as_u64().is_some_and(|port| port > 0));
    let _ = process.finish();
}

#[test]
fn a20_refuses_non_loopback_bind_host() {
    for host in ["0.0.0.0", "192.168.1.10"] {
        let home = TempHome::new("non-loopback");
        let port = free_loopback_port("127.0.0.1");
        let secret = unique_secret("host-secret");
        let token = derive_token(&secret);
        let message = launch_line(&home.path, host, port, &secret, &token);
        let mut process = spawn_server(Some(&message), &[]);
        let status = process.wait_exit(WAIT_TIMEOUT).expect("server exits");
        assert_eq!(status.code(), Some(i32::from(EXIT_STARTUP_FAILURE)));
        let output = process.finish();
        assert!(output.stdout.is_empty());
        let logs = parse_logs(&output.stderr);
        assert!(
            logs.iter()
                .any(|log| log["error_tag"] == "non-loopback-bind-host")
        );
        assert!(!home.path.join(state_home::IDENTITY_FILE_NAME).exists());
        assert!(!home.path.join(state_home::STATE_DB_FILE_NAME).exists());
    }
}

#[test]
fn a20_accepts_each_loopback_bind_host() {
    // macOS does not route 127.0.0.2 to loopback without an interface alias.
    let hosts: &[&str] = if cfg!(target_os = "macos") {
        &["127.0.0.1", "::1", "localhost"]
    } else {
        &["127.0.0.1", "127.0.0.2", "::1", "localhost"]
    };
    for &host in hosts {
        let home = TempHome::new("loopback");
        let endpoint = if host == "::1" { "::1" } else { host };
        let port = free_loopback_port(endpoint);
        let process = spawn_ready(&home.path, host, port);
        let port = process.port();
        if host == "localhost" {
            let address = std::net::SocketAddr::from(([127, 0, 0, 1], port));
            let stream = std::net::TcpStream::connect_timeout(&address, WAIT_TIMEOUT)
                .expect("localhost must bind 127.0.0.1");
            drop(stream);
        }
        let _ = process.finish();
    }
}

#[test]
fn hardening_refuses_short_startup_secret() {
    let short = "s".repeat(MIN_STARTUP_SECRET_LENGTH - 1);
    let home = TempHome::new("short-secret");
    let port = free_loopback_port("127.0.0.1");
    let message = launch_line(&home.path, "127.0.0.1", port, &short, &derive_token(&short));
    let mut process = spawn_server(Some(&message), &[]);
    let status = process.wait_exit(WAIT_TIMEOUT).expect("server exits");
    assert_eq!(status.code(), Some(i32::from(EXIT_STARTUP_FAILURE)));
    let output = process.finish();
    assert!(output.stdout.is_empty());
    let logs = parse_logs(&output.stderr);
    assert!(
        logs.iter()
            .any(|log| log["error_tag"] == "startup-secret-too-short")
    );
    assert!(!home.path.join(state_home::IDENTITY_FILE_NAME).exists());

    let exact = "s".repeat(MIN_STARTUP_SECRET_LENGTH);
    let home = TempHome::new("exact-secret");
    let port = free_loopback_port("127.0.0.1");
    let token = derive_token(&exact);
    let process = spawn_ready_with_token(&home.path, "127.0.0.1", port, &exact, &token);
    let _ = process.finish();
}

#[test]
fn a19_removed_lock_file_logs_warning() {
    let home = TempHome::new("a19");
    let port = free_loopback_port("127.0.0.1");
    let mut process = spawn_ready(&home.path, "127.0.0.1", port);
    let lock_path = home.path.join(state_home::LOCK_FILE_NAME);
    fs::remove_file(&lock_path).expect("remove lock file");
    let warning =
        process.wait_for_stderr_line("another server may share the state home", WAIT_TIMEOUT);
    let log: serde_json::Value = serde_json::from_str(&warning).expect("warning json");
    assert_eq!(log["level"], "ERROR");
    assert_eq!(log["error_tag"], "lock-file-changed");
    assert!(process.is_running());
    let _ = process.finish();
}

#[test]
fn b7_rejected_settings_file_start_publishes_warning_provider_record() {
    let home = TempHome::new("b7-rejected-start");
    let db_path = state_home::database_path(&home.path);
    drop(Store::open(&db_path).expect("schema"));
    {
        let connection = rusqlite::Connection::open(&db_path).expect("raw db");
        connection
            .execute(
                "INSERT INTO read_models (kind, \"key\", record_text) VALUES (?1, ?2, ?3)",
                rusqlite::params![ENVIRONMENT_SETTING_KIND, DISPLAY_NAME_KEY, "rkm1 1 broken"],
            )
            .expect("seed bad settings file");
    }
    let port = free_loopback_port("127.0.0.1");
    let process = spawn_ready(&home.path, "127.0.0.1", port);
    let connection = rusqlite::Connection::open(&db_path).expect("raw read");
    let stored: String = connection
        .query_row(
            "SELECT record_text FROM read_models WHERE kind = ?1 AND \"key\" = ?2",
            rusqlite::params![PROVIDER_RECORD_KIND, LOCAL_PROVIDER_ID],
            |row| row.get(0),
        )
        .expect("provider record row before readiness");
    let record = decode_stored_provider_record(&stored).expect("provider record decode");
    assert_eq!(record.status, ProviderStatus::Warning);
    assert!(!record.found);
    assert_eq!(
        record.message.as_deref(),
        Some(PROVIDER_NOT_CONFIGURED_MESSAGE)
    );
    assert_eq!(record.sign_in_status, SignInStatus::Unknown);
    let output = process.finish();
    let logs = parse_logs(&output.stderr);
    assert!(
        logs.iter()
            .any(|log| log["event"] == "settings_file_rejected")
    );
}

#[test]
fn b33_orderly_stop_exits_zero_and_removes_owner_record() {
    let home = TempHome::new("b33-orderly-stop");
    let port = free_loopback_port("127.0.0.1");
    let process = spawn_ready(&home.path, "127.0.0.1", port);
    let output = process.stop_in_order_expect_zero(WAIT_TIMEOUT);
    assert!(!home.path.join(state_home::OWNER_RUNTIME_FILE_NAME).exists());
    let logs = parse_logs(&output.stderr);
    assert!(logs.iter().any(|log| log["event"] == "server_stopped"));
}

#[test]
fn stop_failure_output_prints_logs_and_redacts_test_secrets() {
    let startup_secret = unique_secret("stop-print-secret");
    let startup_token = derive_token(&startup_secret);
    let session_token = "session-secret-token-value".to_string();
    let socket_pass = "socket-pass-secret-value".to_string();
    let secrets = vec![
        startup_secret.clone(),
        startup_token.clone(),
        session_token.clone(),
        socket_pass.clone(),
    ];
    let output = common::ProcessOutput {
        exit_code: Some(1),
        stdout: vec![format!("ready line {startup_token} {socket_pass}")],
        stderr: vec![
            format!("event with {startup_secret}"),
            format!("event with {session_token} and server_stop_forced"),
        ],
    };
    let nonzero = common::stop_output::format_stop_failure(
        &common::stop_output::StopFailureKind::ExitCode(1),
        &output,
        &secrets,
    );
    assert!(nonzero.contains("exit code 1 instead of 0"));
    assert!(nonzero.contains("server_stop_forced"));
    assert!(nonzero.contains("[redacted]"));
    assert!(!nonzero.contains(&startup_secret));
    assert!(!nonzero.contains(&startup_token));
    assert!(!nonzero.contains(&session_token));
    assert!(!nonzero.contains(&socket_pass));
    let timed_out = common::stop_output::format_stop_failure(
        &common::stop_output::StopFailureKind::TimedOut(WAIT_TIMEOUT),
        &output,
        &secrets,
    );
    assert!(timed_out.contains("did not stop in order"));
    assert!(timed_out.contains("server_stop_forced"));
    assert!(!timed_out.contains(&startup_secret));
    assert!(!timed_out.contains(&startup_token));
    assert!(!timed_out.contains(&session_token));
    assert!(!timed_out.contains(&socket_pass));
}

fn write_schema_history(path: &std::path::Path, versions: &[i64]) {
    raktar_store::test_support::write_schema_history(path, versions)
        .expect("write schema migration history");
}

fn default_home_env_key() -> &'static str {
    if cfg!(windows) {
        "LOCALAPPDATA"
    } else {
        "XDG_DATA_HOME"
    }
}
