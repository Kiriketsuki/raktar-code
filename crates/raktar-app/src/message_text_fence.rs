//! Fence info line parsing for code block language and title (spec 11 B68, B69).

const DEFAULT_CODE_LANGUAGE: &str = "text";
const TITLE_FIELD_PREFIXES: [&str; 3] = ["filename=", "file=", "title="];

pub fn fence_info(info: &str) -> (String, Option<String>) {
    let trimmed = info.trim_start();
    let (first, rest) = split_first_word(trimmed);
    let language = if first.is_empty() {
        DEFAULT_CODE_LANGUAGE.to_string()
    } else {
        first.to_string()
    };
    if first.is_empty() {
        return (language, None);
    }
    let mut field = None;
    let mut file = None;
    scan_fence_words(rest, &mut field, &mut file);
    (language, field.or(file))
}

fn split_first_word(text: &str) -> (&str, &str) {
    match text.find(char::is_whitespace) {
        Some(index) => (
            text.get(..index).unwrap_or(""),
            text.get(index..).unwrap_or(""),
        ),
        None => (text, ""),
    }
}

fn scan_fence_words(rest: &str, field: &mut Option<String>, file: &mut Option<String>) {
    let mut pos = 0usize;
    while pos < rest.len() {
        let untrimmed = rest.get(pos..).unwrap_or("");
        let trimmed = untrimmed.trim_start();
        pos += untrimmed.len() - trimmed.len();
        if trimmed.is_empty() {
            break;
        }
        if let Some(prefix_len) = field_prefix_len(trimmed) {
            let value_start = pos + prefix_len;
            let after_eq = rest.get(value_start..).unwrap_or("");
            pos = scan_field_value(rest, value_start, after_eq, field);
            if pos == value_start && after_eq.is_empty() {
                break;
            }
            continue;
        }
        let token_len = trimmed.find(char::is_whitespace).unwrap_or(trimmed.len());
        let word = trimmed.get(..token_len).unwrap_or("");
        if file.is_none() && is_file_name_word(word) {
            *file = Some(word.to_string());
        }
        pos += token_len.max(1);
    }
}

fn field_prefix_len(word: &str) -> Option<usize> {
    for name in TITLE_FIELD_PREFIXES {
        if word
            .get(..name.len())
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(name))
        {
            return Some(name.len());
        }
    }
    None
}

fn scan_field_value(
    rest: &str,
    value_start: usize,
    after_eq: &str,
    field: &mut Option<String>,
) -> usize {
    let Some(first) = after_eq.chars().next() else {
        return value_start;
    };
    if first == '"' || first == '\'' {
        let Some(close) = after_eq.get(1..).and_then(|tail| tail.find(first)) else {
            return rest.len();
        };
        let value = after_eq.get(1..1 + close).unwrap_or("");
        if !value.trim().is_empty() && field.is_none() {
            *field = Some(value.to_string());
        }
        return value_start + 1 + close + first.len_utf8();
    }
    let end = after_eq.find(char::is_whitespace).unwrap_or(after_eq.len());
    let value = after_eq.get(..end).unwrap_or("");
    if !value.is_empty() && field.is_none() {
        *field = Some(value.to_string());
    }
    value_start + end
}

fn is_file_name_word(word: &str) -> bool {
    if word.is_empty() || word.starts_with('/') || word.starts_with('\\') {
        return false;
    }
    if !word.chars().all(is_file_name_char) {
        return false;
    }
    let Some(dot) = word.rfind('.') else {
        return false;
    };
    let extension = word.get(dot + 1..).unwrap_or("");
    !extension.is_empty() && extension.chars().all(|ch| ch.is_alphanumeric())
}

fn is_file_name_char(ch: char) -> bool {
    ch.is_alphanumeric() || matches!(ch, '_' | '@' | '.' | '/' | '-')
}
