mod common;
mod engine_support;
mod upgrade_data_support;

use std::path::Path;

use raktar_core::{LOCAL_PROVIDER_ID, RUN_UPDATED_EVENT};
use raktar_wire::{CHECK_REQUEST, EnvelopeKind, LOCAL_AGENT_SETTINGS_UPDATE, SEND_MESSAGE};
use serde_json::json;

use common::TempHome;
use common::ws::WebSocketClient;
use upgrade_data_support::assertions::{
    assert_card, assert_check_request_ready, assert_empty_catalog,
    assert_environment_server_settings, assert_expected_migrations, assert_main_catalog,
    assert_main_local_agent_settings, assert_main_thread_messages, assert_secret_value_record,
    assert_seeded_main_98e8_folder, assert_seeded_v0_1_0_folder,
};
use upgrade_data_support::{
    CATALOG_STREAM, ENVIRONMENT_STREAM, MAIN_98E8_DISPLAY_NAME, MAIN_98E8_IDENTITY,
    MAIN_98E8_SECRET_VALUE, MAIN_98E8_SECRET_VAR, MAIN_98E8_THREAD_ID, StartedServer,
    THREAD_STREAM, TrafficRecorder, V0_1_0_DISPLAY_NAME, V0_1_0_IDENTITY, VALUE_RECORDS_DIR,
    agent_settings_with_env_log, assert_no_secret_in_run, db_snapshot, load_main_98e89cee_fixture,
    load_v0_1_0_fixture, path_with_fake_agent, read_identity_bytes, snapshot_dir_tree,
    start_server, stop_and_check_logs, wait_for_env_log_line,
};

const ENV_LOG_FILE_NAME: &str = "kept-secret-env.log";
const THIRD_MSG_ID: &str = "msg-fixture-3";
const THIRD_MSG_TEXT: &str = "Verify kept secret.";
const CHECK_CMD_ID: &str = "cmd-upgrade-check-1";
const UPDATE_SETTINGS_CMD_ID: &str = "cmd-upgrade-env-log-1";
const DELIVERY_AUTOMATIC: &str = "automatic";

fn inspect_main_98e8_state(
    port: u16,
    startup_token: &str,
    workspace: &Path,
    recorder: &mut TrafficRecorder,
) -> String {
    let card = recorder.get_card(port);
    assert_card(&card, MAIN_98E8_IDENTITY, MAIN_98E8_DISPLAY_NAME);
    let session = recorder.start_session(port, startup_token);
    let mut socket = recorder.open_socket(port, &session);
    let env_snapshot =
        recorder.subscribe_snapshot(&mut socket, "env-sub", ENVIRONMENT_STREAM, json!({}));
    assert_environment_server_settings(&env_snapshot, MAIN_98E8_DISPLAY_NAME);
    assert_main_local_agent_settings(&env_snapshot);
    let catalog_snapshot =
        recorder.subscribe_snapshot(&mut socket, "cat-sub", CATALOG_STREAM, json!({}));
    assert_main_catalog(&catalog_snapshot, workspace);
    let thread_snapshot = recorder.subscribe_snapshot(
        &mut socket,
        "thread-sub",
        THREAD_STREAM,
        json!({ "thread_id": MAIN_98E8_THREAD_ID }),
    );
    assert_main_thread_messages(&thread_snapshot);
    session
}

fn finish_secret_run(server: StartedServer, home: &TempHome, recorder: &TrafficRecorder) -> String {
    let output = stop_and_check_logs(server.process);
    let snapshot = db_snapshot(home);
    assert_no_secret_in_run(
        MAIN_98E8_SECRET_VALUE,
        recorder,
        &server.reports,
        &server.readiness_line,
        &output,
        &snapshot,
    );
    snapshot
}

fn update_settings_and_run_turn(
    port: u16,
    session: &str,
    env_log_path: &Path,
    socket: &mut WebSocketClient,
    recorder: &mut TrafficRecorder,
) {
    recorder.send_command(
        port,
        session,
        UPDATE_SETTINGS_CMD_ID,
        LOCAL_AGENT_SETTINGS_UPDATE,
        agent_settings_with_env_log(env_log_path),
    );
    recorder.wait_for_frame(socket, "updated local agent settings", |frame| {
        frame.kind == EnvelopeKind::Update
            && frame.name == ENVIRONMENT_STREAM
            && frame.payload["part"] == "local_agent_settings"
    });
    recorder.send_command(
        port,
        session,
        THIRD_MSG_ID,
        SEND_MESSAGE,
        json!({
            "thread_id": MAIN_98E8_THREAD_ID,
            "message_id": THIRD_MSG_ID,
            "text": THIRD_MSG_TEXT,
            "delivery": DELIVERY_AUTOMATIC,
        }),
    );
    recorder.wait_for_frame(socket, "run completed", |frame| {
        frame.kind == EnvelopeKind::Update
            && frame.name == THREAD_STREAM
            && frame.payload["event"]["type"] == RUN_UPDATED_EVENT
            && frame.payload["event"]["payload"]["user_message_id"] == THIRD_MSG_ID
            && frame.payload["event"]["payload"]["status"] == "completed"
    });
}

#[test]
fn v0_1_0_fixture_upgrades_cleanly_and_second_start_changes_nothing() {
    let home = TempHome::new("upgrade-v0-1-0");
    load_v0_1_0_fixture(&home);
    assert_seeded_v0_1_0_folder(&home.path);

    let first = start_server(&home, None, &[], None);
    let mut first_recorder = TrafficRecorder::new();
    let card = first_recorder.get_card(first.port);
    assert_card(&card, V0_1_0_IDENTITY, V0_1_0_DISPLAY_NAME);
    let session = first_recorder.start_session(first.port, &first.startup_token);
    let mut socket = first_recorder.open_socket(first.port, &session);
    let env_snapshot =
        first_recorder.subscribe_snapshot(&mut socket, "env-sub", ENVIRONMENT_STREAM, json!({}));
    assert_environment_server_settings(&env_snapshot, V0_1_0_DISPLAY_NAME);
    let catalog_snapshot =
        first_recorder.subscribe_snapshot(&mut socket, "cat-sub", CATALOG_STREAM, json!({}));
    assert_empty_catalog(&catalog_snapshot);
    drop(socket);
    stop_and_check_logs(first.process);

    let db_after_first = db_snapshot(&home);
    let identity_after_first = read_identity_bytes(&home);
    assert_expected_migrations(&db_after_first);

    let second = start_server(&home, None, &[], None);
    assert!(
        second.reports.is_empty(),
        "second start must not emit migration reports"
    );
    let mut second_recorder = TrafficRecorder::new();
    let card = second_recorder.get_card(second.port);
    assert_card(&card, V0_1_0_IDENTITY, V0_1_0_DISPLAY_NAME);
    let session = second_recorder.start_session(second.port, &second.startup_token);
    let mut socket = second_recorder.open_socket(second.port, &session);
    let env_snapshot =
        second_recorder.subscribe_snapshot(&mut socket, "env-sub", ENVIRONMENT_STREAM, json!({}));
    assert_environment_server_settings(&env_snapshot, V0_1_0_DISPLAY_NAME);
    drop(socket);
    stop_and_check_logs(second.process);

    assert_eq!(db_snapshot(&home), db_after_first);
    assert_eq!(read_identity_bytes(&home), identity_after_first);
}

#[test]
fn main_98e89cee_fixture_preserves_state_and_secret_and_second_start_changes_nothing() {
    let home = TempHome::new("upgrade-main-98e89cee");
    let workspace = load_main_98e89cee_fixture(&home);
    assert_seeded_main_98e8_folder(&home.path);
    let path_value = path_with_fake_agent();
    let env = [("PATH", path_value.as_str())];

    let first = start_server(&home, Some(&workspace), &env, Some(MAIN_98E8_SECRET_VALUE));
    let mut first_recorder = TrafficRecorder::new();
    let session = inspect_main_98e8_state(
        first.port,
        &first.startup_token,
        &workspace,
        &mut first_recorder,
    );
    let check_reply = first_recorder.send_command(
        first.port,
        &session,
        CHECK_CMD_ID,
        CHECK_REQUEST,
        json!({ "provider_id": LOCAL_PROVIDER_ID }),
    );
    assert_check_request_ready(&check_reply);
    assert_secret_value_record(&home.path);
    let db_after_first = finish_secret_run(first, &home, &first_recorder);
    assert_expected_migrations(&db_after_first);
    let identity_after_first = read_identity_bytes(&home);
    let values_after_first = snapshot_dir_tree(&home.path.join(VALUE_RECORDS_DIR));

    let second = start_server(&home, Some(&workspace), &env, Some(MAIN_98E8_SECRET_VALUE));
    assert!(second.reports.is_empty(), "second start emitted reports");
    let mut second_recorder = TrafficRecorder::new();
    inspect_main_98e8_state(
        second.port,
        &second.startup_token,
        &workspace,
        &mut second_recorder,
    );
    assert_secret_value_record(&home.path);
    assert_eq!(
        finish_secret_run(second, &home, &second_recorder),
        db_after_first
    );
    assert_eq!(read_identity_bytes(&home), identity_after_first);
    assert_eq!(
        snapshot_dir_tree(&home.path.join(VALUE_RECORDS_DIR)),
        values_after_first
    );
}

#[test]
fn main_98e89cee_fixture_passes_kept_secret_to_real_agent_without_leaking() {
    let home = TempHome::new("upgrade-main-kept-secret");
    let workspace = load_main_98e89cee_fixture(&home);
    assert_seeded_main_98e8_folder(&home.path);
    let env_log_path = home.path.join(ENV_LOG_FILE_NAME);
    let path_value = path_with_fake_agent();
    let env = [("PATH", path_value.as_str())];

    let server = start_server(&home, Some(&workspace), &env, Some(MAIN_98E8_SECRET_VALUE));
    let mut recorder = TrafficRecorder::new();
    let card = recorder.get_card(server.port);
    assert_card(&card, MAIN_98E8_IDENTITY, MAIN_98E8_DISPLAY_NAME);
    let session = recorder.start_session(server.port, &server.startup_token);
    let mut socket = recorder.open_socket(server.port, &session);
    let env_snapshot =
        recorder.subscribe_snapshot(&mut socket, "env-sub", ENVIRONMENT_STREAM, json!({}));
    assert_environment_server_settings(&env_snapshot, MAIN_98E8_DISPLAY_NAME);
    assert_main_local_agent_settings(&env_snapshot);
    recorder.subscribe_snapshot(
        &mut socket,
        "thread-sub",
        THREAD_STREAM,
        json!({ "thread_id": MAIN_98E8_THREAD_ID }),
    );
    update_settings_and_run_turn(
        server.port,
        &session,
        &env_log_path,
        &mut socket,
        &mut recorder,
    );
    let env_log = wait_for_env_log_line(&env_log_path);
    let expected_line = format!("{MAIN_98E8_SECRET_VAR}={MAIN_98E8_SECRET_VALUE}");
    assert!(
        env_log.lines().any(|line| line == expected_line),
        "fake agent did not receive the kept secret variable"
    );
    drop(socket);
    finish_secret_run(server, &home, &recorder);
}
