mod common;
mod engine_support;
mod http_check_request_support;

use std::sync::{Arc, Barrier};

use engine_support::{
    QUIET_WAIT, command_payload, command_response, count_log_lines, fake_agent_path,
    process_session, rig_session, spawn_process, spawn_rig, wait_until,
};
use http_check_request_support::{
    HTTP_OK, MODEL_PAIR_ARG, assert_check_reply_ready, configure_agent, local_provider_payload,
};
use raktar_wire::{CHECK_REQUEST, PAYLOAD_FIELD_DISPLAY_NAME, SERVER_SETTINGS_SAVE};
use serde_json::{Value, json};

const SLOW_HANDSHAKE_MS: &str = "1000";
const SIMULTANEOUS_HANDSHAKE_MS: &str = "600";

struct SlowCheckProcess {
    _home: common::TempHome,
    process: common::ServerProcess,
    port: u16,
    session: String,
    request_log: String,
}

fn slow_agent_settings(request_log: &str, handshake_ms: &str) -> Value {
    let binary_text = fake_agent_path().to_string_lossy().into_owned();
    json!({
        "enabled": true,
        PAYLOAD_FIELD_DISPLAY_NAME: "Local Agent",
        "executable": binary_text,
        "arguments": [
            "--strict-ready-check",
            "--models",
            MODEL_PAIR_ARG,
            "--request-log",
            request_log,
            "--slow-handshake-ms",
            handshake_ms,
        ],
        "environment_variables": [],
    })
}

fn spawn_slow_check_process(test_name: &str, handshake_ms: &str) -> SlowCheckProcess {
    let home = common::TempHome::new(test_name);
    let request_log = home
        .path
        .join("agent-requests.txt")
        .to_string_lossy()
        .into_owned();
    let (process, port, startup_token) = spawn_process(&home);
    let session = process_session(port, &startup_token);
    configure_agent(
        port,
        &session,
        slow_agent_settings(&request_log, handshake_ms),
    );
    SlowCheckProcess {
        _home: home,
        process,
        port,
        session,
        request_log,
    }
}

fn assert_equal_check_replies(first: common::http::Response, second: common::http::Response) {
    assert_eq!(first.status, HTTP_OK);
    assert_eq!(second.status, HTTP_OK);
    let first_envelope = first.json();
    assert_eq!(second.json(), first_envelope);
    assert_check_reply_ready(&first_envelope);
}

fn assert_single_handshake_counts(request_log: &str, before_init: usize, before_sessions: usize) {
    std::thread::sleep(QUIET_WAIT);
    assert_eq!(count_log_lines(request_log, "initialize"), before_init + 1);
    assert_eq!(
        count_log_lines(request_log, "session/new"),
        before_sessions + 1
    );
}

fn run_held_repeat_case(test_name: &str, command_id: &str, payload: Value) {
    let rig = spawn_slow_check_process(test_name, SLOW_HANDSHAKE_MS);
    let before_init = count_log_lines(&rig.request_log, "initialize");
    let before_sessions = count_log_lines(&rig.request_log, "session/new");
    let first_session = rig.session.clone();
    let first_id = command_id.to_string();
    let first_payload = payload.clone();
    let port = rig.port;
    let first_task = std::thread::spawn(move || {
        command_response(
            port,
            &first_session,
            &first_id,
            CHECK_REQUEST,
            first_payload,
        )
    });
    wait_until(
        || count_log_lines(&rig.request_log, "initialize") > before_init,
        "first check did not reach initialize",
    );
    let second = command_response(rig.port, &rig.session, command_id, CHECK_REQUEST, payload);
    let first = first_task.join().expect("first request thread");
    assert_equal_check_replies(first, second);
    assert_single_handshake_counts(&rig.request_log, before_init, before_sessions);
    rig.process.finish();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b46_a22_concurrent_check_with_provider_id_runs_one_check_and_returns_equal_replies() {
    run_held_repeat_case(
        "engine-check-held-local",
        "cmd-check-held-local",
        local_provider_payload(),
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b46_a22_concurrent_check_without_provider_id_runs_one_check_and_returns_equal_replies() {
    run_held_repeat_case(
        "engine-check-held-shared",
        "cmd-check-held-shared",
        json!({}),
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b46_a22_simultaneous_check_requests_with_one_command_id_run_one_check() {
    let rig = spawn_slow_check_process("engine-check-simultaneous", SIMULTANEOUS_HANDSHAKE_MS);
    let before_init = count_log_lines(&rig.request_log, "initialize");
    let before_sessions = count_log_lines(&rig.request_log, "session/new");
    let barrier = Arc::new(Barrier::new(2));
    let mut handles = Vec::new();
    for _ in 0..2 {
        let barrier = Arc::clone(&barrier);
        let session = rig.session.clone();
        let port = rig.port;
        handles.push(std::thread::spawn(move || {
            barrier.wait();
            command_response(
                port,
                &session,
                "cmd-check-same-time",
                CHECK_REQUEST,
                local_provider_payload(),
            )
        }));
    }
    let first = handles.remove(0).join().expect("first thread");
    let second = handles.remove(0).join().expect("second thread");
    assert_equal_check_replies(first, second);
    assert_single_handshake_counts(&rig.request_log, before_init, before_sessions);
    rig.process.finish();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b46_store_handle_read_command_record_returns_matching_record_only() {
    let rig = spawn_rig("store-single-command-record").await;
    let session = rig_session(rig.port);
    command_payload(
        rig.port,
        &session,
        "cmd-record-one",
        SERVER_SETTINGS_SAVE,
        json!({ PAYLOAD_FIELD_DISPLAY_NAME: "First Name" }),
    );
    command_payload(
        rig.port,
        &session,
        "cmd-record-two",
        SERVER_SETTINGS_SAVE,
        json!({ PAYLOAD_FIELD_DISPLAY_NAME: "Second Name" }),
    );
    let store = rig.system.store_handle();
    assert!(
        store
            .read_command_record("cmd-record-missing")
            .await
            .expect("read missing")
            .is_none()
    );
    let first = store
        .read_command_record("cmd-record-one")
        .await
        .expect("read first")
        .expect("first record");
    assert_eq!(first.command_id, "cmd-record-one");
    assert_eq!(first.command_name, SERVER_SETTINGS_SAVE);
    let second = store
        .read_command_record("cmd-record-two")
        .await
        .expect("read second")
        .expect("second record");
    assert_eq!(second.command_id, "cmd-record-two");
    assert_eq!(second.command_name, SERVER_SETTINGS_SAVE);
    rig.shutdown().await;
}
