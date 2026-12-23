mod common;

use std::any::Any;
use std::fs;
use std::net::TcpListener;
use std::panic::AssertUnwindSafe;

use common::{TempHome, free_loopback_port, owner_record, parse_logs, spawn_exit, spawn_ready};
use raktar_server::error::{EXIT_INCOMPATIBLE_DATABASE, EXIT_STARTUP_FAILURE};
use raktar_server::state_home;

#[test]
fn start_helper_panic_holds_exit_status_and_stderr_lines() {
    let home = TempHome::new("helper-panic");
    let identity_path = home.path.join(state_home::IDENTITY_FILE_NAME);
    fs::create_dir(&identity_path).expect("block identity write");
    let port = free_loopback_port("127.0.0.1");
    let result = std::panic::catch_unwind(AssertUnwindSafe(|| {
        let _ = spawn_ready(&home.path, "127.0.0.1", port);
    }));
    let payload = result.expect_err("start helper must panic without readiness");
    let message = panic_message(payload.as_ref());
    assert!(message.contains("exit status"), "message: {message}");
    assert!(message.contains(&format!("exit code {}", i32::from(EXIT_STARTUP_FAILURE))));
    assert!(
        message.contains("identity-unreadable"),
        "message: {message}"
    );
    assert!(message.contains("startup_failed"), "message: {message}");
}

#[test]
fn start_helper_retries_after_listener_bind_failure() {
    let home = TempHome::new("helper-retry");
    let occupied = TcpListener::bind("127.0.0.1:0").expect("occupy port");
    let port = occupied.local_addr().expect("occupied addr").port();
    let process = spawn_ready(&home.path, "127.0.0.1", port);
    let record = owner_record(&home.path);
    let bound_port = record["port"].as_u64().expect("owner port");
    assert_ne!(bound_port, u64::from(port));
    let _ = process.finish();
    drop(occupied);
}

#[test]
fn exit_helper_retries_after_listener_bind_failure() {
    let home = TempHome::new("exit-helper-retry");
    let db_path = state_home::database_path(&home.path);
    let versions = raktar_store::test_support::newer_schema_history();
    raktar_store::test_support::write_schema_history(&db_path, &versions)
        .expect("write schema history");
    let occupied = TcpListener::bind("127.0.0.1:0").expect("occupy port");
    let port = occupied.local_addr().expect("occupied addr").port();
    let (code, output) = spawn_exit(&home.path, "127.0.0.1", port);
    assert_eq!(
        code,
        Some(i32::from(EXIT_INCOMPATIBLE_DATABASE)),
        "stderr: {:?}",
        output.stderr
    );
    let logs = parse_logs(&output.stderr);
    assert!(
        logs.iter()
            .any(|log| log["error_tag"] == "incompatible-database")
    );
    assert!(
        !logs
            .iter()
            .any(|log| log["error_tag"] == "listener-bind-failed")
    );
    drop(occupied);
}

fn panic_message(payload: &(dyn Any + Send)) -> String {
    if let Some(text) = payload.downcast_ref::<&str>() {
        return (*text).to_string();
    }
    if let Some(text) = payload.downcast_ref::<String>() {
        return text.clone();
    }
    "non-text panic".to_string()
}
