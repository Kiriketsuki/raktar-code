//! Spec 05 B118, B119, B120, B131 and Spec 15 B190: scrub secrets from process output.

use raktar_messages::LocalAgentEnvironmentVariable;

use crate::provider_worker::{SECRET_MARK, UNREADABLE_URL_MARK};

const HOME_MARK: &str = "~";
const SENSITIVE_EXACT_WORD: &str = "key";
const SENSITIVE_WORD_PARTS: [&str; 6] = [
    "token",
    "secret",
    "password",
    "credential",
    "authorization",
    "apikey",
];
const AUTH_SCHEMES: [&str; 2] = ["bearer", "basic"];
const SECRET_PREFIXES: [&str; 3] = ["sk-", "ghp_", "xox"];
const URL_SCHEMES: [&str; 2] = ["https://", "http://"];
const INVITATION_PATH_SUFFIX: &str = "/join";
const INVITATION_PARAM_PREFIX: &str = "code=";
const MAX_FIELD_LOOKBACK_BYTES: usize = 64;
const WINDOWS_DRIVE_ROOT_LEN: usize = 2;

/// Configuration for scrubbing secrets and home paths from text.
#[derive(Debug, Clone, Default)]
pub(crate) struct ScrubConfig {
    exact_values: Vec<String>,
    home_paths: Vec<String>,
}

impl ScrubConfig {
    /// Build a scrub configuration from launch environment, arguments, and home path.
    pub(crate) fn from_launch(
        environment: &[LocalAgentEnvironmentVariable],
        arguments: &[String],
        home: Option<&str>,
    ) -> Self {
        let mut exact_values = collect_exact_values(environment, arguments);
        normalize_values(&mut exact_values);
        let mut home_paths = collect_home_paths(home);
        normalize_values(&mut home_paths);
        Self {
            exact_values,
            home_paths,
        }
    }

    /// Add one more exact secret value to scrub.
    #[cfg(test)]
    pub(crate) fn with_extra_exact_value(&mut self, value: &str) {
        if value.is_empty() || self.exact_values.iter().any(|existing| existing == value) {
            return;
        }
        self.exact_values.push(value.to_string());
        normalize_values(&mut self.exact_values);
    }

    /// Return the largest character count among all exact secrets and home paths.
    pub(crate) fn max_exact_chars(&self) -> usize {
        self.exact_values
            .iter()
            .chain(self.home_paths.iter())
            .map(|value| value.chars().count())
            .max()
            .unwrap_or(0)
    }

    /// Scrub exact secrets, control characters, URLs, known forms, and home paths.
    pub(crate) fn scrub(&self, raw: &str) -> String {
        let exact = remove_exact_values(raw, &self.exact_values);
        let controls = replace_control_characters(&exact);
        let urls = strip_url_private_parts(&controls);
        let words = mask_after_words(&urls, &AUTH_SCHEMES);
        let prefixes = mask_prefixed_tokens(&words, &SECRET_PREFIXES);
        let fields = mask_field_values(&prefixes);
        let args = mask_sensitive_cli_args(&fields);
        replace_home_paths(&args, &self.home_paths)
    }
}

/// Return true when a variable, field, or flag name looks sensitive.
pub(crate) fn name_looks_sensitive(name: &str) -> bool {
    let stripped = name.trim_start_matches('-').to_ascii_lowercase();
    stripped
        .split(|character: char| !character.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .any(|word| {
            word == SENSITIVE_EXACT_WORD
                || SENSITIVE_WORD_PARTS.iter().any(|part| word.contains(part))
        })
}

fn collect_exact_values(
    environment: &[LocalAgentEnvironmentVariable],
    arguments: &[String],
) -> Vec<String> {
    let mut values = Vec::new();
    for variable in environment {
        if (variable.sensitive || name_looks_sensitive(&variable.name))
            && !variable.value.is_empty()
        {
            values.push(variable.value.clone());
        }
    }
    let mut index = 0usize;
    while let Some(argument) = arguments.get(index) {
        if let Some((left, right)) = argument.split_once('=') {
            if name_looks_sensitive(left) && !right.is_empty() {
                values.push(right.to_string());
            }
            index += 1;
            continue;
        }
        if argument.starts_with('-')
            && name_looks_sensitive(argument)
            && let Some(next) = arguments.get(index + 1)
            && !next.is_empty()
        {
            values.push(next.to_string());
            index += 2;
            continue;
        }
        index += 1;
    }
    values
}

fn collect_home_paths(home: Option<&str>) -> Vec<String> {
    let Some(path) = home else {
        return Vec::new();
    };
    let trimmed = path.trim_end_matches(['/', '\\']);
    if trimmed.is_empty() || is_windows_drive_root(trimmed) {
        return Vec::new();
    }
    let mut paths = vec![trimmed.to_string()];
    if trimmed.contains('\\') {
        paths.push(trimmed.replace('\\', "/"));
    }
    paths
}

fn is_windows_drive_root(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() == WINDOWS_DRIVE_ROOT_LEN
        && bytes.first().is_some_and(u8::is_ascii_alphabetic)
        && bytes.get(1) == Some(&b':')
}

fn normalize_values(values: &mut Vec<String>) {
    values.retain(|value| !value.is_empty());
    values.sort_by(|left, right| right.len().cmp(&left.len()).then_with(|| left.cmp(right)));
    values.dedup();
}

fn remove_exact_values(text: &str, values: &[String]) -> String {
    let mut current = text.to_string();
    for value in values {
        if !value.is_empty() {
            current = current.replace(value, SECRET_MARK);
        }
    }
    current
}

fn replace_control_characters(raw: &str) -> String {
    raw.chars()
        .map(|character| {
            if character.is_control() && !matches!(character, '\t' | '\n' | '\r') {
                ' '
            } else {
                character
            }
        })
        .collect()
}

fn strip_url_private_parts(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut output = String::with_capacity(text.len());
    let mut index = 0usize;
    let mut copied = 0usize;
    while index < bytes.len() {
        let Some(scheme_len) = match_prefix_len(bytes, index, &URL_SCHEMES, true) else {
            index += next_char_len(text, index);
            continue;
        };
        let end = skip_bytes(bytes, index + scheme_len, |byte| !is_url_stop(byte));
        output.push_str(text.get(copied..index).unwrap_or_default());
        let candidate = text.get(index..end).unwrap_or_default();
        output.push_str(&clean_one_url(candidate, scheme_len));
        index = end;
        copied = end;
    }
    output.push_str(text.get(copied..).unwrap_or_default());
    output
}

fn is_url_stop(byte: u8) -> bool {
    byte.is_ascii_whitespace() || matches!(byte, b'"' | b'\'' | b'<' | b'>' | b')' | b']' | b'}')
}

fn clean_one_url(candidate: &str, scheme_len: usize) -> String {
    let Some(rest) = candidate.get(scheme_len..) else {
        return UNREADABLE_URL_MARK.to_string();
    };
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = rest.get(..authority_end).unwrap_or_default();
    let host_port = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    if !is_valid_host_port(host_port) {
        return UNREADABLE_URL_MARK.to_string();
    }
    let tail = rest.get(authority_end..).unwrap_or_default();
    if is_invitation_link(tail) {
        return SECRET_MARK.to_string();
    }
    let path = tail.split(['?', '#']).next().unwrap_or_default();
    let scheme = candidate.get(..scheme_len).unwrap_or_default();
    format!("{scheme}{host_port}{path}")
}

fn is_valid_host_port(host_port: &str) -> bool {
    !host_port.is_empty()
        && host_port
            .bytes()
            .all(|byte| byte.is_ascii_graphic() && byte != b'@')
        && host_port.contains('[') == host_port.contains(']')
}

fn is_invitation_link(tail: &str) -> bool {
    let Some((before_fragment, fragment)) = tail.split_once('#') else {
        return false;
    };
    let path = before_fragment
        .split_once('?')
        .map_or(before_fragment, |(part, _)| part);
    if path != INVITATION_PATH_SUFFIX && !path.ends_with(INVITATION_PATH_SUFFIX) {
        return false;
    }
    fragment.split('&').any(|part| {
        part.get(..INVITATION_PARAM_PREFIX.len())
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(INVITATION_PARAM_PREFIX))
    })
}

fn mask_after_words(text: &str, words: &[&str]) -> String {
    let bytes = text.as_bytes();
    let mut output = String::with_capacity(text.len());
    let mut index = 0usize;
    let mut copied = 0usize;
    while index < bytes.len() {
        let Some(word_len) = word_at(bytes, index, words) else {
            index += next_char_len(text, index);
            continue;
        };
        let value_start = skip_bytes(bytes, index + word_len, is_horizontal_whitespace);
        if value_start == index + word_len {
            index += word_len;
            continue;
        }
        if is_secret_mark_at(text, value_start) {
            index = value_start + SECRET_MARK.len();
            continue;
        }
        let value_end = token_end(bytes, value_start);
        if value_end == value_start {
            index = value_start;
            continue;
        }
        output.push_str(text.get(copied..value_start).unwrap_or_default());
        output.push_str(SECRET_MARK);
        copied = value_end;
        index = value_end;
    }
    output.push_str(text.get(copied..).unwrap_or_default());
    output
}

fn word_at(bytes: &[u8], index: usize, words: &[&str]) -> Option<usize> {
    if index > 0
        && bytes
            .get(index - 1)
            .is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
    {
        return None;
    }
    for word in words {
        let length = word.len();
        if index + length <= bytes.len()
            && bytes
                .get(index..index + length)
                .is_some_and(|part| part.eq_ignore_ascii_case(word.as_bytes()))
            && !bytes
                .get(index + length)
                .is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
        {
            return Some(length);
        }
    }
    None
}

fn mask_prefixed_tokens(text: &str, prefixes: &[&str]) -> String {
    let bytes = text.as_bytes();
    let mut output = String::with_capacity(text.len());
    let mut index = 0usize;
    let mut copied = 0usize;
    while index < bytes.len() {
        if let Some(prefix_len) = match_prefix_len(bytes, index, prefixes, false)
            && is_boundary_before(text, index)
        {
            let end = token_end(bytes, index);
            if end > index + prefix_len {
                output.push_str(text.get(copied..index).unwrap_or_default());
                output.push_str(SECRET_MARK);
                copied = end;
                index = end;
                continue;
            }
        }
        index += next_char_len(text, index);
    }
    output.push_str(text.get(copied..).unwrap_or_default());
    output
}

fn match_prefix_len(
    bytes: &[u8],
    index: usize,
    prefixes: &[&str],
    ignore_case: bool,
) -> Option<usize> {
    for prefix in prefixes {
        let length = prefix.len();
        let matches = bytes.get(index..index + length).is_some_and(|part| {
            if ignore_case {
                part.eq_ignore_ascii_case(prefix.as_bytes())
            } else {
                part == prefix.as_bytes()
            }
        });
        if index + length <= bytes.len() && matches {
            return Some(length);
        }
    }
    None
}

fn is_boundary_before(text: &str, index: usize) -> bool {
    if index == 0 {
        return true;
    }
    text.get(..index)
        .and_then(|before| before.chars().next_back())
        .is_some_and(|character| {
            !character.is_alphanumeric() && character != '_' && character != '-'
        })
}

fn mask_field_values(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut output = String::with_capacity(text.len());
    let mut index = 0usize;
    let mut copied = 0usize;
    while index < bytes.len() {
        if !bytes
            .get(index)
            .is_some_and(|byte| *byte == b':' || *byte == b'=')
        {
            index += next_char_len(text, index);
            continue;
        }
        if !field_name_before_sensitive(text, index) {
            index += 1;
            continue;
        }
        let value_start = skip_bytes(bytes, index + 1, |byte| {
            is_horizontal_whitespace(byte) || matches!(byte, b'"' | b'\'')
        });
        let value_start = skip_scheme(bytes, text, value_start);
        if is_secret_mark_at(text, value_start) {
            index = value_start + SECRET_MARK.len();
            continue;
        }
        let value_end = token_end(bytes, value_start);
        if value_end == value_start {
            index = value_start.max(index + 1);
            continue;
        }
        output.push_str(text.get(copied..value_start).unwrap_or_default());
        output.push_str(SECRET_MARK);
        copied = value_end;
        index = value_end;
    }
    output.push_str(text.get(copied..).unwrap_or_default());
    output
}

fn field_name_before_sensitive(text: &str, separator: usize) -> bool {
    let start = floor_char_boundary(text, separator.saturating_sub(MAX_FIELD_LOOKBACK_BYTES));
    let fragment = text
        .get(start..separator)
        .unwrap_or_default()
        .trim_end_matches([' ', '\t', '"', '\'', '`']);
    let field_name: String = fragment
        .chars()
        .rev()
        .take_while(|character| {
            character.is_ascii_alphanumeric() || matches!(*character, '_' | '-' | '.')
        })
        .collect::<String>()
        .chars()
        .rev()
        .collect();
    !field_name.is_empty() && name_looks_sensitive(&field_name)
}

fn skip_scheme(bytes: &[u8], text: &str, start: usize) -> usize {
    for scheme in AUTH_SCHEMES {
        let end = start + scheme.len();
        if text
            .get(start..end)
            .is_some_and(|word| word.eq_ignore_ascii_case(scheme))
            && bytes
                .get(end)
                .is_some_and(|byte| is_horizontal_whitespace(*byte))
        {
            let token_start = skip_bytes(bytes, end, is_horizontal_whitespace);
            if is_secret_mark_at(text, token_start) || token_end(bytes, token_start) > token_start {
                return token_start;
            }
        }
    }
    start
}

fn mask_sensitive_cli_args(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut output = String::with_capacity(text.len());
    let mut index = 0usize;
    let mut copied = 0usize;
    while index < bytes.len() {
        if bytes.get(index) != Some(&b'-') || !is_boundary_before(text, index) {
            index += next_char_len(text, index);
            continue;
        }
        let flag_stop = skip_bytes(bytes, index, is_flag_byte);
        let flag = text.get(index..flag_stop).unwrap_or_default();
        if !name_looks_sensitive(flag) {
            index = flag_stop.max(index + 1);
            continue;
        }
        let mut value_start = skip_bytes(bytes, flag_stop, is_horizontal_whitespace);
        if value_start == flag_stop {
            index = flag_stop;
            continue;
        }
        if bytes
            .get(value_start)
            .is_some_and(|byte| matches!(*byte, b'"' | b'\''))
        {
            value_start += 1;
        }
        if is_secret_mark_at(text, value_start) {
            index = value_start + SECRET_MARK.len();
            continue;
        }
        let value_end = token_end(bytes, value_start);
        if value_end == value_start {
            index = value_start;
            continue;
        }
        output.push_str(text.get(copied..value_start).unwrap_or_default());
        output.push_str(SECRET_MARK);
        copied = value_end;
        index = value_end;
    }
    output.push_str(text.get(copied..).unwrap_or_default());
    output
}

fn is_flag_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.')
}

fn replace_home_paths(text: &str, home_paths: &[String]) -> String {
    let mut current = text.to_string();
    for home in home_paths {
        if !home.is_empty() {
            current = replace_home_path(&current, home);
        }
    }
    current
}

#[cfg(windows)]
fn replace_home_path(text: &str, home: &str) -> String {
    replace_ascii_case_insensitive(text, home, HOME_MARK)
}

#[cfg(not(windows))]
fn replace_home_path(text: &str, home: &str) -> String {
    text.replace(home, HOME_MARK)
}

// ASCII case folding preserves UTF-8 byte lengths, so matching keeps char boundaries.
#[cfg(any(windows, test))]
fn replace_ascii_case_insensitive(text: &str, needle: &str, replacement: &str) -> String {
    if needle.is_empty() {
        return text.to_string();
    }
    let haystack = text.as_bytes();
    let target = needle.as_bytes();
    let mut output = String::with_capacity(text.len());
    let mut index = 0usize;
    let mut copied = 0usize;
    while index + target.len() <= haystack.len() {
        if haystack
            .get(index..index + target.len())
            .is_some_and(|slice| slice.eq_ignore_ascii_case(target))
        {
            output.push_str(text.get(copied..index).unwrap_or_default());
            output.push_str(replacement);
            index += target.len();
            copied = index;
        } else {
            index += next_char_len(text, index);
        }
    }
    output.push_str(text.get(copied..).unwrap_or_default());
    output
}

fn is_secret_mark_at(text: &str, start: usize) -> bool {
    let end = start + SECRET_MARK.len();
    if text.get(start..end) != Some(SECRET_MARK) {
        return false;
    }
    text.as_bytes()
        .get(end)
        .is_none_or(|byte| is_token_stop(*byte))
}

fn is_horizontal_whitespace(byte: u8) -> bool {
    byte == b' ' || byte == b'\t'
}

fn is_token_stop(byte: u8) -> bool {
    byte.is_ascii_whitespace()
        || matches!(
            byte,
            b',' | b';' | b'&' | b'"' | b'\'' | b'>' | b')' | b'}' | b']'
        )
}

fn token_end(bytes: &[u8], start: usize) -> usize {
    skip_bytes(bytes, start, |byte| !is_token_stop(byte))
}

fn skip_bytes(bytes: &[u8], start: usize, predicate: impl Fn(u8) -> bool) -> usize {
    let mut index = start;
    while bytes.get(index).is_some_and(|byte| predicate(*byte)) {
        index += 1;
    }
    index
}

fn next_char_len(text: &str, index: usize) -> usize {
    text.get(index..)
        .and_then(|rest| rest.chars().next())
        .map_or(1, char::len_utf8)
}

fn floor_char_boundary(text: &str, mut index: usize) -> usize {
    while index > 0 && !text.is_char_boundary(index) {
        index -= 1;
    }
    index
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env_var(name: &str, value: &str, sensitive: bool) -> LocalAgentEnvironmentVariable {
        LocalAgentEnvironmentVariable {
            name: name.to_string(),
            value: value.to_string(),
            sensitive,
            redacted: false,
        }
    }

    #[test]
    fn name_looks_sensitive_matches_expected_names() {
        let sensitive = [
            "MY_API_KEY",
            "x-api-key",
            "API_KEY",
            "ACCESS_TOKEN",
            "AUTHORIZATION",
            "CREDENTIAL",
            "PASSWORD",
            "SECRET",
            "TOKEN",
            "--token",
            "--password",
            "--api-key",
            "--access-token",
            "--client-secret",
            "MY_APIKEY",
        ];
        for name in sensitive {
            assert!(name_looks_sensitive(name), "expected sensitive: {name}");
        }
        let plain = [
            "PATH",
            "HOME",
            "--models",
            "--turn-script",
            "--pid-file",
            "KEYBOARD_LAYOUT",
            "AUTHOR_NAME",
        ];
        for name in plain {
            assert!(!name_looks_sensitive(name), "expected plain: {name}");
        }
    }

    #[test]
    fn b118_b190_removes_exact_values_longest_first() {
        let env = [
            env_var("SHORT_VAL", "sec", true),
            env_var("LONG_VAL", "sec-long-value", true),
        ];
        let mut config = ScrubConfig::from_launch(&env, &[], None);
        config.with_extra_exact_value("extra-session-cred");

        let cleaned = config.scrub("a=sec-long-value b=sec c=extra-session-cred");
        assert_eq!(cleaned, "a=[redacted] b=[redacted] c=[redacted]");
        assert_eq!(
            config.max_exact_chars(),
            "extra-session-cred".chars().count()
        );
    }

    #[test]
    fn b119_b131_from_launch_collects_unflagged_vars_and_sensitive_args() {
        let env = [
            env_var("MY_API_KEY", "unflagged-key-val", false),
            env_var("PATH", "/usr/bin", false),
        ];
        let args = vec![
            "--token=eq-tok-val".to_string(),
            "--password".to_string(),
            "next-pw-val".to_string(),
            "--models".to_string(),
            "keep-model-name".to_string(),
        ];
        let config = ScrubConfig::from_launch(&env, &args, None);
        let raw = "unflagged-key-val eq-tok-val next-pw-val /usr/bin keep-model-name";
        let cleaned = config.scrub(raw);

        assert_eq!(
            cleaned,
            "[redacted] [redacted] [redacted] /usr/bin keep-model-name"
        );
    }

    #[test]
    fn b119_b131_text_patterns_mask_unflagged_args_without_launch_values() {
        let config = ScrubConfig::default();
        let raw = "cmd --token=tok-eq --token tok-sp --password pw-sp -api-key \"k-q\" --models m1";
        let cleaned = config.scrub(raw);

        assert_eq!(
            cleaned,
            "cmd --token=[redacted] --token [redacted] --password [redacted] -api-key \"[redacted]\" --models m1"
        );
    }

    #[test]
    fn b120_masks_invitation_links_auth_headers_and_prefixed_tokens() {
        let config = ScrubConfig::default();
        let raw = "invite=https://host.test/join#code=ABCD \
            team=https://host.test/org/join?v=1#a=1&CODE=EFGH \
            Bearer bearer-1 Authorization: Basic basic-1 \
            x-api-key: key-1 foo=sk-abc (ghp_123) [xoxb-456]";
        let cleaned = config.scrub(raw);

        for secret in [
            "ABCD", "EFGH", "bearer-1", "basic-1", "key-1", "sk-abc", "ghp_123", "xoxb-456",
        ] {
            assert!(!cleaned.contains(secret), "leaked secret: {secret}");
        }
        assert!(cleaned.contains("invite=[redacted]"));
        assert!(cleaned.contains("team=[redacted]"));
        assert!(cleaned.contains("Authorization: Basic [redacted] x-api-key: [redacted]"));
        assert!(!cleaned.contains("Basic [redacted]]"));
        assert!(cleaned.contains("foo=[redacted]"));
        assert!(cleaned.contains("([redacted])"));
        assert!(cleaned.contains("[[redacted]]"));
    }

    #[test]
    fn b120_cleans_urls_and_marks_unreadable_urls() {
        let config = ScrubConfig::default();
        let cleaned = config.scrub(
            "See https://user:pass@example.com:8080/path?q=1#frag and http://[bad and http://host/rejoin#code=ok",
        );

        assert!(cleaned.contains("https://example.com:8080/path"));
        assert!(!cleaned.contains("user:pass"));
        assert!(!cleaned.contains("q=1"));
        assert!(!cleaned.contains("frag"));
        assert!(cleaned.contains(UNREADABLE_URL_MARK));
        assert!(cleaned.contains("http://host/rejoin"));
    }

    #[test]
    fn b131_masks_all_named_field_forms() {
        let config = ScrubConfig::default();
        let raw = "access_token: at1 access token: at2 api_key=ak1 api key: ak2 \
            Authorization: az1 credential=cr1 password=\"pw1\" secret=se1 token: tk1 \
            keyboard_layout: us author_name=pat";
        let cleaned = config.scrub(raw);

        for secret in [
            "at1", "at2", "ak1", "ak2", "az1", "cr1", "pw1", "se1", "tk1",
        ] {
            assert!(!cleaned.contains(secret), "leaked field value: {secret}");
        }
        assert!(cleaned.contains("password=\"[redacted]\""));
        assert!(cleaned.contains("keyboard_layout: us"));
        assert!(cleaned.contains("author_name=pat"));
    }

    #[test]
    fn b120_does_not_mask_prefix_inside_word_or_bare_prefix() {
        let config = ScrubConfig::default();
        let cleaned = config.scrub("disk-1 my_sk-2 a-ghp_3 sk- xox");
        assert_eq!(cleaned, "disk-1 my_sk-2 a-ghp_3 sk- xox");
    }

    #[test]
    fn b130_replaces_control_chars_and_keeps_tab_and_line_ends() {
        let config = ScrubConfig::default();
        assert_eq!(config.scrub("a\tb\nc\r\u{0001}\u{0007}d"), "a\tb\nc\r  d");
    }

    #[test]
    fn home_path_replacement_handles_unix_windows_and_ignores_roots() {
        let unix = ScrubConfig::from_launch(&[], &[], Some("/home/alice/"));
        assert_eq!(unix.scrub("open /home/alice/work"), "open ~/work");
        assert_eq!(unix.max_exact_chars(), "/home/alice".chars().count());

        let windows = ScrubConfig::from_launch(&[], &[], Some("E:\\Homes\\Alice\\"));
        assert!(windows.home_paths.contains(&"E:\\Homes\\Alice".to_string()));
        assert!(windows.home_paths.contains(&"E:/Homes/Alice".to_string()));
        #[cfg(windows)]
        {
            assert_eq!(windows.scrub("e:\\homes\\alice\\work"), "~\\work");
            assert_eq!(windows.scrub("e:/homes/alice/work"), "~/work");
        }
        #[cfg(not(windows))]
        {
            assert_eq!(windows.scrub("E:\\Homes\\Alice\\work"), "~\\work");
            assert_eq!(windows.scrub("E:/Homes/Alice/work"), "~/work");
        }

        for root in ["", "/", "\\", "E:", "E:\\", "e:/"] {
            let empty = ScrubConfig::from_launch(&[], &[], Some(root));
            assert!(
                empty.home_paths.is_empty(),
                "root should be ignored: {root}"
            );
        }
    }

    #[test]
    fn case_insensitive_replace_handles_non_ascii_safely() {
        let out = replace_ascii_case_insensitive(
            "café E:\\Homes\\José\\work e:\\homes\\josé\\src",
            "E:\\Homes\\José",
            HOME_MARK,
        );
        assert_eq!(out, "café ~\\work ~\\src");
    }
}
