mod agent_error_output_support;
mod common;
mod conversation_support;
mod engine_support;

use agent_error_output_support::{
    AGENT_ERROR_OUTPUT_MAX_CHARS, HOME_MARK, MODELS_ARG, PROVIDER_STATUS_READY,
    PROVIDER_STATUS_WARNING, RUN_STATUS_FAILED, SECRET_MARK, assert_error_item_exists,
    assert_excerpt_logged_only_in_stderr, assert_home_path_redacted, assert_stderr_excludes,
    configure_agent_with_env, env_var_json, run_warning_start_failure, send_message_expect_failed,
    start_error_logs, subscribe_environment, write_temp_file,
};
use common::TempHome;
use conversation_support::{RunningServer, THREAD_ID, thread_projection};
use engine_support::workspace_folder;
use raktar_core::LOCAL_PROVIDER_ID;
use raktar_launch::home_folder_from_env;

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
    let (stderr, entry) = run_warning_start_failure(
        &home,
        "cmd-a34-02",
        &[
            "--fail-stderr-file",
            &file_path,
            "--fail-exit-code",
            EXIT_CODE_KNOWN_FORMS_ARG,
        ],
        &[],
    );
    assert_eq!(entry["exit_code"], EXIT_CODE_KNOWN_FORMS);
    let excerpt = entry["excerpt"].as_str().expect("excerpt text");
    assert!(excerpt.contains(SECRET_MARK));
    assert!(excerpt.contains(HOME_MARK));
    assert!(
        excerpt.contains("~/projects/demo") || excerpt.contains("~\\projects\\demo"),
        "a34-02: missing home path replacement in excerpt: {excerpt}"
    );
    assert_home_path_redacted(excerpt, &stderr, &home_text, "a34-02");
    assert_stderr_excludes(&stderr, &KNOWN_FORM_SECRETS, "a34-02");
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
    let (stderr, entry) = run_warning_start_failure(&home, "cmd-a34-05", &arguments, &env_vars);
    assert_eq!(entry["exit_code"], EXIT_CODE_ARGS);
    let excerpt = entry["excerpt"].as_str().expect("excerpt text");
    assert!(excerpt.contains(SECRET_MARK));
    assert!(excerpt.contains(PLAIN_VAR_VALUE));
    assert_stderr_excludes(
        &stderr,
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
        EXIT_CODE_ABSENT,
        UNIQUE_EXCERPT_MARKER,
    );
}

fn assert_sensitive_subcase(label: &str, arguments: &[&str]) {
    let home = TempHome::new(label);
    let env_vars = [env_var_json(SENSITIVE_VAR_NAME, SENSITIVE_VAR_VALUE, true)];
    let (stderr, entry) = run_warning_start_failure(&home, "cmd-a34-01", arguments, &env_vars);
    assert_eq!(entry["exit_code"], EXIT_CODE_SENSITIVE, "{label}");
    let excerpt = entry["excerpt"].as_str().expect("excerpt text");
    assert!(
        excerpt.chars().count() <= AGENT_ERROR_OUTPUT_MAX_CHARS,
        "{label}: excerpt exceeded char limit"
    );
    assert!(excerpt.contains(SECRET_MARK), "{label}: missing redaction");
    assert_stderr_excludes(
        &stderr,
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
    let (_, entry) = run_warning_start_failure(
        &home,
        "cmd-a34-03-multiline",
        &[
            "--fail-stderr",
            MULTILINE_STDERR,
            "--fail-exit-code",
            EXIT_CODE_MULTILINE_ARG,
        ],
        &[],
    );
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
    let (_, entry) = run_warning_start_failure(
        &home,
        "cmd-a34-03-boundary",
        &[
            "--fail-stderr-file",
            &file_path,
            "--fail-exit-code",
            EXIT_CODE_BOUNDARY_ARG,
        ],
        &[],
    );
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
