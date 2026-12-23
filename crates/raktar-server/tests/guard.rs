// Guard for raktar-messages and raktar-core. The test lives in raktar-server.
use std::fs;
use std::path::{Path, PathBuf};

const GUARDED_CRATES: &[&str] = &["raktar-messages", "raktar-core"];
const ALLOWED_DERIVES: &str = "Debug Clone Copy PartialEq Eq PartialOrd Ord Hash Default";
const BANNED_TOKENS: &str = concat!(
    "unsafe dyn union Instant SystemTime RandomState thread_rng getrandom ",
    "std::io std::fs std::net std::process std::os std::env std::time std::thread ",
    "std::random rand:: getrandom:: print! println! eprint! eprintln! dbg! thread_local!",
);

fn allowed_dependencies(crate_name: &str) -> &'static [&'static str] {
    match crate_name {
        "raktar-core" => &["raktar-messages"],
        _ => &[],
    }
}

#[test]
fn guarded_crates_follow_the_rules() {
    let crates_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates folder");
    for crate_name in GUARDED_CRATES {
        let crate_dir = crates_dir.join(crate_name);
        let manifest = fs::read_to_string(crate_dir.join("Cargo.toml")).expect("read manifest");
        let findings = check_manifest(&manifest, allowed_dependencies(crate_name));
        assert!(findings.is_empty(), "{crate_name} manifest: {findings:?}");
        assert!(
            !crate_dir.join("build.rs").exists(),
            "{crate_name} has a build script"
        );
        let mut sources = Vec::new();
        collect_rust_files(&crate_dir.join("src"), &mut sources);
        assert!(!sources.is_empty(), "{crate_name} has no source files");
        for path in sources {
            let source = fs::read_to_string(&path).expect("read source");
            let findings = check_source(&source);
            assert!(findings.is_empty(), "{}: {findings:?}", path.display());
        }
    }
}

fn collect_rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).expect("read source folder") {
        let path = entry.expect("source entry").path();
        if path.is_dir() {
            collect_rust_files(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

fn is_ident_char(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn contains_token(text: &str, token: &str) -> bool {
    let bytes = text.as_bytes();
    let starts_word = token
        .chars()
        .next()
        .is_some_and(|ch| ch.is_ascii_alphanumeric() || ch == '_');
    let ends_word = token
        .chars()
        .last()
        .is_some_and(|ch| ch.is_ascii_alphanumeric() || ch == '_');
    text.match_indices(token).any(|(index, _)| {
        let before_ok = index == 0 || !is_ident_char(bytes[index - 1]);
        let after_index = index + token.len();
        let after_ok = after_index >= bytes.len() || !is_ident_char(bytes[after_index]);
        (!starts_word || before_ok) && (!ends_word || after_ok)
    })
}

fn strip_comments(source: &str) -> String {
    let chars: Vec<char> = source.chars().collect();
    let mut out = String::new();
    let mut i = 0usize;
    while i < chars.len() {
        let ch = chars[i];
        if ch == '/' && chars.get(i + 1) == Some(&'/') {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
        } else if ch == '/' && chars.get(i + 1) == Some(&'*') {
            i = skip_block_comment(&chars, i);
            out.push(' ');
        } else if starts_literal(&chars, i) {
            i = copy_literal(&chars, i, &mut out);
        } else {
            out.push(ch);
            i += 1;
        }
    }
    out
}

fn starts_literal(chars: &[char], i: usize) -> bool {
    chars[i] == '"'
        || (chars[i] == '\''
            && (chars.get(i + 1) == Some(&'\\') || chars.get(i + 2) == Some(&'\'')))
}

fn skip_block_comment(chars: &[char], start: usize) -> usize {
    let mut depth = 1usize;
    let mut i = start + 2;
    while i < chars.len() && depth > 0 {
        if chars[i] == '/' && chars.get(i + 1) == Some(&'*') {
            depth += 1;
            i += 2;
        } else if chars[i] == '*' && chars.get(i + 1) == Some(&'/') {
            depth -= 1;
            i += 2;
        } else {
            i += 1;
        }
    }
    i
}

fn copy_literal(chars: &[char], start: usize, out: &mut String) -> usize {
    let ch = chars[start];
    out.push(ch);
    let mut i = start + 1;
    while i < chars.len() {
        let current = chars[i];
        out.push(current);
        i += 1;
        if current == '\\' {
            if let Some(escaped) = chars.get(i) {
                out.push(*escaped);
                i += 1;
            }
        } else if current == ch {
            break;
        }
    }
    i
}

fn check_derives(code: &str) -> Vec<String> {
    let mut findings = Vec::new();
    let mut rest = code;
    while let Some(start) = rest.find("#[derive(") {
        let after = &rest[start + "#[derive(".len()..];
        let Some(end) = after.find(')') else {
            findings.push("banned derive: unclosed derive".to_string());
            break;
        };
        for item in after[..end].split(',') {
            let name = item.trim();
            if !name.is_empty() && !ALLOWED_DERIVES.split_whitespace().any(|item| item == name) {
                findings.push(format!("banned derive: {name}"));
            }
        }
        rest = &after[end..];
    }
    findings
}

fn check_source(source: &str) -> Vec<String> {
    let code = strip_comments(source);
    let mut findings = Vec::new();
    for token in BANNED_TOKENS.split_whitespace() {
        if contains_token(&code, token) {
            findings.push(format!("banned token: {token}"));
        }
    }
    let words: Vec<&str> = code
        .split(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_'))
        .filter(|token| !token.is_empty())
        .collect();
    if words.windows(2).any(|pair| pair == ["static", "mut"]) {
        findings.push("banned construct: static mut".to_string());
    }
    if words.windows(2).any(|pair| pair == ["extern", "crate"]) {
        findings.push("banned construct: extern crate".to_string());
    }
    if code.contains("proc_macro") {
        findings.push("banned construct: procedural macro".to_string());
    }
    findings.extend(check_derives(&code));
    findings
}

fn is_dependency_section(section: &str) -> bool {
    section == "dependencies"
        || section == "dev-dependencies"
        || section == "build-dependencies"
        || section.ends_with(".dependencies")
        || section.ends_with(".dev-dependencies")
        || section.ends_with(".build-dependencies")
}

fn check_manifest(manifest: &str, allowed_deps: &[&str]) -> Vec<String> {
    let mut findings = Vec::new();
    let mut section = String::new();
    let mut has_workspace_lints = false;
    for raw in manifest.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            section = line
                .trim_matches(|ch| ch == '[' || ch == ']')
                .trim()
                .to_string();
            if is_dependency_section(&section) && section != "dependencies" {
                findings.push(format!("banned dependency section: [{section}]"));
            }
            continue;
        }
        if is_dependency_section(&section) {
            if !is_allowed_dependency_entry(&section, line, allowed_deps) {
                findings.push(format!("banned dependency entry: {line}"));
            }
            continue;
        }
        check_manifest_pair(&section, line, &mut findings, &mut has_workspace_lints);
    }
    if !has_workspace_lints {
        findings.push("missing [lints] workspace = true".to_string());
    }
    findings
}

fn is_allowed_dependency_entry(section: &str, line: &str, allowed_deps: &[&str]) -> bool {
    if section != "dependencies" {
        return false;
    }
    let Some((name, value)) = line.split_once('=') else {
        return false;
    };
    let (name, value) = (name.trim(), value.trim());
    let expected = format!("{{ path = \"../{name}\" }}");
    allowed_deps.contains(&name) && value == expected
}

fn check_manifest_pair(
    section: &str,
    line: &str,
    findings: &mut Vec<String>,
    has_workspace_lints: &mut bool,
) {
    let Some((key, value)) = line.split_once('=') else {
        return;
    };
    let (key, value) = (key.trim(), value.trim());
    if key == "build" {
        findings.push(format!("banned build script: {line}"));
    }
    if key == "proc-macro" && value == "true" {
        findings.push("banned procedural macro: proc-macro = true".to_string());
    }
    if section == "lints" && key == "workspace" && value == "true" {
        *has_workspace_lints = true;
    }
}

#[test]
fn checker_flags_each_banned_construct() {
    let samples = [
        ("unsafe", "fn run() { unsafe { } }"),
        ("dyn", "fn run(value: &dyn Clone) {}"),
        ("static mut", "static mut COUNT: u32 = 0;"),
        ("union", "union Bits { raw: u32 }"),
        ("procedural macro", "use proc_macro::TokenStream;"),
        ("io", "use std::fs::read_to_string;"),
        ("io macro", "fn run() { println!(\"x\"); }"),
        ("clock", "use std::time::Instant;"),
        ("random", "use std::collections::hash_map::RandomState;"),
        ("thread", "use std::thread::spawn;"),
        ("extern crate", "extern crate std;"),
        ("environment", "use std::env::var;"),
        ("derive", "#[derive(serde::Serialize)] struct Row;"),
    ];
    for (name, sample) in samples {
        let findings = check_source(sample);
        assert!(!findings.is_empty(), "{name} sample was not flagged");
    }
}

#[test]
fn checker_ignores_comments_and_accepts_clean_source() {
    let source = r#"
// unsafe dyn static mut union
/* use std::fs::*; use std::time::Instant; */
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Sample {
    text: &'static str,
}
"#;
    let findings = check_source(source);
    assert!(findings.is_empty(), "{findings:?}");
}

#[test]
fn checker_flags_manifest_problems() {
    let cases = [
        (
            "[package]\nname = \"x\"\n\n[dependencies]\nserde = \"1\"\n",
            "dependency",
        ),
        ("[package]\nname = \"x\"\nbuild = \"build.rs\"\n", "build"),
        (
            "[package]\nname = \"x\"\n\n[lib]\nproc-macro = true\n",
            "procedural macro",
        ),
    ];
    for (manifest, needle) in cases {
        let findings = check_manifest(manifest, &[]);
        assert!(
            findings.iter().any(|finding| finding.contains(needle)),
            "{findings:?}"
        );
    }
    let clean = "[package]\nname = \"x\"\nversion.y = \"1\"\n\n[lints]\nworkspace = true\n";
    let findings = check_manifest(clean, &[]);
    assert!(findings.is_empty(), "{findings:?}");
}

#[test]
fn checker_allows_only_listed_path_dependencies() {
    let manifest = "[package]\nname = \"raktar-core\"\n\n[dependencies]\nraktar-messages = { path = \"../raktar-messages\" }\n\n[lints]\nworkspace = true\n";
    let findings = check_manifest(manifest, &["raktar-messages"]);
    assert!(findings.is_empty(), "{findings:?}");

    let extra = "[package]\nname = \"x\"\n\n[dependencies]\nserde = { path = \"../serde\" }\n\n[lints]\nworkspace = true\n";
    let findings = check_manifest(extra, &["raktar-messages"]);
    assert!(!findings.is_empty(), "unlisted dependency passed");

    let wrong_path = "[package]\nname = \"x\"\n\n[dependencies]\nraktar-messages = \"1\"\n\n[lints]\nworkspace = true\n";
    let findings = check_manifest(wrong_path, &["raktar-messages"]);
    assert!(!findings.is_empty(), "non path dependency passed");

    let dev = "[package]\nname = \"x\"\n\n[dev-dependencies]\nraktar-messages = { path = \"../raktar-messages\" }\n\n[lints]\nworkspace = true\n";
    let findings = check_manifest(dev, &["raktar-messages"]);
    assert!(!findings.is_empty(), "dev dependency passed");
}

#[test]
fn wire_thread_event_types_match_the_core_thread_event_types() {
    assert_eq!(
        raktar_wire::THREAD_CREATED_EVENT,
        raktar_core::THREAD_CREATED_EVENT
    );
    assert_eq!(
        raktar_wire::THREAD_DELETED_EVENT,
        raktar_core::THREAD_DELETED_EVENT
    );
    assert_eq!(
        raktar_wire::THREAD_RENAMED_EVENT,
        raktar_core::THREAD_RENAMED_EVENT
    );
    assert_eq!(
        raktar_wire::THREAD_RETIRED_EVENT,
        raktar_core::THREAD_RETIRED_EVENT
    );
    assert_eq!(
        raktar_wire::ACTIVITY_ITEM_CHANGED_EVENT,
        raktar_core::ACTIVITY_ITEM_CHANGED_EVENT
    );
    for expected in [
        raktar_wire::THREAD_CREATED_EVENT,
        raktar_wire::THREAD_DELETED_EVENT,
        raktar_wire::THREAD_RENAMED_EVENT,
        raktar_wire::THREAD_RETIRED_EVENT,
        raktar_wire::ACTIVITY_ITEM_CHANGED_EVENT,
    ] {
        assert!(
            raktar_wire::THREAD_EVENT_TYPES.contains(&expected),
            "wire thread event list is missing: {expected}"
        );
    }
    for wire_type in raktar_wire::THREAD_EVENT_TYPES {
        assert!(
            raktar_core::THREAD_EVENT_TYPES.contains(&wire_type),
            "wire thread event type is missing from the core list: {wire_type}"
        );
    }
    let mut seen = Vec::new();
    for core_type in raktar_core::THREAD_EVENT_TYPES {
        assert!(
            !seen.contains(&core_type),
            "duplicate core thread event type: {core_type}"
        );
        seen.push(core_type);
    }
}
