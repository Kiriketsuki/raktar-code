mod common;
mod engine_support;

use engine_support::{
    BASE_SECONDS, FRAME_TIMEOUT, assert_error, command_payload, command_response, count_log_lines,
    expect_frame, fake_agent_path, open_socket, process_session, rig_session, spawn_process,
    spawn_rig, subscribe, wait_for_update, wait_until,
};
use raktar_core::LOCAL_PROVIDER_ID;
use raktar_server::value_records::read_value_record;
use raktar_wire::{
    CHECK_REQUEST, EnvelopeKind, LOCAL_AGENT_SETTINGS_UPDATE, PAYLOAD_FIELD_DISPLAY_NAME,
};
use serde_json::{Value, json};

const PROVIDERS_CONFIGURE: &str = "providers-configure";
const SENSITIVE_NAME: &str = "API_TOKEN";

fn settings_payload(executable: &str, arguments: &[&str]) -> Value {
    json!({
        "enabled": true,
        PAYLOAD_FIELD_DISPLAY_NAME: "Local Agent",
        "executable": executable,
        "arguments": arguments,
        "environment_variables": [],
    })
}

fn wait_provider_ready(client: &mut common::ws::WebSocketClient) -> Value {
    let deadline = std::time::Instant::now() + FRAME_TIMEOUT;
    loop {
        assert!(
            std::time::Instant::now() < deadline,
            "timed out waiting for ready"
        );
        let frame = expect_frame(client);
        if frame.kind == EnvelopeKind::Update
            && frame.name == "environment"
            && frame.payload["part"] == "provider_records"
            && frame.payload["value"][0]["status"] == "ready"
        {
            return frame.payload["value"][0].clone();
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn local_agent_settings_update_needs_providers_configure_and_maps_errors() {
    let rig = spawn_rig("engine-settings-scope").await;
    rig.state
        .install_test_session(
            "no-configure",
            &["state-read", "state-operate", "settings-update"],
            BASE_SECONDS + 1_000,
        )
        .await;
    let before = rig
        .system
        .handle()
        .decision_state()
        .await
        .expect("before state");
    let denied = command_response(
        rig.port,
        "no-configure",
        "cmd-settings-denied",
        LOCAL_AGENT_SETTINGS_UPDATE,
        settings_payload("", &[]),
    );
    let denied_envelope = assert_error(&denied, 403, "scope-denied");
    assert_eq!(
        denied_envelope["payload"]["details"]["required_scope"],
        PROVIDERS_CONFIGURE
    );
    let after = rig
        .system
        .handle()
        .decision_state()
        .await
        .expect("after state");
    assert_eq!(after, before);

    rig.state
        .install_test_session(
            "configure-only",
            &[PROVIDERS_CONFIGURE],
            BASE_SECONDS + 1_000,
        )
        .await;
    let saved = command_payload(
        rig.port,
        "configure-only",
        "cmd-settings-save",
        LOCAL_AGENT_SETTINGS_UPDATE,
        settings_payload("", &[]),
    );
    assert!(saved["cursor"].as_i64().is_some());
    assert_eq!(saved["settings"]["provider_id"], LOCAL_PROVIDER_ID);
    assert_eq!(saved["settings"]["enabled"], true);
    assert_eq!(saved["settings"]["display_name"], "Local Agent");
    assert_eq!(saved["settings"]["executable"], "");
    assert_eq!(saved["settings"]["arguments"], json!([]));
    assert_eq!(saved["settings"]["environment_variables"], json!([]));

    let mut bad = settings_payload("", &[]);
    bad["environment_variables"] = json!([{
        "name": "1BAD",
        "value": "plain",
        "sensitive": false,
    }]);
    let refused = command_response(
        rig.port,
        "configure-only",
        "cmd-settings-bad",
        LOCAL_AGENT_SETTINGS_UPDATE,
        bad,
    );
    let refused_envelope = assert_error(&refused, 400, "invalid-request");
    assert!(
        refused_envelope["payload"]["details"]["reason"]
            .as_str()
            .is_some_and(|reason| !reason.is_empty())
    );
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn local_agent_settings_update_takes_environment_variables_only() {
    let rig = spawn_rig("engine-settings-renamed-field").await;
    let session = rig_session(rig.port);
    let payload = json!({
        "enabled": true,
        "executable": "",
        "arguments": [],
        "environment": [{
            "name": "OLD_FIELD",
            "value": "plain",
            "sensitive": false,
        }],
    });
    let reply = command_payload(
        rig.port,
        &session,
        "cmd-old-environment-field",
        LOCAL_AGENT_SETTINGS_UPDATE,
        payload,
    );
    assert!(reply["cursor"].as_i64().is_some());
    assert_eq!(reply["settings"]["environment_variables"], json!([]));
    assert!(!reply.to_string().contains("OLD_FIELD"));
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn local_agent_settings_sensitive_value_stays_out_of_reply_stream_and_log() {
    let home = common::TempHome::new("engine-settings-sensitive");
    let (process, port, startup_token) = spawn_process(&home);
    let session = process_session(port, &startup_token);
    let mut client = open_socket(port, &session);
    subscribe(&mut client, "env-sub", "environment", json!({}));
    let snapshot = expect_frame(&mut client);
    assert_eq!(snapshot.kind, EnvelopeKind::Snapshot);

    let binary = fake_agent_path();
    let binary_text = binary.to_string_lossy().into_owned();
    let secret = format!("SECRET-VALUE-{}", common::unique_name("token"));
    let mut payload = settings_payload(&binary_text, &["--strict-ready-check"]);
    payload["environment_variables"] = json!([{
        "name": SENSITIVE_NAME,
        "value": secret,
        "sensitive": true,
        "redacted": false,
    }]);
    let response = command_response(
        port,
        &session,
        "cmd-settings-secret",
        LOCAL_AGENT_SETTINGS_UPDATE,
        payload,
    );
    assert_eq!(response.status, 200);
    let body_text = String::from_utf8_lossy(&response.body);
    assert!(!body_text.contains(&secret));
    let envelope = response.json();
    let saved = &envelope["payload"]["settings"];
    assert!(envelope["payload"]["cursor"].as_i64().is_some());
    assert_eq!(saved["environment_variables"][0]["name"], SENSITIVE_NAME);
    assert_eq!(saved["environment_variables"][0]["sensitive"], true);
    assert_eq!(saved["environment_variables"][0]["redacted"], true);
    assert!(saved["environment_variables"][0].get("value").is_none());

    let update = wait_for_update(&mut client, "environment", |payload| {
        payload["part"] == "local_agent_settings"
    });
    assert!(!update.payload.to_string().contains(&secret));
    assert_eq!(
        update.payload["value"][0]["environment_variables"][0]["name"],
        SENSITIVE_NAME
    );
    assert_eq!(
        update.payload["value"][0]["environment_variables"][0]["redacted"],
        true
    );
    wait_provider_ready(&mut client);
    assert_eq!(
        read_value_record(&home.path, LOCAL_PROVIDER_ID, SENSITIVE_NAME).expect("read record"),
        Some(secret.clone())
    );

    let mut redacted = settings_payload(&binary_text, &["--strict-ready-check"]);
    redacted["environment_variables"] = json!([{
        "name": SENSITIVE_NAME,
        "sensitive": true,
        "redacted": true,
    }]);
    let second = command_response(
        port,
        &session,
        "cmd-settings-redacted",
        LOCAL_AGENT_SETTINGS_UPDATE,
        redacted,
    );
    assert_eq!(second.status, 200);
    assert!(!String::from_utf8_lossy(&second.body).contains(&secret));
    let second_envelope = second.json();
    assert_eq!(
        second_envelope["payload"]["settings"]["environment_variables"][0]["redacted"],
        true
    );
    assert_eq!(
        read_value_record(&home.path, LOCAL_PROVIDER_ID, SENSITIVE_NAME).expect("read record"),
        Some(secret.clone())
    );
    let second_update = wait_for_update(&mut client, "environment", |payload| {
        payload["part"] == "local_agent_settings"
    });
    assert!(!second_update.payload.to_string().contains(&secret));
    wait_provider_ready(&mut client);

    let output = process.finish();
    for line in output.stderr.iter().chain(output.stdout.iter()) {
        assert!(!line.contains(&secret), "log line holds the secret");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn check_request_requires_state_read_then_state_operate_and_changes_nothing() {
    let rig = spawn_rig("engine-check-scope").await;
    let before = rig
        .system
        .handle()
        .decision_state()
        .await
        .expect("before state");
    let cases = [
        ("read-only", vec!["state-read"], "state-operate"),
        ("operate-only", vec!["state-operate"], "state-read"),
        ("neither", vec!["files-read"], "state-read"),
    ];
    for (session, scopes, expected) in cases {
        rig.state
            .install_test_session(session, &scopes, BASE_SECONDS + 1_000)
            .await;
        let response = command_response(rig.port, session, "cmd-check", CHECK_REQUEST, json!({}));
        let envelope = assert_error(&response, 403, "scope-denied");
        assert_eq!(
            envelope["payload"]["details"]["required_scope"], expected,
            "{session}"
        );
        assert!(envelope["payload"].get("provider_records").is_none());
    }
    let after = rig
        .system
        .handle()
        .decision_state()
        .await
        .expect("after state");
    assert_eq!(after, before);
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn check_request_runs_a_fresh_ready_check_and_returns_provider_records() {
    let home = common::TempHome::new("engine-check-route");
    let request_log = home.path.join("agent-requests.txt");
    let request_log_text = request_log.to_string_lossy().into_owned();
    let (process, port, startup_token) = spawn_process(&home);
    let session = process_session(port, &startup_token);
    let mut client = open_socket(port, &session);
    subscribe(&mut client, "env-sub", "environment", json!({}));
    let snapshot = expect_frame(&mut client);
    assert_eq!(snapshot.kind, EnvelopeKind::Snapshot);
    let binary_text = fake_agent_path().to_string_lossy().into_owned();
    let payload = settings_payload(
        &binary_text,
        &["--strict-ready-check", "--request-log", &request_log_text],
    );
    let saved = command_response(
        port,
        &session,
        "cmd-settings-agent",
        LOCAL_AGENT_SETTINGS_UPDATE,
        payload,
    );
    assert_eq!(saved.status, 200);
    wait_provider_ready(&mut client);
    let before = count_log_lines(&request_log_text, "session/new");

    let record = command_payload(port, &session, "cmd-check", CHECK_REQUEST, json!({}));
    assert!(record["cursor"].as_i64().is_some());
    let records = record["provider_records"]
        .as_array()
        .expect("provider records");
    assert_eq!(records.len(), 1);
    assert_eq!(records[0]["provider_id"], LOCAL_PROVIDER_ID);
    assert_eq!(records[0]["status"], "ready");
    wait_until(
        || count_log_lines(&request_log_text, "session/new") > before,
        "check request did not start a new ready check",
    );

    let named = command_payload(
        port,
        &session,
        "cmd-check-local",
        CHECK_REQUEST,
        json!({"provider_id": LOCAL_PROVIDER_ID}),
    );
    assert_eq!(
        named["provider_records"][0]["provider_id"],
        LOCAL_PROVIDER_ID
    );

    let after_checks = count_log_lines(&request_log_text, "session/new");
    let at_bound = "a".repeat(64);
    let at_bound_response = command_response(
        port,
        &session,
        "cmd-check-bound",
        CHECK_REQUEST,
        json!({"provider_id": at_bound}),
    );
    let at_bound_envelope = assert_error(&at_bound_response, 404, "not-found");
    assert_eq!(
        at_bound_envelope["payload"]["details"]["reason"],
        "unknown-provider"
    );
    let over_bound = "a".repeat(65);
    let over_bound_response = command_response(
        port,
        &session,
        "cmd-check-over-bound",
        CHECK_REQUEST,
        json!({"provider_id": over_bound}),
    );
    assert_error(&over_bound_response, 400, "invalid-request");
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert_eq!(
        count_log_lines(&request_log_text, "session/new"),
        after_checks
    );

    let bad = command_response(
        port,
        &session,
        "cmd-check-bad",
        CHECK_REQUEST,
        json!({"provider_id": "bad provider!"}),
    );
    assert_error(&bad, 400, "invalid-request");

    let unknown = command_response(
        port,
        &session,
        "cmd-check-unknown",
        CHECK_REQUEST,
        json!({"provider_id": "other-provider"}),
    );
    let unknown_envelope = assert_error(&unknown, 404, "not-found");
    assert_eq!(
        unknown_envelope["payload"]["details"]["reason"],
        "unknown-provider"
    );
    process.finish();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b46_a22_repeated_check_request_starts_no_second_check_and_returns_stored_reply() {
    let home = common::TempHome::new("engine-check-repeat");
    let request_log = home.path.join("agent-requests.txt");
    let request_log_text = request_log.to_string_lossy().into_owned();
    let (process, port, startup_token) = spawn_process(&home);
    let session = process_session(port, &startup_token);
    let mut client = open_socket(port, &session);
    subscribe(&mut client, "env-sub", "environment", json!({}));
    let snapshot = expect_frame(&mut client);
    assert_eq!(snapshot.kind, EnvelopeKind::Snapshot);
    let binary_text = fake_agent_path().to_string_lossy().into_owned();
    let payload = settings_payload(
        &binary_text,
        &["--strict-ready-check", "--request-log", &request_log_text],
    );
    let saved = command_response(
        port,
        &session,
        "cmd-settings-agent",
        LOCAL_AGENT_SETTINGS_UPDATE,
        payload,
    );
    assert_eq!(saved.status, 200);
    wait_provider_ready(&mut client);
    let starts = count_log_lines(&request_log_text, "session/new");
    let first = command_response(port, &session, "cmd-check-repeat", CHECK_REQUEST, json!({}));
    assert_eq!(first.status, 200);
    let first_envelope = first.json();
    assert!(first_envelope["payload"]["cursor"].as_i64().is_some());
    wait_until(
        || count_log_lines(&request_log_text, "session/new") > starts,
        "check request did not start a new ready check",
    );
    let after_first = count_log_lines(&request_log_text, "session/new");
    let repeated = command_response(port, &session, "cmd-check-repeat", CHECK_REQUEST, json!({}));
    assert_eq!(repeated.status, 200);
    assert_eq!(repeated.json(), first_envelope);
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert_eq!(
        count_log_lines(&request_log_text, "session/new"),
        after_first
    );
    process.finish();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b46_a22_repeated_check_request_after_restart_returns_stored_reply() {
    let home = common::TempHome::new("engine-check-restart");
    let request_log = home.path.join("agent-requests.txt");
    let request_log_text = request_log.to_string_lossy().into_owned();
    let binary_text = fake_agent_path().to_string_lossy().into_owned();
    let payload = settings_payload(
        &binary_text,
        &["--strict-ready-check", "--request-log", &request_log_text],
    );
    let (mut process, port, startup_token) = spawn_process(&home);
    let session = process_session(port, &startup_token);
    let mut client = open_socket(port, &session);
    subscribe(&mut client, "env-sub", "environment", json!({}));
    let snapshot = expect_frame(&mut client);
    assert_eq!(snapshot.kind, EnvelopeKind::Snapshot);
    let saved = command_response(
        port,
        &session,
        "cmd-settings-agent",
        LOCAL_AGENT_SETTINGS_UPDATE,
        payload,
    );
    assert_eq!(saved.status, 200);
    wait_provider_ready(&mut client);
    let starts = count_log_lines(&request_log_text, "session/new");
    let first = command_response(
        port,
        &session,
        "cmd-check-restart",
        CHECK_REQUEST,
        json!({}),
    );
    assert_eq!(first.status, 200);
    let first_envelope = first.json();
    wait_until(
        || count_log_lines(&request_log_text, "session/new") > starts,
        "check request did not start a new ready check",
    );
    process.stop_in_order();
    let status = process
        .wait_exit(common::WAIT_TIMEOUT)
        .expect("server stops in order");
    assert_eq!(status.code(), Some(0));
    let _ = process.finish();

    let before_restart_check = count_log_lines(&request_log_text, "session/new");
    let (process, port, startup_token) = spawn_process(&home);
    let session = process_session(port, &startup_token);
    wait_until(
        || count_log_lines(&request_log_text, "session/new") > before_restart_check,
        "restart ready check did not run",
    );
    let after_restart_check = count_log_lines(&request_log_text, "session/new");
    let repeated = command_response(
        port,
        &session,
        "cmd-check-restart",
        CHECK_REQUEST,
        json!({}),
    );
    assert_eq!(repeated.status, 200);
    assert_eq!(repeated.json(), first_envelope);
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert_eq!(
        count_log_lines(&request_log_text, "session/new"),
        after_restart_check
    );
    process.finish();
}
