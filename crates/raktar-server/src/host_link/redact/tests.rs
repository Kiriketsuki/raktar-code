//! Unit tests for launch secret scrubbing and redaction rules.

use raktar_messages::LocalAgentEnvironmentVariable;

use super::{ScrubConfig, name_looks_sensitive};
use crate::provider_worker::{SECRET_MARK, UNREADABLE_URL_MARK};

const TEST_WIN_HOME: &str = "E:\\Homes\\Alice";
const TEST_UNIX_HOME: &str = "/home/alice";

fn env_var(name: &str, value: &str, sensitive: bool) -> LocalAgentEnvironmentVariable {
    LocalAgentEnvironmentVariable {
        name: name.to_string(),
        value: value.to_string(),
        sensitive,
        redacted: false,
    }
}

fn owned_args(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| (*item).to_string()).collect()
}

fn assert_masked(output: &str, secrets: &[&str], context: &str) {
    assert!(
        output.contains(SECRET_MARK),
        "{context}: missing mark in {output:?}"
    );
    for secret in secrets {
        assert!(
            !output.contains(secret),
            "{context}: leaked {secret:?} in {output:?}"
        );
    }
}

#[test]
fn h1_short_exact_secret_does_not_break_bearer_or_field_patterns() {
    let bearer_cfg = ScrubConfig::from_launch(&[env_var("MY_KEY", "a", true)], &[], None);
    let bearer_out = bearer_cfg.scrub("Bearer supersecret999");
    assert_masked(&bearer_out, &["supersecret999"], "short bearer");
    assert!(!bearer_out.replace(SECRET_MARK, "").contains('a'));

    let field_cfg = ScrubConfig::from_launch(&[env_var("MY_KEY", "o", true)], &[], None);
    let field_out = field_cfg.scrub("password=hunter2");
    assert_masked(&field_out, &["hunter2"], "short field");
    assert!(!field_out.replace(SECRET_MARK, "").contains('o'));

    let token_cfg = ScrubConfig::from_launch(&[env_var("MY_TOKEN", "token", true)], &[], None);
    let token_out = token_cfg.scrub("access_token=tok999");
    assert_masked(&token_out, &["tok999"], "token word");
    assert!(!token_out.replace(SECRET_MARK, "").contains("token"));

    let red_cfg = ScrubConfig::from_launch(&[env_var("MY_KEY", "red", true)], &[], None);
    let red_out = red_cfg.scrub("Bearer secret466");
    assert_eq!(red_out, format!("Bearer {SECRET_MARK}"));

    let e_cfg = ScrubConfig::from_launch(&[env_var("MY_KEY", "e", true)], &[], None);
    let e_prefixed = e_cfg.scrub("sk-secret466");
    assert_eq!(e_prefixed, SECRET_MARK);
    let e_field = e_cfg.scrub("token=secret466");
    assert_masked(&e_field, &["secret466"], "mark letter e");
    assert!(e_field.ends_with(SECRET_MARK));
    assert!(!e_field.replace(SECRET_MARK, "").contains('e'));
    assert_eq!(e_field.matches(SECRET_MARK).count(), 2);
}

#[test]
fn h2_masks_quoted_bearer_basic_and_any_authorization_scheme() {
    let config = ScrubConfig::default();
    let cases: [(&str, &[&str]); 8] = [
        ("Bearer \"tok123\"", &["tok123"]),
        ("Basic 'tok456'", &["tok456"]),
        ("Bearer \\\"tok789\\\"", &["tok789"]),
        ("Authorization: Token tok-a", &["tok-a"]),
        (
            "Authorization: Digest username=\"u1\", response=\"r1\"",
            &["u1", "r1"],
        ),
        (
            "Authorization: AWS4-HMAC-SHA256 Credential=c1, Signature=s1",
            &["c1", "s1"],
        ),
        ("\"Authorization\": \"Custom sec1\"", &["sec1"]),
        ("\\\"Authorization\\\":\\\"Custom sec2\\\"", &["sec2"]),
    ];
    for (input, secrets) in cases {
        let output = config.scrub(input);
        assert_masked(&output, secrets, input);
    }
}

#[test]
fn h2_masks_escaped_json_debug_quotes_spaces_commas_and_quoted_flags() {
    let config = ScrubConfig::default();
    let cases: [(&str, &[&str]); 10] = [
        ("\\\"token\\\":\\\"sec-json\\\"", &["sec-json"]),
        (
            "\\\"password\\\": \\\"my secret, here\\\"",
            &["my secret", "here"],
        ),
        ("password=\"my secret\"", &["my secret"]),
        ("token=\"abc,def\"", &["abc", "def"]),
        ("token='x y, z'", &["x y", "z"]),
        ("\"--token\" \"q-sec-1\"", &["q-sec-1"]),
        ("'--token' 'q-sec-2'", &["q-sec-2"]),
        ("\\\"--token\\\" \\\"q-sec-3\\\"", &["q-sec-3"]),
        ("[\"--token\", \"arr-sec-1\"]", &["arr-sec-1"]),
        ("[\"--password\", \"arr sec, 2\"]", &["arr sec", "2"]),
    ];
    for (input, secrets) in cases {
        let output = config.scrub(input);
        assert_masked(&output, secrets, input);
    }
}

#[test]
fn h4_scrub_config_debug_hides_secrets_and_home_paths() {
    let environment = [
        env_var("API_KEY", "debug-env-secret-466", true),
        env_var("MY_TOKEN", "debug-unflagged-466", false),
    ];
    let arguments = owned_args(&[
        "--password",
        "debug-arg-secret-466",
        "--api-key=debug-inline-466",
    ]);
    let config = ScrubConfig::from_launch(&environment, &arguments, Some(TEST_WIN_HOME));
    let debug = format!("{config:?}");
    assert!(!debug.is_empty());
    for hidden in [
        "debug-env-secret-466",
        "debug-unflagged-466",
        "debug-arg-secret-466",
        "debug-inline-466",
        TEST_WIN_HOME,
        "Alice",
    ] {
        assert!(!debug.contains(hidden), "debug leaked {hidden:?}: {debug}");
    }
}

#[test]
fn name_looks_sensitive_matches_b131_words_and_ignores_plain_names() {
    for sensitive in [
        "ACCESS_TOKEN",
        "ACCESS-TOKEN",
        "api_key",
        "API_KEY",
        "api-key",
        "authorization",
        "credential",
        "password",
        "MY_SECRET",
        "session_token",
        "x-api-key",
        "access token",
        "api key",
    ] {
        assert!(name_looks_sensitive(sensitive), "expected {sensitive}");
    }
    for plain in ["PATH", "HOME", "RUST_LOG", "PORT", "HOST", "MODEL", "color"] {
        assert!(!name_looks_sensitive(plain), "unexpected {plain}");
    }
}

#[test]
fn b118_exact_values_match_longest_first_and_track_max_exact_chars() {
    let mut config = ScrubConfig::from_launch(&[], &[], None);
    let short = "abc";
    let long = "abc-def-ghi";
    config.with_extra_exact_value(short);
    config.with_extra_exact_value(long);
    assert_eq!(config.max_exact_chars(), long.chars().count());

    let only_long = config.scrub("seen abc-def-ghi");
    assert_eq!(only_long, format!("seen {SECRET_MARK}"));

    let both = config.scrub("seen abc-def-ghi and abc");
    assert_eq!(both.matches(SECRET_MARK).count(), 2);
    assert!(!both.contains(long));
    assert!(!both.contains("-def-ghi"));
    assert!(!both.contains(short));
}

#[test]
fn b190_unflagged_sensitive_env_vars_and_cli_arguments_are_removed() {
    let environment = [
        env_var("CUSTOM_THING", "flagged-val-1", true),
        env_var("SERVICE_TOKEN", "unflagged-val-2", false),
        env_var("PLAIN_MODE", "plain-visible", false),
    ];
    let arguments = owned_args(&[
        "--token",
        "arg-val-next",
        "--api-key=arg-val-inline",
        "--secret:arg-val-colon",
        "--mode",
        "fast",
    ]);
    let config = ScrubConfig::from_launch(&environment, &arguments, None);
    let raw = [
        "flagged-val-1",
        "unflagged-val-2",
        "arg-val-next",
        "arg-val-inline",
        "arg-val-colon",
        "plain-visible",
        "fast",
    ]
    .join(" ");
    let output = config.scrub(&raw);
    assert_masked(
        &output,
        &[
            "flagged-val-1",
            "unflagged-val-2",
            "arg-val-next",
            "arg-val-inline",
            "arg-val-colon",
        ],
        "b190 launch secrets",
    );
    assert!(output.contains("plain-visible"));
    assert!(output.contains("fast"));
}

#[test]
fn b120_masks_invitation_links_and_prefixed_tokens() {
    let config = ScrubConfig::default();
    let invite = config.scrub("open https://host.test/join#code=ABCD2345");
    assert_masked(&invite, &["ABCD2345"], "invitation link");

    let prefixed = config.scrub("sk-live-abc123 ghp_xyz987 xoxb-12345-abc");
    assert_masked(
        &prefixed,
        &["sk-live-abc123", "ghp_xyz987", "xoxb-12345-abc"],
        "prefixed tokens",
    );
    assert!(prefixed.matches(SECRET_MARK).count() >= 3);
}

#[test]
fn b130_replaces_control_chars_and_strips_url_private_parts() {
    let config = ScrubConfig::default();
    assert_eq!(config.scrub("a\tb\nc\r\u{0001}\u{0007}d"), "a\tb\nc\r  d");

    let cleaned = config.scrub("https://alice:pw99@example.com:8443/v1/api?token=qt1#frag1");
    assert!(cleaned.contains("https://example.com:8443/v1/api"));
    for hidden in ["alice", "pw99", "qt1", "frag1"] {
        assert!(
            !cleaned.contains(hidden),
            "url leaked {hidden:?}: {cleaned}"
        );
    }

    let unreadable = config.scrub("bad http://[broken");
    assert!(!unreadable.contains("[broken"));
    assert!(unreadable.contains(UNREADABLE_URL_MARK) || unreadable.contains(SECRET_MARK));
}

#[test]
fn b131_masks_bearer_basic_x_api_key_and_named_fields() {
    let config = ScrubConfig::default();
    let auth = config.scrub("Bearer btok123 Basic bas456 x-api-key: xkey789");
    assert_masked(&auth, &["btok123", "bas456", "xkey789"], "auth headers");
    assert!(auth.matches(SECRET_MARK).count() >= 3);

    let fields = config.scrub(
        "access_token=at1\napi_key: ak2\nauthorization=au3\ncredential=cr4\npassword=pw5\nsecret: sc6\ntoken=tk7",
    );
    assert_masked(
        &fields,
        &["at1", "ak2", "au3", "cr4", "pw5", "sc6", "tk7"],
        "named fields",
    );
    assert!(fields.matches(SECRET_MARK).count() >= 7);
}

#[test]
fn b120_rewrites_unix_and_windows_home_paths_to_tilde() {
    let unix = ScrubConfig::from_launch(&[], &[], Some(TEST_UNIX_HOME));
    let unix_out = unix.scrub("opened /home/alice/work/file.rs");
    assert_eq!(unix_out, "opened ~/work/file.rs");
    assert!(!unix_out.contains(TEST_UNIX_HOME));

    let win = ScrubConfig::from_launch(&[], &[], Some(TEST_WIN_HOME));
    let win_out = win.scrub("opened E:\\Homes\\Alice\\work\\file.rs");
    assert!(win_out.contains("~\\work\\file.rs"));
    assert!(!win_out.contains(TEST_WIN_HOME));
    assert!(!win_out.contains("Alice"));
}

#[test]
fn h3_scrub_trimmed_masks_leading_fragment_when_front_was_trimmed() {
    let config = ScrubConfig::default();
    let trimmed = config.scrub_trimmed("leftover_secret_tail ok", true, false);
    assert_masked(&trimmed, &["leftover_secret_tail"], "trimmed front");
    assert!(trimmed.ends_with(" ok"));

    let partial = config.scrub_trimmed("partial_secret_word more\nsafe_line", true, true);
    assert_masked(
        &partial,
        &["partial_secret_word", "more"],
        "leading partial line",
    );
    assert!(partial.ends_with("\nsafe_line"));

    let intact = config.scrub_trimmed("normal output", false, false);
    assert_eq!(intact, "normal output");
}

#[test]
fn f2_cli_argument_separators_compound_flag_and_adjacent_flags() {
    let inline_args = owned_args(&["--token:YWJj=", "--token:YWJjZA==", "--secret:abc=def"]);
    let inline_cfg = ScrubConfig::from_launch(&[], &inline_args, None);
    for secret in ["YWJj=", "YWJjZA==", "abc=def"] {
        let output = inline_cfg.scrub(secret);
        assert_masked(&output, &[secret], "colon separator");
    }

    let compound_args = owned_args(&["--auth:token", "MY_SECRET"]);
    let compound_cfg = ScrubConfig::from_launch(&[], &compound_args, None);
    let compound_out = compound_cfg.scrub("MY_SECRET");
    assert_masked(&compound_out, &["MY_SECRET"], "compound flag");

    let adjacent_args = owned_args(&["--use-token", "--password", "REAL_PW"]);
    let adjacent_cfg = ScrubConfig::from_launch(&[], &adjacent_args, None);
    let adjacent_out = adjacent_cfg.scrub("REAL_PW");
    assert_masked(&adjacent_out, &["REAL_PW"], "adjacent flags");
}

#[test]
fn f4_authorization_equals_and_debug_escaped_inner_quotes() {
    let config = ScrubConfig::default();
    let auth = config.scrub("AUTHORIZATION=Token mysecret123");
    assert_masked(&auth, &["Token", "mysecret123"], "authorization equals");

    let cases: [(&str, &[&str]); 3] = [
        (r#"{\"token\":\"ab\\\"cd\"}"#, &["ab", "cd"]),
        (r#"{\"token\":\"ab\\\\\"}"#, &["ab"]),
        (r#"{\"token\":\"ab\\\\\\\"cd\"}"#, &["ab", "cd"]),
    ];
    let expected = r#"{\"token\":\"[redacted]\"}"#;
    for (input, hidden) in cases {
        let output = config.scrub(input);
        assert_masked(&output, hidden, input);
        assert_eq!(output, expected, "{input}");
    }
}
