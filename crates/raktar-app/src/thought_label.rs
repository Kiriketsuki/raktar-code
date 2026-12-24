//! Closed active thought label of spec 11 B76.

use crate::tool_row_texts as texts;
use crate::tool_rows::cut_label;

const HEADING_MAX_DEPTH: usize = 6;
const ABBREVIATIONS: [&str; 9] = [
    "e.g.", "i.e.", "etc.", "vs.", "mr.", "mrs.", "ms.", "dr.", "no.",
];

pub fn thought_label(text: &str) -> String {
    let candidate = match heading_of(text) {
        Some(heading) => heading,
        None => first_sentence(text),
    };
    let label = cut_label(candidate);
    if label.is_empty() {
        texts::KIND_REASONING.to_string()
    } else {
        label
    }
}

fn heading_of(text: &str) -> Option<String> {
    let line = text.lines().map(str::trim).find(|line| !line.is_empty())?;
    let depth = line.chars().take_while(|ch| *ch == '#').count();
    if depth == 0 || depth > HEADING_MAX_DEPTH {
        return None;
    }
    let rest = line.get(depth..)?.strip_prefix(' ')?;
    let heading = rest.trim_end_matches('#').trim();
    (!heading.is_empty()).then(|| flatten(heading))
}

fn first_sentence(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    for (index, ch) in chars.iter().enumerate() {
        if !matches!(ch, '.' | '!' | '?') {
            continue;
        }
        let next = chars.get(index + 1).copied();
        let boundary = next.is_none_or(|ch| ch.is_whitespace());
        if boundary && !is_abbreviation(&chars, index) {
            let sentence: String = chars.iter().take(index + 1).collect();
            return flatten(&sentence);
        }
    }
    flatten(text)
}

fn is_abbreviation(chars: &[char], dot_index: usize) -> bool {
    let mut start = dot_index;
    while start > 0 {
        let Some(prev) = chars.get(start - 1).copied() else {
            break;
        };
        if prev.is_alphanumeric() || prev == '.' {
            start -= 1;
        } else {
            break;
        }
    }
    let token: String = chars
        .iter()
        .skip(start)
        .take(dot_index + 1 - start)
        .collect();
    let lower = token.to_ascii_lowercase();
    if ABBREVIATIONS.contains(&lower.as_str()) {
        return true;
    }
    let body = lower.trim_end_matches('.');
    if !body.is_empty() && body.chars().all(|ch| ch.is_ascii_digit()) && at_line_start(chars, start)
    {
        return true;
    }
    body.chars().count() == 1 && body.chars().all(|ch| ch.is_alphabetic())
}

fn at_line_start(chars: &[char], start: usize) -> bool {
    let mut index = start;
    while index > 0 {
        let Some(prev) = chars.get(index - 1).copied() else {
            break;
        };
        if prev == '\n' {
            return true;
        }
        if !prev.is_whitespace() {
            return false;
        }
        index -= 1;
    }
    true
}

fn flatten(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tool_rows::LABEL_MAX_CHARS;

    #[test]
    fn b76_h9_thought_label_table() {
        let cases = [
            ("# Release plan\n\nStep one. Step two.", "Release plan"),
            ("## Step one\nbody", "Step one"),
            ("Check the build. Then tag it.", "Check the build."),
            ("First one! Second two.", "First one!"),
            ("Is it done? Yes.", "Is it done?"),
            ("Run the checks and wait", "Run the checks and wait"),
            ("First line\nsecond line. Next.", "First line second line."),
            (
                "Use e.g. cargo test to check. Then done.",
                "Use e.g. cargo test to check.",
            ),
            ("Use e.g. x.", "Use e.g. x."),
            ("Read the file. It is short.", "Read the file."),
            ("1. Check the build.", "1. Check the build."),
            ("1. Check the build. Then tag it.", "1. Check the build."),
            ("Step 1. Check the build.", "Step 1."),
        ];
        for (text, expected) in cases {
            assert_eq!(thought_label(text), expected, "{text:?}");
        }
        let long = "word ".repeat(100);
        let label = thought_label(&long);
        assert_eq!(label.chars().count(), LABEL_MAX_CHARS);
        assert!(label.ends_with('…'));
    }
}
