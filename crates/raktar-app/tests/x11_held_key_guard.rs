//! Source guard tests ensuring no production file reads KeyDownEvent.is_held by hand.

use std::fs;
use std::path::{Path, PathBuf};

fn collect_rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).expect("read src dir").flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_rust_files(&path, out);
        } else if path.extension().and_then(|ext| ext.to_str()) == Some("rs") {
            out.push(path);
        }
    }
}

fn strip_line_comments(code: &str) -> String {
    code.lines()
        .map(|line| line.split("//").next().unwrap_or(""))
        .collect::<Vec<_>>()
        .join("\n")
}

fn is_ident_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn contains_ident(text: &str, ident: &str) -> bool {
    let bytes = text.as_bytes();
    let mut start = 0;
    while let Some(offset) = text[start..].find(ident) {
        let pos = start + offset;
        let end = pos + ident.len();
        let before_ok = pos == 0 || !is_ident_byte(bytes[pos - 1]);
        let after_ok = end == bytes.len() || !is_ident_byte(bytes[end]);
        if before_ok && after_ok {
            return true;
        }
        start = pos + 1;
    }
    false
}

fn has_key_down_destructuring_is_held(code: &str) -> bool {
    let mut rest = code;
    while let Some(pos) = rest.find("KeyDownEvent") {
        let after = &rest[pos + "KeyDownEvent".len()..];
        if let Some(body) = after.trim_start().strip_prefix('{')
            && let Some(close) = body.find('}')
            && contains_ident(&body[..close], "is_held")
        {
            return true;
        }
        rest = after;
    }
    false
}

fn has_direct_is_held_field_read(code: &str) -> bool {
    let stripped = strip_line_comments(code);
    for line in stripped.lines() {
        let mut rest = line;
        while let Some(pos) = rest.find(".is_held") {
            let after = &rest[pos + ".is_held".len()..];
            let next = after.chars().next();
            let is_method_or_longer = matches!(next, Some('(' | '_'))
                || next.is_some_and(|ch| ch.is_ascii_alphanumeric());
            if !is_method_or_longer {
                return true;
            }
            rest = after;
        }
    }
    has_key_down_destructuring_is_held(&stripped)
}

#[test]
fn guard_detects_field_read_and_destructuring_and_allows_function_names() {
    assert!(has_direct_is_held_field_read(
        "if event.is_held { return; }"
    ));
    assert!(has_direct_is_held_field_read("repeat: event.is_held,"));
    assert!(has_direct_is_held_field_read(
        "let KeyDownEvent { is_held, .. } = event;"
    ));
    assert!(has_direct_is_held_field_read(
        "let KeyDownEvent {\n    keystroke,\n    is_held: held,\n    ..\n} = event;"
    ));
    assert!(!has_direct_is_held_field_read(
        "fn is_held_activate_key(event: &KeyDownEvent, window: &Window, cx: &App) -> bool {"
    ));
    assert!(!has_direct_is_held_field_read("hold.is_held(\"req-1\")"));
    assert!(!has_direct_is_held_field_read("// event.is_held"));
}

#[test]
fn guard_no_production_file_reads_is_held_by_hand() {
    let src_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    collect_rust_files(&src_dir, &mut files);
    assert!(!files.is_empty());
    for path in files {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if name == "held_key.rs" || name.ends_with("_tests.rs") {
            continue;
        }
        let source = fs::read_to_string(&path).expect("read source file");
        let prod = source.split("#[cfg(test)]").next().unwrap_or(&source);
        assert!(
            !has_direct_is_held_field_read(prod),
            "{} reads KeyDownEvent.is_held by hand. Use held_key::key_event_is_held.",
            path.display()
        );
    }
}
