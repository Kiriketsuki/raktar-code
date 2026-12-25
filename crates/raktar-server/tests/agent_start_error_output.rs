mod agent_error_output_support;
mod common;
mod conversation_support;
mod engine_support;

use agent_error_output_support::{
    CheckedSurfaces, MODELS_ARG, PROVIDER_STATUS_READY, PROVIDER_STATUS_WARNING, RUN_STATUS_FAILED,
    STEP_INITIALIZE, assert_error_item_exists, assert_no_agent_text_anywhere,
    assert_settings_secrets_absent, assert_start_failure_entry, configure_agent_with_env,
    env_var_json, host_event_dropped_logs, run_warning_start_failure, send_message_expect_failed,
    start_failure_logs, subscribe_environment, write_temp_file,
};
use common::TempHome;
use conversation_support::{RunningServer, THREAD_ID, thread_projection};
use engine_support::workspace_folder;
use raktar_launch::home_folder_from_env;

const EXIT_CODE_EARLY: i64 = 4;
const EXIT_CODE_EARLY_ARG: &str = "4";
const EXIT_CODE_READY_CHECK: i64 = 9;
const EXIT_CODE_READY_CHECK_ARG: &str = "9";
const EXIT_CODE_PROMPT_ARG: &str = "11";
const EXIT_CODE_LOAD_ARG: &str = "13";

const STDERR_FILE_EARLY: &str = "early-start-stderr.txt";
const STDERR_FILE_PROMPT: &str = "prompt-stderr.txt";
const STDERR_FILE_LOAD: &str = "load-stderr.txt";
const STDERR_FILE_READY_CHECK: &str = "ready-check-stderr.txt";

const UNIQUE_START_MARKER: &str = "UNIQUE_START_MARKER_466";
const UNIQUE_PROMPT_MARKER: &str = "UNIQUE_PROMPT_MARKER_466";
const UNIQUE_LOAD_MARKER: &str = "UNIQUE_LOAD_MARKER_466";
const UNIQUE_READY_CHECK_MARKER: &str = "UNIQUE_READY_CHECK_MARKER_466";
const OVER_LIMIT_PAD_UNIT: &str = "OVER4096_PAD_466_";
const OVER_LIMIT_PAD_MARKER: &str = "OVER4096_PAD_466";
const OVER_LIMIT_PAD_REPEATS: usize = 300;
const STDERR_FLOOD_BYTES_ARG: &str = "262144";
const STDERR_FLOOD_MARKER: &str = "STDERR_FLOOD_MARKER_466";
const SESSION_ID_LOAD: &str = "sess-466";

const SENSITIVE_VAR_NAME: &str = "SENSITIVE_CRED_466";
const SENSITIVE_VAR_VALUE: &str = "cred466firsthalf-cred466secondhalf";
const SENSITIVE_FIRST_HALF: &str = "cred466firsthalf";
const SENSITIVE_SECOND_HALF: &str = "cred466secondhalf";
const UNFLAGGED_KEY_NAME: &str = "MY_API_KEY";
const UNFLAGGED_KEY_VALUE: &str = "unflagged-key-466";
const ARG_EQ_TOKEN: &str = "arg-tok-466";
const ARG_SP_PASSWORD: &str = "arg-pw-466";

const KNOWN_FORM_SECRETS: [&str; 14] = [
    "INVITE466CODE",
    "bearer-val-466",
    "basic-val-466",
    "digest-val-466",
    "xapikey-val-466",
    "sk-token-val-466",
    "ghp_tokenval466",
    "xoxb-token-val-466",
    "at-val-466",
    "cr-val-466",
    "pw-val-466",
    "se-val-466",
    "tk-val-466",
    "json-val-466",
];

#[test]
fn early_start_failure_logs_step_and_exit_code_without_agent_text() {
    let home = TempHome::new("early-start-no-text");
    let home_sample = sample_home_path();
    let stderr_content = rich_stderr_fixture(&home_sample, UNIQUE_START_MARKER);
    let stderr_file = write_temp_file(&home, STDERR_FILE_EARLY, &stderr_content);
    let (server, mut env_client) = start_ready_server_with_thread(&home, "cmd-early-ready");
    let (provider_frame, reply_body, projection) =
        run_early_start_failure(&server, &mut env_client, &stderr_file);
    let output = server.stop_in_order();
    assert_early_start_logs(&output.stderr);
    let surfaces = CheckedSurfaces {
        stderr: &output.stderr,
        provider_frame: Some(&provider_frame),
        reply_body: Some(&reply_body),
        projection: Some(&projection),
    };
    let forbidden = early_forbidden_values();
    assert_no_agent_text_anywhere(
        &surfaces,
        &home,
        &forbidden,
        Some(&home_sample),
        "early-start",
    );
    assert_settings_secrets_absent(
        &surfaces,
        &home,
        &[UNFLAGGED_KEY_VALUE, ARG_EQ_TOKEN, ARG_SP_PASSWORD],
        "early-start-settings",
    );
}

fn start_ready_server_with_thread(
    home: &TempHome,
    command_id: &str,
) -> (RunningServer, crate::common::ws::WebSocketClient) {
    let workspace = workspace_folder(home);
    let server = RunningServer::start(home);
    let mut env_client = subscribe_environment(&server);
    configure_agent_with_env(
        &server,
        &mut env_client,
        command_id,
        &["--models", MODELS_ARG],
        &[],
        PROVIDER_STATUS_READY,
    );
    server.create_project(&workspace);
    server.create_thread();
    (server, env_client)
}

fn run_early_start_failure(
    server: &RunningServer,
    env_client: &mut crate::common::ws::WebSocketClient,
    stderr_file: &str,
) -> (serde_json::Value, String, serde_json::Value) {
    let token_arg = format!("--token={ARG_EQ_TOKEN}");
    let env_vars = [
        env_var_json(SENSITIVE_VAR_NAME, SENSITIVE_VAR_VALUE, true),
        env_var_json(UNFLAGGED_KEY_NAME, UNFLAGGED_KEY_VALUE, false),
    ];
    let provider_frame = configure_agent_with_env(
        server,
        env_client,
        "cmd-early-fail",
        &[
            "--fail-stderr-file",
            stderr_file,
            &token_arg,
            "--password",
            ARG_SP_PASSWORD,
            "--fail-exit-code",
            EXIT_CODE_EARLY_ARG,
        ],
        &env_vars,
        PROVIDER_STATUS_WARNING,
    );
    let (reply_body, run_id) = send_message_expect_failed(server, "cmd-send-early", "msg-early");
    let projection = thread_projection(server.port, &server.session, THREAD_ID);
    assert_error_item_exists(&projection, &run_id);
    (provider_frame, reply_body, projection)
}

#[test]
fn failure_after_prompt_and_after_loaded_session_logs_no_start_failure_or_text() {
    assert_prompt_failure_logs_no_start_failure();
    assert_load_failure_logs_no_start_failure();
}

#[test]
fn heavy_stderr_while_agent_runs_does_not_block_or_leak() {
    let home = TempHome::new("heavy-stderr-no-block");
    let workspace = workspace_folder(&home);
    let server = RunningServer::start(&home);
    let mut env_client = subscribe_environment(&server);
    let provider_frame = configure_agent_with_env(
        &server,
        &mut env_client,
        "cmd-flood-ready",
        &[
            "--turn-script",
            "end-turn",
            "--models",
            MODELS_ARG,
            "--stderr-flood-bytes",
            STDERR_FLOOD_BYTES_ARG,
        ],
        &[],
        PROVIDER_STATUS_READY,
    );
    server.create_project(&workspace);
    server.create_thread();
    let mut thread = server.open_thread();
    thread.send_and_wait_answer(&server, "cmd-send-flood", "msg-flood", "Hello");
    let output = server.stop_in_order();
    assert!(start_failure_logs(&output.stderr).is_empty());
    assert!(host_event_dropped_logs(&output.stderr).is_empty());
    let surfaces = CheckedSurfaces {
        stderr: &output.stderr,
        provider_frame: Some(&provider_frame),
        reply_body: None,
        projection: None,
    };
    assert_no_agent_text_anywhere(
        &surfaces,
        &home,
        &[STDERR_FLOOD_MARKER],
        None,
        "heavy-stderr",
    );
}

#[test]
fn ready_check_failure_logs_failed_step_and_exit_code() {
    let home = TempHome::new("ready-check-failure");
    let stderr_file = write_temp_file(&home, STDERR_FILE_READY_CHECK, UNIQUE_READY_CHECK_MARKER);
    let (stderr, _) = run_warning_start_failure(
        &home,
        "cmd-ready-check-fail",
        &[
            "--fail-stderr-file",
            &stderr_file,
            "--fail-exit-code",
            EXIT_CODE_READY_CHECK_ARG,
        ],
        &[],
    );
    let logs = start_failure_logs(&stderr);
    assert_eq!(
        logs.len(),
        1,
        "expected exactly one agent_start_failed log line"
    );
    assert_start_failure_entry(&logs[0], STEP_INITIALIZE, EXIT_CODE_READY_CHECK);
    let surfaces = CheckedSurfaces {
        stderr: &stderr,
        provider_frame: None,
        reply_body: None,
        projection: None,
    };
    assert_no_agent_text_anywhere(
        &surfaces,
        &home,
        &[UNIQUE_READY_CHECK_MARKER],
        None,
        "ready-check",
    );
}

fn assert_early_start_logs(stderr: &[String]) {
    let logs = start_failure_logs(stderr);
    assert!(
        logs.len() >= 2,
        "expected ready check and start failure logs, got {}",
        logs.len()
    );
    for entry in &logs {
        assert_start_failure_entry(entry, STEP_INITIALIZE, EXIT_CODE_EARLY);
    }
}

fn assert_prompt_failure_logs_no_start_failure() {
    let home = TempHome::new("failure-after-prompt");
    let workspace = workspace_folder(&home);
    let home_sample = sample_home_path();
    let stderr_content = rich_stderr_fixture(&home_sample, UNIQUE_PROMPT_MARKER);
    let stderr_file = write_temp_file(&home, STDERR_FILE_PROMPT, &stderr_content);
    let server = RunningServer::start(&home);
    let mut env_client = subscribe_environment(&server);
    let provider_frame = configure_agent_with_env(
        &server,
        &mut env_client,
        "cmd-after-prompt",
        &[
            "--models",
            MODELS_ARG,
            "--stderr-on-prompt-file",
            &stderr_file,
            "--fail-exit-code",
            EXIT_CODE_PROMPT_ARG,
        ],
        &[],
        PROVIDER_STATUS_READY,
    );
    server.create_project(&workspace);
    server.create_thread();
    let mut thread = server.open_thread();
    let (_, status) = thread.send_and_wait_run_end(&server, "cmd-send-prompt", "msg-1", "Hi");
    assert_eq!(status, RUN_STATUS_FAILED);
    let projection = thread_projection(server.port, &server.session, THREAD_ID);
    let output = server.stop_in_order();
    assert!(start_failure_logs(&output.stderr).is_empty());
    let surfaces = CheckedSurfaces {
        stderr: &output.stderr,
        provider_frame: Some(&provider_frame),
        reply_body: None,
        projection: Some(&projection),
    };
    let forbidden = fixture_forbidden_values(UNIQUE_PROMPT_MARKER);
    assert_no_agent_text_anywhere(
        &surfaces,
        &home,
        &forbidden,
        Some(&home_sample),
        "after-prompt",
    );
}

fn assert_load_failure_logs_no_start_failure() {
    let home = TempHome::new("failure-after-load");
    let home_sample = sample_home_path();
    let stderr_content = rich_stderr_fixture(&home_sample, UNIQUE_LOAD_MARKER);
    let stderr_file = write_temp_file(&home, STDERR_FILE_LOAD, &stderr_content);
    let (server, mut env_client, mut thread) = start_first_loaded_turn(&home);
    let provider_frame = configure_agent_with_env(
        &server,
        &mut env_client,
        "cmd-after-load-2",
        &[
            "--models",
            MODELS_ARG,
            "--load-session",
            "--stderr-on-load-file",
            &stderr_file,
            "--fail-exit-code",
            EXIT_CODE_LOAD_ARG,
        ],
        &[],
        PROVIDER_STATUS_READY,
    );
    let (_, status) = thread.send_and_wait_run_end(&server, "cmd-send-load-2", "msg-2", "Second");
    assert_eq!(status, RUN_STATUS_FAILED);
    let projection = thread_projection(server.port, &server.session, THREAD_ID);
    let output = server.stop_in_order();
    assert!(start_failure_logs(&output.stderr).is_empty());
    let surfaces = CheckedSurfaces {
        stderr: &output.stderr,
        provider_frame: Some(&provider_frame),
        reply_body: None,
        projection: Some(&projection),
    };
    let forbidden = fixture_forbidden_values(UNIQUE_LOAD_MARKER);
    assert_no_agent_text_anywhere(
        &surfaces,
        &home,
        &forbidden,
        Some(&home_sample),
        "after-load",
    );
}

fn start_first_loaded_turn(
    home: &TempHome,
) -> (
    RunningServer,
    crate::common::ws::WebSocketClient,
    conversation_support::ThreadClient,
) {
    let workspace = workspace_folder(home);
    let server = RunningServer::start(home);
    let mut env_client = subscribe_environment(&server);
    configure_agent_with_env(
        &server,
        &mut env_client,
        "cmd-after-load-1",
        &[
            "--turn-script",
            "end-turn",
            "--models",
            MODELS_ARG,
            "--load-session",
            "--session-id",
            SESSION_ID_LOAD,
        ],
        &[],
        PROVIDER_STATUS_READY,
    );
    server.create_project(&workspace);
    server.create_thread();
    let mut thread = server.open_thread();
    thread.send_and_wait_answer(&server, "cmd-send-load-1", "msg-1", "First");
    (server, env_client, thread)
}

fn sample_home_path() -> String {
    home_folder_from_env(|name| std::env::var_os(name))
        .expect("home folder")
        .join("projects")
        .join("demo")
        .to_string_lossy()
        .into_owned()
}

fn early_forbidden_values() -> Vec<&'static str> {
    let mut values = fixture_forbidden_values(UNIQUE_START_MARKER);
    values.extend_from_slice(&[
        SENSITIVE_VAR_VALUE,
        SENSITIVE_FIRST_HALF,
        SENSITIVE_SECOND_HALF,
    ]);
    values
}

fn fixture_forbidden_values(marker: &'static str) -> Vec<&'static str> {
    let mut values = vec![marker, OVER_LIMIT_PAD_MARKER];
    values.extend_from_slice(&KNOWN_FORM_SECRETS);
    values
}

fn rich_stderr_fixture(home_sample: &str, marker: &str) -> String {
    let padding = OVER_LIMIT_PAD_UNIT.repeat(OVER_LIMIT_PAD_REPEATS);
    [
        marker,
        "invite=https://env.example/join#code=INVITE466CODE",
        "Bearer bearer-val-466",
        "Authorization: Basic basic-val-466",
        "Authorization: Digest response=\"digest-val-466\"",
        "x-api-key: xapikey-val-466",
        "sk-token-val-466",
        "ghp_tokenval466",
        "xoxb-token-val-466",
        "access_token=at-val-466",
        "credential=cr-val-466",
        "password=pw-val-466",
        "secret=se-val-466",
        "token=tk-val-466",
        "{\"token\":\"json-val-466\"}",
        home_sample,
        &padding,
    ]
    .join("\n")
}
