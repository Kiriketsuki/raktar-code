mod common;
mod conversation_support;
mod engine_support;

use std::fs;
use std::time::Instant;

use common::ws::WebSocketClient;
use common::{TempHome, parse_logs};
use conversation_support::{RunningServer, THREAD_ID, THREAD_STREAM, thread_projection};
use engine_support::{
    FRAME_TIMEOUT, command_response, expect_frame, fake_agent_path, open_socket_with_pass,
    send_payload, subscribe, wait_run_status, wait_snapshot, workspace_folder,
};
use raktar_core::{
    ACTIVITY_ITEM_RECORD_KIND, ACTIVITY_ITEM_TYPE_ERROR, LOCAL_PROVIDER_ID, PROVIDER_RECORD_KIND,
    RUN_RECORD_KIND, THREAD_RECORD_KIND,
};
use raktar_launch::home_folder_from_env;
use raktar_server::state_home;
use raktar_store::{EventFilter, Store};
use raktar_wire::{EnvelopeKind, LOCAL_AGENT_SETTINGS_UPDATE, SEND_MESSAGE};
use serde_json::{Value, json};

const EVENT_AGENT_START_ERROR_OUTPUT: &str = "agent_start_error_output";
const AGENT_ERROR_OUTPUT_MAX_CHARS: usize = 4_096;
const SECRET_MARK: &str = "[redacted]";
const HOME_MARK: &str = "~";
const ENVIRONMENT_STREAM: &str = "environment";
const ENV_SUB_ID: &str = "a34-env-sub";
const THREAD_SUB_ID: &str = "a34-thread-sub";
const PART_LOCAL_AGENT_SETTINGS: &str = "local_agent_settings";
const PART_PROVIDER_RECORDS: &str = "provider_records";
const PROVIDER_STATUS_READY: &str = "ready";
const PROVIDER_STATUS_WARNING: &str = "warning";
const RUN_STATUS_FAILED: &str = "failed";
const MODELS_ARG: &str = "a=Alpha";
const HTTP_OK: u16 = 200;

const SENSITIVE_VAR_NAME: &str = "SENSITIVE_CRED_466";
const SENSITIVE_VAR_VALUE: &str = "cred466firsthalf-cred466secondhalf";
const SENSITIVE_FIRST_HALF: &str = "cred466firsthalf";
const SENSITIVE_SECOND_HALF: &str = "cred466secondhalf";
// Secret is 34 chars. Padding 4086 puts the raw 4096 cut inside the secret while keeping [redacted].
const CUT_PAD_AFTER: &str = "4086";

const EXIT_CODE_SENSITIVE: i64 = 4;
const EXIT_CODE_SENSITIVE_ARG: &str = "4";
const EXIT_CODE_KNOWN_FORMS: i64 = 6;
const EXIT_CODE_KNOWN_FORMS_ARG: &str = "6";
const EXIT_CODE_MULTILINE: i64 = 7;
const EXIT_CODE_MULTILINE_ARG: &str = "7";
const EXIT_CODE_BOUNDARY: i64 = 9;
const EXIT_CODE_BOUNDARY_ARG: &str = "9";
const EXIT_CODE_ARGS: i64 = 5;
const EXIT_CODE_ARGS_ARG: &str = "5";
const EXIT_CODE_ABSENT: i64 = 8;
const EXIT_CODE_ABSENT_ARG: &str = "8";
const EXIT_CODE_PROMPT_ARG: &str = "11";
const EXIT_CODE_LOAD_ARG: &str = "13";

const STDERR_FILE_FORMS: &str = "known-forms-stderr.txt";
const STDERR_FILE_BOUNDARY: &str = "boundary-stderr.txt";
const STDERR_FILE_ABSENT: &str = "absent-stderr.txt";
const KNOWN_FORM_SECRETS: [&str; 12] = [
    "INVITE466CODE",
    "bearer-val-466",
    "basic-val-466",
    "xapikey-val-466",
    "sk-token-val-466",
    "ghp_tokenval466",
    "xoxb-token-val-466",
    "at-val-466",
    "cr-val-466",
    "pw-val-466",
    "se-val-466",
    "tk-val-466",
];

const MULTILINE_STDERR: &str = "start failed line 1\nstart failed line 2\n";
const BOUNDARY_PREFIX_LEN: usize = 5_000;
const BOUNDARY_SUFFIX_LEN: usize = 4_095;
const BOUNDARY_CHAR: char = '€';
const BOUNDARY_END: &str = "bbb";
const REPLACEMENT_CHAR: char = '\u{FFFD}';

const PROMPT_MARKER: &str = "PROMPT_SECRET_MARKER_466";
const LOAD_MARKER: &str = "LOAD_SECRET_MARKER_466";
const SESSION_ID_LOAD: &str = "sess-466";

const UNFLAGGED_KEY_NAME: &str = "MY_API_KEY";
const UNFLAGGED_KEY_VALUE: &str = "unflagged-api-key-466";
const PLAIN_VAR_NAME: &str = "PLAIN_MARKER";
const PLAIN_VAR_VALUE: &str = "plain-visible-466";
const ARG_EQ_TOKEN: &str = "eq-tok-466";
const ARG_SP_TOKEN: &str = "sp-tok-466";
const ARG_SP_PASSWORD: &str = "sp-pw-466";

const UNIQUE_EXCERPT_MARKER: &str = "UNIQUE_EXCERPT_A34_06_REASON";
const STORE_RECORD_KINDS: [&str; 4] = [
    PROVIDER_RECORD_KIND,
    THREAD_RECORD_KIND,
    RUN_RECORD_KIND,
    ACTIVITY_ITEM_RECORD_KIND,
];

#[test]
fn a34_01_b118_b190_sensitive_var_removed_in_one_part_two_parts_and_across_cut() {
    assert_sensitive_subcase(
        "a34-01-one-part",
        &[
            "--fail-stderr-dump-env-args",
            "--fail-exit-code",
            EXIT_CODE_SENSITIVE_ARG,
        ],
    );
    assert_sensitive_subcase(
        "a34-01-two-parts",
        &[
            "--fail-stderr-split-env",
            SENSITIVE_VAR_NAME,
            "--fail-exit-code",
            EXIT_CODE_SENSITIVE_ARG,
        ],
    );
    assert_sensitive_subcase(
        "a34-01-across-cut",
        &[
            "--fail-stderr-split-env",
            SENSITIVE_VAR_NAME,
            "--fail-stderr-pad-after",
            CUT_PAD_AFTER,
            "--fail-exit-code",
            EXIT_CODE_SENSITIVE_ARG,
        ],
    );
}

#[test]
fn a34_02_b120_b131_known_forms_and_home_path_marked_in_log() {
    let home_dir = home_folder_from_env(|name| std::env::var_os(name)).expect("home folder");
    let home_text = home_dir.to_string_lossy().into_owned();
    let home_sample = home_dir
        .join("projects")
        .join("demo")
        .to_string_lossy()
        .into_owned();
    let content = known_forms_stderr_text(&home_sample);
    let home = TempHome::new("a34-02-known-forms");
    let file_path = write_temp_file(&home, STDERR_FILE_FORMS, &content);
    let server = RunningServer::start(&home);
    let mut env_client = subscribe_environment(&server);
    configure_agent_with_env(
        &server,
        &mut env_client,
        "cmd-a34-02",
        &[
            "--fail-stderr-file",
            &file_path,
            "--fail-exit-code",
            EXIT_CODE_KNOWN_FORMS_ARG,
        ],
        &[],
        PROVIDER_STATUS_WARNING,
    );
    let output = server.stop_in_order();
    let entry = first_start_error_log(&output.stderr);
    assert_eq!(entry["exit_code"], EXIT_CODE_KNOWN_FORMS);
    let excerpt = entry["excerpt"].as_str().expect("excerpt text");
    assert!(excerpt.contains(SECRET_MARK));
    assert!(excerpt.contains(HOME_MARK));
    assert!(
        excerpt.contains("~/projects/demo") || excerpt.contains("~\\projects\\demo"),
        "a34-02: missing home path replacement in excerpt: {excerpt}"
    );
    assert!(
        !contains_home_path(excerpt, &home_text),
        "a34-02: excerpt leaked home path"
    );
    assert_stderr_excludes(&output.stderr, &KNOWN_FORM_SECRETS, "a34-02");
    for line in &output.stderr {
        assert!(
            !contains_home_path(line, &home_text),
            "a34-02: server stderr leaked home path"
        );
    }
}

#[test]
fn a34_03_b119_failed_start_logs_last_4096_chars_on_one_line_without_splitting_char() {
    assert_multiline_start_failure();
    assert_boundary_start_failure();
}

#[test]
fn a34_04_b119_failures_after_prompt_and_after_loaded_session_log_no_excerpt() {
    assert_prompt_failure_logs_no_excerpt();
    assert_load_failure_logs_no_excerpt();
}

#[test]
fn a34_05_b119_b131_unflagged_var_and_secret_arguments_removed() {
    let home = TempHome::new("a34-05-unflagged-args");
    let server = RunningServer::start(&home);
    let mut env_client = subscribe_environment(&server);
    let env_vars = [
        env_var_json(UNFLAGGED_KEY_NAME, UNFLAGGED_KEY_VALUE, false),
        env_var_json(PLAIN_VAR_NAME, PLAIN_VAR_VALUE, false),
    ];
    let token_eq_arg = format!("--token={ARG_EQ_TOKEN}");
    let arguments = [
        "--fail-stderr-dump-env-args",
        token_eq_arg.as_str(),
        "--token",
        ARG_SP_TOKEN,
        "--password",
        ARG_SP_PASSWORD,
        "--fail-exit-code",
        EXIT_CODE_ARGS_ARG,
    ];
    configure_agent_with_env(
        &server,
        &mut env_client,
        "cmd-a34-05",
        &arguments,
        &env_vars,
        PROVIDER_STATUS_WARNING,
    );
    let output = server.stop_in_order();
    let entry = first_start_error_log(&output.stderr);
    assert_eq!(entry["exit_code"], EXIT_CODE_ARGS);
    let excerpt = entry["excerpt"].as_str().expect("excerpt text");
    assert!(excerpt.contains(SECRET_MARK));
    assert!(excerpt.contains(PLAIN_VAR_VALUE));
    assert_stderr_excludes(
        &output.stderr,
        &[
            UNFLAGGED_KEY_VALUE,
            ARG_EQ_TOKEN,
            ARG_SP_TOKEN,
            ARG_SP_PASSWORD,
        ],
        "a34-05",
    );
}

#[test]
fn a34_06_b119_excerpt_absent_from_error_item_activity_provider_record_and_reply() {
    let home = TempHome::new("a34-06-excerpt-absent");
    let workspace = workspace_folder(&home);
    let server = RunningServer::start(&home);
    let mut env_client = subscribe_environment(&server);
    configure_agent_with_env(
        &server,
        &mut env_client,
        "cmd-a34-06-ready",
        &["--models", MODELS_ARG],
        &[],
        PROVIDER_STATUS_READY,
    );
    server.create_project(&workspace);
    server.create_thread();
    let stderr_file = write_temp_file(&home, STDERR_FILE_ABSENT, UNIQUE_EXCERPT_MARKER);
    let provider_frame = configure_agent_with_env(
        &server,
        &mut env_client,
        "cmd-a34-06-fail",
        &[
            "--fail-stderr-file",
            &stderr_file,
            "--fail-exit-code",
            EXIT_CODE_ABSENT_ARG,
        ],
        &[],
        PROVIDER_STATUS_WARNING,
    );
    let (reply_body, run_id) = send_message_expect_failed(&server, "cmd-send-a34-06", "msg-a34-06");
    let projection = thread_projection(server.port, &server.session, THREAD_ID);
    assert_error_item_exists(&projection, &run_id);
    let output = server.stop_in_order();
    assert_excerpt_logged_only_in_stderr(
        &output.stderr,
        &provider_frame,
        &reply_body,
        &projection,
        &home,
    );
}

fn assert_sensitive_subcase(label: &str, arguments: &[&str]) {
    let home = TempHome::new(label);
    let server = RunningServer::start(&home);
    let mut env_client = subscribe_environment(&server);
    let env_vars = [env_var_json(SENSITIVE_VAR_NAME, SENSITIVE_VAR_VALUE, true)];
    configure_agent_with_env(
        &server,
        &mut env_client,
        "cmd-a34-01",
        arguments,
        &env_vars,
        PROVIDER_STATUS_WARNING,
    );
    let output = server.stop_in_order();
    let entry = first_start_error_log(&output.stderr);
    assert_eq!(entry["exit_code"], EXIT_CODE_SENSITIVE, "{label}");
    let excerpt = entry["excerpt"].as_str().expect("excerpt text");
    assert!(
        excerpt.chars().count() <= AGENT_ERROR_OUTPUT_MAX_CHARS,
        "{label}: excerpt exceeded char limit"
    );
    assert!(excerpt.contains(SECRET_MARK), "{label}: missing redaction");
    assert_stderr_excludes(
        &output.stderr,
        &[
            SENSITIVE_VAR_VALUE,
            SENSITIVE_FIRST_HALF,
            SENSITIVE_SECOND_HALF,
        ],
        label,
    );
}

fn assert_multiline_start_failure() {
    let home = TempHome::new("a34-03-multiline");
    let server = RunningServer::start(&home);
    let mut env_client = subscribe_environment(&server);
    configure_agent_with_env(
        &server,
        &mut env_client,
        "cmd-a34-03-multiline",
        &[
            "--fail-stderr",
            MULTILINE_STDERR,
            "--fail-exit-code",
            EXIT_CODE_MULTILINE_ARG,
        ],
        &[],
        PROVIDER_STATUS_WARNING,
    );
    let output = server.stop_in_order();
    let entry = first_start_error_log(&output.stderr);
    assert_eq!(entry["agent"], LOCAL_PROVIDER_ID);
    assert!(
        entry["cause"]
            .as_str()
            .is_some_and(|cause| !cause.is_empty())
    );
    assert_eq!(entry["exit_code"], EXIT_CODE_MULTILINE);
    let excerpt = entry["excerpt"].as_str().expect("excerpt text");
    assert!(excerpt.contains(MULTILINE_STDERR));
}

fn assert_boundary_start_failure() {
    let content = format!(
        "{}{}{}",
        "a".repeat(BOUNDARY_PREFIX_LEN),
        BOUNDARY_CHAR,
        "b".repeat(BOUNDARY_SUFFIX_LEN)
    );
    let home = TempHome::new("a34-03-boundary");
    let file_path = write_temp_file(&home, STDERR_FILE_BOUNDARY, &content);
    let server = RunningServer::start(&home);
    let mut env_client = subscribe_environment(&server);
    configure_agent_with_env(
        &server,
        &mut env_client,
        "cmd-a34-03-boundary",
        &[
            "--fail-stderr-file",
            &file_path,
            "--fail-exit-code",
            EXIT_CODE_BOUNDARY_ARG,
        ],
        &[],
        PROVIDER_STATUS_WARNING,
    );
    let output = server.stop_in_order();
    let entry = first_start_error_log(&output.stderr);
    assert_eq!(entry["exit_code"], EXIT_CODE_BOUNDARY);
    let excerpt = entry["excerpt"].as_str().expect("excerpt text");
    assert_eq!(excerpt.chars().count(), AGENT_ERROR_OUTPUT_MAX_CHARS);
    assert!(excerpt.starts_with(BOUNDARY_CHAR));
    assert!(excerpt.ends_with(BOUNDARY_END));
    assert!(!excerpt.contains(REPLACEMENT_CHAR));
}

fn assert_prompt_failure_logs_no_excerpt() {
    let home = TempHome::new("a34-04-after-prompt");
    let workspace = workspace_folder(&home);
    let server = RunningServer::start(&home);
    let mut env_client = subscribe_environment(&server);
    configure_agent_with_env(
        &server,
        &mut env_client,
        "cmd-a34-04-prompt",
        &[
            "--models",
            MODELS_ARG,
            "--stderr-on-prompt",
            PROMPT_MARKER,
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
    let output = server.stop_in_order();
    assert!(start_error_logs(&output.stderr).is_empty());
    assert_stderr_excludes(&output.stderr, &[PROMPT_MARKER], "a34-04-prompt");
}

fn assert_load_failure_logs_no_excerpt() {
    let home = TempHome::new("a34-04-after-load");
    let workspace = workspace_folder(&home);
    let server = RunningServer::start(&home);
    let mut env_client = subscribe_environment(&server);
    configure_agent_with_env(
        &server,
        &mut env_client,
        "cmd-a34-04-load-1",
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
    configure_agent_with_env(
        &server,
        &mut env_client,
        "cmd-a34-04-load-2",
        &[
            "--models",
            MODELS_ARG,
            "--load-session",
            "--stderr-on-load",
            LOAD_MARKER,
            "--fail-exit-code",
            EXIT_CODE_LOAD_ARG,
        ],
        &[],
        PROVIDER_STATUS_READY,
    );
    let (_, status) = thread.send_and_wait_run_end(&server, "cmd-send-load-2", "msg-2", "Second");
    assert_eq!(status, RUN_STATUS_FAILED);
    let output = server.stop_in_order();
    assert!(start_error_logs(&output.stderr).is_empty());
    assert_stderr_excludes(&output.stderr, &[LOAD_MARKER], "a34-04-load");
}

fn known_forms_stderr_text(home_sample: &str) -> String {
    [
        "invite=https://env.example/join#code=INVITE466CODE",
        "Bearer bearer-val-466",
        "Authorization: Basic basic-val-466",
        "x-api-key: xapikey-val-466",
        "sk-token-val-466",
        "ghp_tokenval466",
        "xoxb-token-val-466",
        "access_token=at-val-466",
        "credential=cr-val-466",
        "password=pw-val-466",
        "secret=se-val-466",
        "token=tk-val-466",
        home_sample,
    ]
    .join("\n")
}

fn send_message_expect_failed(
    server: &RunningServer,
    command_id: &str,
    message_id: &str,
) -> (String, String) {
    let (mut thread_ws, pass) = open_socket_with_pass(server.port, &server.session);
    server.process.register_secret(&pass);
    subscribe(
        &mut thread_ws,
        THREAD_SUB_ID,
        THREAD_STREAM,
        json!({"thread_id": THREAD_ID, "stream_text": false}),
    );
    wait_snapshot(&mut thread_ws, THREAD_SUB_ID);
    let response = command_response(
        server.port,
        &server.session,
        command_id,
        SEND_MESSAGE,
        send_payload(THREAD_ID, message_id, "Trigger start failure", "automatic"),
    );
    assert_eq!(response.status, HTTP_OK);
    let reply_body = String::from_utf8_lossy(&response.body).into_owned();
    let run_id = wait_run_status(&mut thread_ws, RUN_STATUS_FAILED);
    (reply_body, run_id)
}

fn assert_error_item_exists(projection: &Value, run_id: &str) {
    let found = projection["items"].as_array().is_some_and(|items| {
        items
            .iter()
            .any(|item| item["type"] == ACTIVITY_ITEM_TYPE_ERROR && item["run_id"] == run_id)
    });
    assert!(found, "expected an error item for failed run {run_id}");
}

fn assert_excerpt_logged_only_in_stderr(
    stderr: &[String],
    provider_frame: &Value,
    reply_body: &str,
    projection: &Value,
    home: &TempHome,
) {
    let logs = start_error_logs(stderr);
    assert!(
        logs.iter().any(|entry| entry["cause"] == "check-failed"),
        "expected ready check start error log"
    );
    assert!(
        logs.iter()
            .any(|entry| entry["cause"] == "transport-closed"),
        "expected worker start error log"
    );
    for entry in &logs {
        assert_eq!(entry["exit_code"], EXIT_CODE_ABSENT);
        let excerpt = entry["excerpt"].as_str().expect("excerpt text");
        assert!(excerpt.contains(UNIQUE_EXCERPT_MARKER));
    }
    assert!(!provider_frame.to_string().contains(UNIQUE_EXCERPT_MARKER));
    assert!(!reply_body.contains(UNIQUE_EXCERPT_MARKER));
    assert!(!projection.to_string().contains(UNIQUE_EXCERPT_MARKER));
    assert_store_excludes(home, UNIQUE_EXCERPT_MARKER);
}

fn assert_store_excludes(home: &TempHome, marker: &str) {
    let store = Store::open(state_home::database_path(&home.path)).expect("open store");
    for event in store
        .read_events(&EventFilter::default())
        .expect("read events")
    {
        assert!(!event.payload.contains(marker), "event leaked excerpt");
    }
    for record in store.command_records().expect("read command records") {
        if let Some(reply) = record.reply_text.as_deref() {
            assert!(!reply.contains(marker), "command reply leaked excerpt");
        }
        if let Some(error) = record.error.as_deref() {
            assert!(!error.contains(marker), "command error leaked excerpt");
        }
    }
    for kind in STORE_RECORD_KINDS {
        for row in store.read_model_rows(kind).expect("read model rows") {
            assert!(!row.record_text.contains(marker), "{kind} leaked excerpt");
        }
    }
}

fn subscribe_environment(server: &RunningServer) -> WebSocketClient {
    let (mut client, pass) = open_socket_with_pass(server.port, &server.session);
    server.process.register_secret(&pass);
    subscribe(&mut client, ENV_SUB_ID, ENVIRONMENT_STREAM, json!({}));
    let deadline = Instant::now() + FRAME_TIMEOUT;
    loop {
        assert!(Instant::now() < deadline, "environment snapshot timeout");
        let frame = expect_frame(&mut client);
        if frame.kind == EnvelopeKind::Snapshot && frame.name == ENVIRONMENT_STREAM {
            return client;
        }
    }
}

fn configure_agent_with_env(
    server: &RunningServer,
    env_client: &mut WebSocketClient,
    command_id: &str,
    arguments: &[&str],
    env_vars: &[Value],
    expected_status: &str,
) -> Value {
    let executable = fake_agent_path().to_string_lossy().into_owned();
    let response = command_response(
        server.port,
        &server.session,
        command_id,
        LOCAL_AGENT_SETTINGS_UPDATE,
        json!({
            "enabled": true,
            "executable": executable,
            "arguments": arguments,
            "environment_variables": env_vars,
        }),
    );
    assert_eq!(response.status, HTTP_OK);
    wait_for_env_part(env_client, PART_LOCAL_AGENT_SETTINGS, |_| true);
    let record = wait_for_env_part(env_client, PART_PROVIDER_RECORDS, |value| {
        value[0]["found"] == true
    });
    assert_eq!(record["value"][0]["status"], expected_status);
    record
}

fn wait_for_env_part(
    client: &mut WebSocketClient,
    part: &str,
    pred: impl Fn(&Value) -> bool,
) -> Value {
    let deadline = Instant::now() + FRAME_TIMEOUT;
    loop {
        assert!(Instant::now() < deadline, "timed out waiting for {part}");
        let frame = expect_frame(client);
        if frame.kind == EnvelopeKind::Update
            && frame.name == ENVIRONMENT_STREAM
            && frame.payload["part"] == part
            && pred(&frame.payload["value"])
        {
            return frame.payload;
        }
    }
}

fn env_var_json(name: &str, value: &str, sensitive: bool) -> Value {
    json!({
        "name": name,
        "value": value,
        "sensitive": sensitive,
        "redacted": false,
    })
}

fn write_temp_file(home: &TempHome, name: &str, content: &str) -> String {
    let path = home.path.join(name);
    fs::write(&path, content).expect("write stderr fixture");
    path.to_string_lossy().into_owned()
}

fn start_error_logs(stderr: &[String]) -> Vec<Value> {
    parse_logs(stderr)
        .into_iter()
        .filter(|log| log["event"] == EVENT_AGENT_START_ERROR_OUTPUT)
        .collect()
}

fn first_start_error_log(stderr: &[String]) -> Value {
    start_error_logs(stderr)
        .into_iter()
        .next()
        .expect("expected agent_start_error_output log entry")
}

fn assert_stderr_excludes(stderr: &[String], forbidden: &[&str], case_label: &str) {
    for line in stderr {
        for value in forbidden {
            assert!(
                !line.contains(value),
                "{case_label}: server stderr leaked {value}"
            );
        }
    }
}

fn contains_home_path(line: &str, home_text: &str) -> bool {
    let escaped = home_text.replace('\\', "\\\\");
    if cfg!(windows) {
        let lower = line.to_ascii_lowercase();
        lower.contains(&home_text.to_ascii_lowercase())
            || lower.contains(&escaped.to_ascii_lowercase())
    } else {
        line.contains(home_text) || line.contains(&escaped)
    }
}
