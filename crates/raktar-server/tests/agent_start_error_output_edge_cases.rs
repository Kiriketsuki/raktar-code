mod agent_error_output_support;
mod common;
mod conversation_support;
mod engine_support;

use agent_error_output_support::{
    PROVIDER_STATUS_WARNING, SECRET_MARK, assert_stderr_excludes, configure_agent_with_env,
    env_var_json, first_start_error_log, subscribe_environment, write_temp_file,
};
use common::TempHome;
use conversation_support::RunningServer;

const H1_EXIT_CODE: i64 = 4;
const H1_EXIT_CODE_ARG: &str = "4";
const H1_STDERR_FILE: &str = "h1-overlapping-secrets-stderr.txt";
const H1_SHORT_KEY_NAME: &str = "MY_KEY";
const H1_SHORT_KEY_VALUE: &str = "a";
const H1_OTHER_KEY_NAME: &str = "MY_OTHER_KEY";
const H1_OTHER_KEY_VALUE: &str = "o";
const H1_TOKEN_KEY_NAME: &str = "MY_TOKEN";
const H1_TOKEN_KEY_VALUE: &str = "token";
const H1_FORBIDDEN: [&str; 3] = ["supersecret999", "hunter2secret", "tokensecret888"];

const H2_EXIT_CODE: i64 = 6;
const H2_EXIT_CODE_ARG: &str = "6";
const H2_STDERR_FILE: &str = "h2-quoted-escaped-stderr.txt";
const H2_FORBIDDEN: [&str; 12] = [
    "quoted-bearer-466",
    "quoted-basic-466",
    "escaped-bearer-466",
    "custom-scheme-466",
    "dig-u-466",
    "dig-r-466",
    "json-esc-tok-466",
    "json esc pw, 466",
    "spaced pw secret 466",
    "comma,sec,466",
    "quoted-flag-sec-466",
    "array flag pw, 466",
];

const H3_EXIT_CODE: i64 = 7;
const H3_EXIT_CODE_ARG: &str = "7";
const H3_PREFIXED_NAME: &str = "PREFIXED_SECRET_466";
const H3_PREFIXED_VALUE: &str = "sk-splitpart1-splitpart2-466";
const H3_MULTILINE_NAME: &str = "MULTILINE_SECRET_466";
const H3_MULTILINE_VALUE: &str = "multi-secret-top-466\nmulti-secret-bot-466";
const H3_EXPECTED_URL: &str = "https://example.test/api";
const H3_FORBIDDEN: [&str; 7] = [
    "url-query-sec-466",
    "frag-sec-466",
    "splitpart1",
    "splitpart2",
    "multi-secret-top-466",
    "multi-secret-bot-466",
    "spaced-field-sec-466",
];

const H3_PART_1: &str = "check https://example.test/api?k=";
const H3_PART_2: &str = "url-query-sec-466#frag-sec-466 and sk-splitpart1-";
const H3_PART_3: &str = "splitpart2-466 and multi-secret-top-466\n";
const H3_PART_4: &str = "multi-secret-bot-466 and password = ";
const H3_PART_5: &str = "spaced-field-sec-466\n";

#[test]
fn h1_short_overlapping_secrets_do_not_break_later_patterns() {
    let home = TempHome::new("h1-short-overlapping-secrets");
    let content = [
        "Bearer supersecret999",
        "password=hunter2secret",
        "access_token=tokensecret888",
    ]
    .join("\n");
    let file_path = write_temp_file(&home, H1_STDERR_FILE, &content);
    let server = RunningServer::start(&home);
    let mut env_client = subscribe_environment(&server);
    let env_vars = [
        env_var_json(H1_SHORT_KEY_NAME, H1_SHORT_KEY_VALUE, true),
        env_var_json(H1_OTHER_KEY_NAME, H1_OTHER_KEY_VALUE, true),
        env_var_json(H1_TOKEN_KEY_NAME, H1_TOKEN_KEY_VALUE, true),
    ];
    configure_agent_with_env(
        &server,
        &mut env_client,
        "cmd-h1-overlapping",
        &[
            "--fail-stderr-file",
            &file_path,
            "--fail-exit-code",
            H1_EXIT_CODE_ARG,
        ],
        &env_vars,
        PROVIDER_STATUS_WARNING,
    );
    let output = server.stop_in_order();
    let entry = first_start_error_log(&output.stderr);
    assert_eq!(entry["exit_code"], H1_EXIT_CODE);
    let excerpt = entry["excerpt"].as_str().expect("excerpt text");
    assert!(excerpt.contains(SECRET_MARK));
    let unmasked = excerpt.replace(SECRET_MARK, "");
    assert!(!unmasked.contains(H1_SHORT_KEY_VALUE));
    assert!(!unmasked.contains(H1_OTHER_KEY_VALUE));
    assert!(!unmasked.contains(H1_TOKEN_KEY_VALUE));
    assert_stderr_excludes(&output.stderr, &H1_FORBIDDEN, "h1-overlapping");
}

#[test]
fn h2_quoted_escaped_and_authorization_scheme_patterns_removed() {
    let home = TempHome::new("h2-quoted-escaped-schemes");
    let content = h2_stderr_fixture();
    let file_path = write_temp_file(&home, H2_STDERR_FILE, &content);
    let server = RunningServer::start(&home);
    let mut env_client = subscribe_environment(&server);
    configure_agent_with_env(
        &server,
        &mut env_client,
        "cmd-h2-schemes",
        &[
            "--fail-stderr-file",
            &file_path,
            "--fail-exit-code",
            H2_EXIT_CODE_ARG,
        ],
        &[],
        PROVIDER_STATUS_WARNING,
    );
    let output = server.stop_in_order();
    let entry = first_start_error_log(&output.stderr);
    assert_eq!(entry["exit_code"], H2_EXIT_CODE);
    let excerpt = entry["excerpt"].as_str().expect("excerpt text");
    assert!(excerpt.contains(SECRET_MARK));
    assert_stderr_excludes(&output.stderr, &H2_FORBIDDEN, "h2-schemes");
}

#[test]
fn h3_split_chunks_url_prefixed_secret_multiline_and_spaced_field_removed() {
    let home = TempHome::new("h3-split-chunks");
    let server = RunningServer::start(&home);
    let mut env_client = subscribe_environment(&server);
    let env_vars = [
        env_var_json(H3_PREFIXED_NAME, H3_PREFIXED_VALUE, true),
        env_var_json(H3_MULTILINE_NAME, H3_MULTILINE_VALUE, true),
    ];
    let arguments = [
        "--fail-stderr",
        H3_PART_1,
        "--fail-stderr",
        H3_PART_2,
        "--fail-stderr",
        H3_PART_3,
        "--fail-stderr",
        H3_PART_4,
        "--fail-stderr",
        H3_PART_5,
        "--fail-exit-code",
        H3_EXIT_CODE_ARG,
    ];
    configure_agent_with_env(
        &server,
        &mut env_client,
        "cmd-h3-split-chunks",
        &arguments,
        &env_vars,
        PROVIDER_STATUS_WARNING,
    );
    let output = server.stop_in_order();
    let entry = first_start_error_log(&output.stderr);
    assert_eq!(entry["exit_code"], H3_EXIT_CODE);
    let excerpt = entry["excerpt"].as_str().expect("excerpt text");
    assert!(excerpt.contains(H3_EXPECTED_URL));
    assert!(excerpt.contains(SECRET_MARK));
    assert_stderr_excludes(&output.stderr, &H3_FORBIDDEN, "h3-split-chunks");
}

fn h2_stderr_fixture() -> String {
    [
        "Bearer \"quoted-bearer-466\"",
        "Basic 'quoted-basic-466'",
        r#"Bearer \"escaped-bearer-466\""#,
        "Authorization: Token custom-scheme-466",
        r#"Authorization: Digest username="dig-u-466", response="dig-r-466""#,
        r#"{\"token\":\"json-esc-tok-466\",\"password\":\"json esc pw, 466\"}"#,
        r#"password="spaced pw secret 466""#,
        r#"token="comma,sec,466""#,
        r#""--token" "quoted-flag-sec-466""#,
        r#"["--password", "array flag pw, 466"]"#,
    ]
    .join("\n")
}
