mod agent_error_output_support;
mod common;
mod conversation_support;
mod engine_support;

use agent_error_output_support::{
    SECRET_MARK, assert_home_path_redacted, assert_stderr_excludes, env_var_json,
    run_warning_start_failure, write_temp_file,
};
use common::TempHome;
use raktar_launch::home_folder_from_env;
use serde_json::Value;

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
const H3_URL_PAD_LEN: usize = 12_270;
const H3_PREFIX_PAD_LEN: usize = 12_285;
const H3_EXPECTED_URL: &str = "https://example.test/api";
const H3_PREFIXED_SK_NAME: &str = "PREFIXED_SK_466";
const H3_PREFIXED_SK_VALUE: &str = "sk-part1,SECRET_TAIL";
const H3_PREFIXED_HOME_NAME: &str = "PREFIXED_HOME_466";
const H3_MULTILINE_NAME: &str = "MULTILINE_SEC_466";
const H3_MULTILINE_VALUE: &str = "sk-multihead466\nMULTI_TAIL_466";
const H3_MULTILINE_FILE: &str = "h3-multiline-edge.txt";
const H3_MULTILINE_HEAD_PAD: usize = 8_179;
const H3_MULTILINE_TAIL_PAD: usize = 4_081;
const H3_SPACED_PW_FILE: &str = "h3-spaced-password-edge.txt";
const H3_SPACED_PW_HEAD_PAD: usize = 4_100;
const H3_SPACED_PW_TAIL_PAD: usize = 8_165;

const F1_EXIT_CODE: i64 = 8;
const F1_EXIT_CODE_ARG: &str = "8";
const F1_CUT_PREFIX_PAD: usize = 1_022;
const F1_CUT_TAIL_PAD: usize = 8_167;
const F1_CUT_QUOTED_TAIL_PAD: usize = 8_172;
const F1_UNCLOSED_QUOTE_REPEATS: usize = 1_188;
const F1_LONG_AUTH_REPEATS: usize = 1_530;
const F1_LONG_AUTH_EXTRA_REPEATS: usize = 6;
const F1_LONG_AUTH_UNIT_LEN: usize = 6;

const F2_EXIT_CODE: i64 = 5;
const F2_EXIT_CODE_ARG: &str = "5";
const F2_FORBIDDEN: [&str; 5] = [
    "YWJj=",
    "YWJjZA==",
    "abc=def",
    "MY_COMPOUND_SECRET_466",
    "REAL_PW_466",
];

const F4_EXIT_CODE: i64 = 9;
const F4_EXIT_CODE_ARG: &str = "9";
const F4_STDERR_FILE: &str = "f4-auth-eq-escaped.txt";
const F4_ESCAPED_SHORT: &str = r#"ab\\\"cd"#;
const F4_FORBIDDEN: [&str; 4] = ["mysecret123", "ab_f4", "cd_f4_tail", F4_ESCAPED_SHORT];

#[test]
fn h1_short_overlapping_secrets_do_not_break_later_patterns() {
    let content = [
        "Bearer supersecret999",
        "password=hunter2secret",
        "access_token=tokensecret888",
    ]
    .join("\n");
    let env_vars = [
        env_var_json(H1_SHORT_KEY_NAME, H1_SHORT_KEY_VALUE, true),
        env_var_json(H1_OTHER_KEY_NAME, H1_OTHER_KEY_VALUE, true),
        env_var_json(H1_TOKEN_KEY_NAME, H1_TOKEN_KEY_VALUE, true),
    ];
    let (stderr, entry) = run_stderr_file_case(
        "h1-short-overlapping-secrets",
        "cmd-h1-overlapping",
        H1_STDERR_FILE,
        &content,
        &env_vars,
        H1_EXIT_CODE,
        H1_EXIT_CODE_ARG,
    );
    let excerpt = entry["excerpt"].as_str().expect("excerpt text");
    assert!(excerpt.contains(SECRET_MARK));
    let unmasked = excerpt.replace(SECRET_MARK, "");
    assert!(!unmasked.contains(H1_SHORT_KEY_VALUE));
    assert!(!unmasked.contains(H1_OTHER_KEY_VALUE));
    assert!(!unmasked.contains(H1_TOKEN_KEY_VALUE));
    assert_stderr_excludes(&stderr, &H1_FORBIDDEN, "h1-overlapping");
}

#[test]
fn h2_quoted_escaped_and_authorization_scheme_patterns_removed() {
    let content = h2_stderr_fixture();
    let (stderr, entry) = run_stderr_file_case(
        "h2-quoted-escaped-schemes",
        "cmd-h2-schemes",
        H2_STDERR_FILE,
        &content,
        &[],
        H2_EXIT_CODE,
        H2_EXIT_CODE_ARG,
    );
    let excerpt = entry["excerpt"].as_str().expect("excerpt text");
    assert!(excerpt.contains(SECRET_MARK));
    assert_stderr_excludes(&stderr, &H2_FORBIDDEN, "h2-schemes");
}

#[test]
fn h3_url_query_and_fragment_split_across_compaction_chunks() {
    let pad = "x".repeat(H3_URL_PAD_LEN);
    let query_chunk = format!("{pad} {H3_EXPECTED_URL}?k=");
    let (stderr, entry) = run_chunk_pair_case(
        "h3-url-query",
        "cmd-h3-url-query",
        &query_chunk,
        "URL_QUERY_SEC_466 end",
        &[],
    );
    let excerpt = entry["excerpt"].as_str().expect("excerpt text");
    assert!(excerpt.contains(H3_EXPECTED_URL));
    assert_stderr_excludes(&stderr, &["URL_QUERY_SEC_466"], "h3-url-query");

    let fragment_chunk = format!("{pad} {H3_EXPECTED_URL}#");
    let (stderr, entry) = run_chunk_pair_case(
        "h3-url-fragment",
        "cmd-h3-url-fragment",
        &fragment_chunk,
        "URL_FRAG_SEC_466 end",
        &[],
    );
    let excerpt = entry["excerpt"].as_str().expect("excerpt text");
    assert!(excerpt.contains(H3_EXPECTED_URL));
    assert_stderr_excludes(&stderr, &["URL_FRAG_SEC_466"], "h3-url-fragment");

    let invite_chunk = format!("{pad} https://example.test/join#code=PART1");
    let (stderr, entry) = run_chunk_pair_case(
        "h3-url-invite",
        "cmd-h3-url-invite",
        &invite_chunk,
        "&extra=INVITE_TAIL_466 end",
        &[],
    );
    let excerpt = entry["excerpt"].as_str().expect("excerpt text");
    assert!(excerpt.contains(SECRET_MARK));
    assert_stderr_excludes(&stderr, &["PART1", "INVITE_TAIL_466"], "h3-url-invite");
}

#[test]
fn h3_pattern_prefixed_exact_secret_split_across_compaction_chunks() {
    let pad = "x".repeat(H3_PREFIX_PAD_LEN);
    let sk_env = [env_var_json(
        H3_PREFIXED_SK_NAME,
        H3_PREFIXED_SK_VALUE,
        true,
    )];
    let sk_chunk = format!("{pad} sk-part1");
    let (stderr, entry) = run_chunk_pair_case(
        "h3-prefixed-sk",
        "cmd-h3-prefixed-sk",
        &sk_chunk,
        ",SECRET_TAIL end",
        &sk_env,
    );
    let excerpt = entry["excerpt"].as_str().expect("excerpt text");
    assert!(excerpt.contains(SECRET_MARK));
    assert_stderr_excludes(&stderr, &["sk-part1", "SECRET_TAIL"], "h3-prefixed-sk");

    let home_dir = home_folder_from_env(|name| std::env::var_os(name)).expect("home folder");
    let home_text = home_dir.to_string_lossy().into_owned();
    let sep = std::path::MAIN_SEPARATOR;
    let home_secret = format!("{home_text}{sep}secret_tail");
    let home_env = [env_var_json(H3_PREFIXED_HOME_NAME, &home_secret, true)];
    let home_chunk = format!("{pad} {home_text}");
    let home_tail = format!("{sep}secret_tail end");
    let (stderr, entry) = run_chunk_pair_case(
        "h3-prefixed-home",
        "cmd-h3-prefixed-home",
        &home_chunk,
        &home_tail,
        &home_env,
    );
    let excerpt = entry["excerpt"].as_str().expect("excerpt text");
    assert!(excerpt.contains(SECRET_MARK));
    assert_stderr_excludes(&stderr, &["secret_tail"], "h3-prefixed-home");
    assert_home_path_redacted(excerpt, &stderr, &home_text, "h3-prefixed-home");
}

#[test]
fn h3_multiline_secret_newline_split_at_compaction_edge() {
    let content = format!(
        "{} sk-multihead466\nMULTI_TAIL_466 {}",
        "a".repeat(H3_MULTILINE_HEAD_PAD),
        "b".repeat(H3_MULTILINE_TAIL_PAD)
    );
    let env_vars = [env_var_json(H3_MULTILINE_NAME, H3_MULTILINE_VALUE, true)];
    let (stderr, entry) = run_stderr_file_case(
        "h3-multiline-edge",
        "cmd-h3-multiline-edge",
        H3_MULTILINE_FILE,
        &content,
        &env_vars,
        H3_EXIT_CODE,
        H3_EXIT_CODE_ARG,
    );
    let excerpt = entry["excerpt"].as_str().expect("excerpt text");
    assert!(excerpt.contains(SECRET_MARK));
    assert_stderr_excludes(
        &stderr,
        &["sk-multihead466", "MULTI_TAIL_466"],
        "h3-multiline-edge",
    );
}

#[test]
fn h3_spaced_password_split_at_compaction_edge() {
    let content = format!(
        "{}password = SPACED_PW_466&sk-{}",
        "a".repeat(H3_SPACED_PW_HEAD_PAD),
        "T".repeat(H3_SPACED_PW_TAIL_PAD)
    );
    let (stderr, entry) = run_stderr_file_case(
        "h3-spaced-password-edge",
        "cmd-h3-spaced-pw-edge",
        H3_SPACED_PW_FILE,
        &content,
        &[],
        H3_EXIT_CODE,
        H3_EXIT_CODE_ARG,
    );
    let excerpt = entry["excerpt"].as_str().expect("excerpt text");
    assert!(excerpt.contains(SECRET_MARK));
    assert_stderr_excludes(
        &stderr,
        &["SPACED_PW_466", "TTTT"],
        "h3-spaced-password-edge",
    );
}

#[test]
fn f1_raw_front_trim_masks_cut_keywords_unclosed_quote_and_long_auth_header() {
    let home_len = home_folder_from_env(|name| std::env::var_os(name))
        .map_or(0, |path| path.to_string_lossy().chars().count());
    for (label, content, forbidden) in f1_real_server_cases(home_len) {
        let file_name = format!("{label}.txt");
        let (stderr, entry) = run_stderr_file_case(
            label,
            label,
            &file_name,
            &content,
            &[],
            F1_EXIT_CODE,
            F1_EXIT_CODE_ARG,
        );
        let excerpt = entry["excerpt"].as_str().expect("excerpt text");
        assert!(
            excerpt.contains(SECRET_MARK),
            "{label}: missing redaction mark"
        );
        assert_stderr_excludes(&stderr, forbidden, label);
    }
}

fn f1_real_server_cases(home_len: usize) -> [(&'static str, String, &'static [&'static str]); 6] {
    let p = "a".repeat(F1_CUT_PREFIX_PAD);
    let s = format!("{} ", "a".repeat(F1_CUT_PREFIX_PAD - 1));
    let t = "T".repeat(F1_CUT_TAIL_PAD + home_len);
    let qt = "T".repeat(F1_CUT_QUOTED_TAIL_PAD + home_len);
    let rep =
        F1_LONG_AUTH_REPEATS + (home_len / F1_LONG_AUTH_UNIT_LEN) + F1_LONG_AUTH_EXTRA_REPEATS;
    [
        (
            "f1-cut-bearer-glued",
            format!("{p}Bearer SUPER_SECRET_466 Bearer {t}"),
            &["SUPER_SECRET_466", "TTTT"],
        ),
        (
            "f1-cut-bearer-spaced",
            format!("{s}Bearer SUPER_SECRET_466 Bearer {t}"),
            &["SUPER_SECRET_466", "TTTT"],
        ),
        (
            "f1-cut-x-api-key",
            format!("{s}x-api-key: SUPER_SECRET_466 Bearer {t}"),
            &["SUPER_SECRET_466", "TTTT"],
        ),
        (
            "f1-cut-password",
            format!("{s}password: \"my secret\" Bearer {qt}"),
            &["my secret", "TTTT"],
        ),
        (
            "f1-unclosed-quote",
            format!(
                "password=\"{}",
                "SECRETQ ".repeat(F1_UNCLOSED_QUOTE_REPEATS)
            ),
            &["SECRETQ"],
        ),
        (
            "f1-long-auth",
            format!(
                "Authorization: Digest {}SECRET_RESPONSE_999\n",
                "param ".repeat(rep)
            ),
            &["SECRET_RESPONSE_999"],
        ),
    ]
}

#[test]
fn f2_cli_argument_separators_compound_flag_and_adjacent_flags_removed() {
    let home = TempHome::new("f2-cli-args");
    let arguments = [
        "--fail-stderr-dump-env-args",
        "--token:YWJj=",
        "--token:YWJjZA==",
        "--secret:abc=def",
        "--auth:token",
        "MY_COMPOUND_SECRET_466",
        "--use-token",
        "--password",
        "REAL_PW_466",
        "--fail-exit-code",
        F2_EXIT_CODE_ARG,
    ];
    let (stderr, entry) = run_warning_start_failure(&home, "cmd-f2-cli-args", &arguments, &[]);
    assert_eq!(entry["exit_code"], F2_EXIT_CODE);
    let excerpt = entry["excerpt"].as_str().expect("excerpt text");
    assert!(excerpt.contains(SECRET_MARK));
    assert_stderr_excludes(&stderr, &F2_FORBIDDEN, "f2-cli-args");
}

#[test]
fn f4_authorization_equals_and_debug_escaped_inner_quotes_removed() {
    let content = [
        "AUTHORIZATION=Token mysecret123",
        r#"{\"token\":\"ab_f4\\\"cd_f4_tail\"}"#,
        r#"{\"token\":\"ab\\\"cd\"}"#,
    ]
    .join("\n");
    let (stderr, entry) = run_stderr_file_case(
        "f4-auth-eq-escaped",
        "cmd-f4-auth-eq",
        F4_STDERR_FILE,
        &content,
        &[],
        F4_EXIT_CODE,
        F4_EXIT_CODE_ARG,
    );
    let excerpt = entry["excerpt"].as_str().expect("excerpt text");
    assert!(excerpt.contains(SECRET_MARK));
    assert!(
        !excerpt.contains("cd"),
        "f4-auth-eq-escaped: excerpt leaked cd"
    );
    assert_stderr_excludes(&stderr, &F4_FORBIDDEN, "f4-auth-eq-escaped");
}

fn run_chunk_pair_case(
    home_label: &str,
    command_id: &str,
    first_chunk: &str,
    second_chunk: &str,
    env_vars: &[Value],
) -> (Vec<String>, Value) {
    let home = TempHome::new(home_label);
    let arguments = [
        "--fail-stderr",
        first_chunk,
        "--fail-stderr",
        second_chunk,
        "--fail-exit-code",
        H3_EXIT_CODE_ARG,
    ];
    let (stderr, entry) = run_warning_start_failure(&home, command_id, &arguments, env_vars);
    assert_eq!(entry["exit_code"], H3_EXIT_CODE);
    (stderr, entry)
}

fn run_stderr_file_case(
    home_label: &str,
    command_id: &str,
    file_name: &str,
    content: &str,
    env_vars: &[Value],
    expected_exit_code: i64,
    exit_code_arg: &str,
) -> (Vec<String>, Value) {
    let home = TempHome::new(home_label);
    let file_path = write_temp_file(&home, file_name, content);
    let arguments = [
        "--fail-stderr-file",
        &file_path,
        "--fail-exit-code",
        exit_code_arg,
    ];
    let (stderr, entry) = run_warning_start_failure(&home, command_id, &arguments, env_vars);
    assert_eq!(entry["exit_code"], expected_exit_code);
    (stderr, entry)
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
