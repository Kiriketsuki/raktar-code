//! Proof test for spec 01 A12 and B20 startup secret redaction rules.
//! Covers row 01-A12-06: startup failures keep the secret out of stderr and logs.

mod common;

use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;

use common::{
    ProcessOutput, TempHome, WAIT_TIMEOUT, derive_token, free_loopback_port, launch_line,
    parse_logs, spawn_ready, spawn_server, unique_secret,
};
use raktar_launch::{LaunchError, LaunchMessage};
use raktar_server::error::{EXIT_OWNED_STATE_HOME, EXIT_STARTUP_FAILURE};
use serde_json::json;

const EVENT_STARTUP_FAILED: &str = "startup_failed";
const TAG_MALFORMED: &str = "malformed-launch-message";
const TAG_NON_LOOPBACK: &str = "non-loopback-bind-host";
const TAG_OWNED: &str = "owned-state-home";
const UNKNOWN_FIELD_KEY: &str = "extra_field";
const LOOPBACK_HOST: &str = "127.0.0.1";
const BAD_BIND_HOST_ANY: &str = "0.0.0.0";
const BAD_BIND_HOST_TEST_NET: &str = "192.0.2.1";
const SAMPLE_HOME_NAME: &str = "state-home";
const SAMPLE_PORT: u16 = 28173;

fn assert_lines_hide_secrets(stream_name: &str, lines: &[String], secrets: &[&str]) {
    for line in lines {
        for secret in secrets {
            assert!(
                !line.contains(secret),
                "{stream_name} leaked a secret value"
            );
        }
    }
}

fn assert_failure_hides_secrets(output: &ProcessOutput, expected_tag: &str, secrets: &[&str]) {
    assert_lines_hide_secrets("stdout", &output.stdout, secrets);
    assert!(output.stdout.is_empty(), "startup failure wrote to stdout");
    assert_lines_hide_secrets("stderr", &output.stderr, secrets);
    let logs = parse_logs(&output.stderr);
    assert!(!logs.is_empty(), "startup failure wrote no log records");
    assert!(
        logs.iter()
            .any(|log| log["event"] == EVENT_STARTUP_FAILED && log["error_tag"] == expected_tag),
        "missing startup_failed log with tag {expected_tag}"
    );
    for log in &logs {
        let encoded = serde_json::to_string(log).expect("encode log record");
        for secret in secrets {
            assert!(
                !encoded.contains(secret),
                "parsed log record leaked a secret value"
            );
        }
    }
}

fn run_failure_case(input: &str, expected_exit: u8, expected_tag: &str, secrets: &[&str]) {
    let mut process = spawn_server(Some(input), &[]);
    let status = process.wait_exit(WAIT_TIMEOUT).expect("server exits");
    assert_eq!(status.code(), Some(i32::from(expected_exit)));
    let output = process.finish();
    assert_failure_hides_secrets(&output, expected_tag, secrets);
}

fn all_launch_error_variants() -> Vec<LaunchError> {
    vec![
        LaunchError::TooLarge,
        LaunchError::InvalidUtf8,
        LaunchError::Malformed,
        LaunchError::InvalidField("home_path"),
        LaunchError::InvalidField("bind_host"),
        LaunchError::InvalidField("port"),
        LaunchError::InvalidField("startup_secret"),
        LaunchError::InvalidField("startup_token"),
        LaunchError::InvalidField("other"),
        LaunchError::NonLoopbackBindHost,
        LaunchError::StartupSecretTooShort,
        LaunchError::ReadFailed,
        LaunchError::EncodeFailed,
        LaunchError::WriteFailed,
    ]
}

fn assert_launch_errors_and_debug_hide_secrets(secret: &str, token: &str) {
    for error in all_launch_error_variants() {
        let message = error.message();
        assert!(!message.is_empty(), "launch error message must be set");
        assert!(
            !message.contains(secret),
            "launch error message leaked startup secret"
        );
        assert!(
            !message.contains(token),
            "launch error message leaked startup token"
        );
    }
    let launch_message = LaunchMessage {
        home_path: PathBuf::from(SAMPLE_HOME_NAME),
        bind_host: IpAddr::V4(Ipv4Addr::LOCALHOST),
        port: SAMPLE_PORT,
        startup_secret: secret.to_owned(),
        startup_token: token.to_owned(),
    };
    let debug_text = format!("{launch_message:?}");
    assert!(
        !debug_text.contains(secret),
        "launch message debug output leaked startup secret"
    );
    assert!(
        !debug_text.contains(token),
        "launch message debug output leaked startup token"
    );
    assert!(
        debug_text.contains("redacted"),
        "launch message debug output must mark secrets as redacted"
    );
}

fn check_malformed_failures(secret: &str, token: &str) {
    let home = TempHome::new("spec01-a12-06-malformed");
    let truncated = format!("{{\"startup_secret\":\"{secret}\"\n");
    run_failure_case(&truncated, EXIT_STARTUP_FAILURE, TAG_MALFORMED, &[secret]);

    let port = free_loopback_port(LOOPBACK_HOST);
    let unknown_field = json!({
        "home_path": home.path.to_string_lossy(),
        "bind_host": LOOPBACK_HOST,
        "port": port,
        "startup_secret": secret,
        "startup_token": token,
        UNKNOWN_FIELD_KEY: secret,
    });
    let unknown_line = format!("{unknown_field}\n");
    run_failure_case(
        &unknown_line,
        EXIT_STARTUP_FAILURE,
        TAG_MALFORMED,
        &[secret, token],
    );
}

fn check_non_loopback_failures(secret: &str, token: &str) {
    let home = TempHome::new("spec01-a12-06-bad-host");
    for host in [BAD_BIND_HOST_ANY, BAD_BIND_HOST_TEST_NET] {
        let port = free_loopback_port(LOOPBACK_HOST);
        let line = launch_line(&home.path, host, port, secret, token);
        run_failure_case(
            &line,
            EXIT_STARTUP_FAILURE,
            TAG_NON_LOOPBACK,
            &[secret, token],
        );
    }
}

fn check_locked_home_failure(secret: &str, token: &str) {
    let home = TempHome::new("spec01-a12-06-locked");
    let port = free_loopback_port(LOOPBACK_HOST);
    let mut owner = spawn_ready(&home.path, LOOPBACK_HOST, port);
    let owner_port = owner.port();
    let line = launch_line(&home.path, LOOPBACK_HOST, owner_port, secret, token);
    run_failure_case(&line, EXIT_OWNED_STATE_HOME, TAG_OWNED, &[secret, token]);
    assert!(owner.is_running(), "owner server must stay running");
    owner.stop_in_order_expect_zero(WAIT_TIMEOUT);
}

#[test]
fn spec01_a12_06_startup_failures_hide_startup_secret() {
    let secret = unique_secret("spec01-a12-06-known-secret");
    let token = derive_token(&secret);
    assert_launch_errors_and_debug_hide_secrets(&secret, &token);
    check_malformed_failures(&secret, &token);
    check_non_loopback_failures(&secret, &token);
    check_locked_home_failure(&secret, &token);
}
