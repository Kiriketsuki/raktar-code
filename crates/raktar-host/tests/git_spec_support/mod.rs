use std::collections::HashMap;
use std::fs;
use std::io::{Read, Write};
use std::path::Path;
use std::thread;
use std::time::Duration;

pub mod limits;
pub mod settings;

const CONTROL_FILE: &str = ".git-standin";
const LOGGED_ENVIRONMENT: [&str; 10] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_COMMON_DIR",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_NAMESPACE",
    "GIT_OPTIONAL_LOCKS",
    "GIT_LITERAL_PATHSPECS",
    "LC_ALL",
];

pub fn standin_program() -> String {
    std::env::current_exe()
        .expect("current test executable")
        .to_string_lossy()
        .into_owned()
}

pub fn write_control(folder: &Path, entries: &[(&str, &str)]) {
    let mut text = String::new();
    for (key, value) in entries {
        text.push_str(key);
        text.push('=');
        text.push_str(value);
        text.push('\n');
    }
    fs::write(folder.join(CONTROL_FILE), text).expect("write standin control");
}

pub fn helper_command(mode: &str, mark: &Path) -> String {
    format!(
        "\"{}\" {} \"{}\"",
        standin_program(),
        mode,
        mark.to_string_lossy()
    )
}

pub fn try_run_mode() -> Option<i32> {
    let arguments: Vec<String> = std::env::args().collect();
    match arguments.get(1).map(String::as_str) {
        Some("--no-optional-locks") => Some(run_standin(&arguments)),
        Some("--helper-mark") => Some(run_mark(arguments.get(2))),
        Some("--helper-clean") => Some(run_clean(arguments.get(2))),
        _ => None,
    }
}

fn run_mark(path: Option<&String>) -> i32 {
    let Some(path) = path else {
        return 1;
    };
    match fs::write(path, b"mark") {
        Ok(()) => 0,
        Err(_error) => 1,
    }
}

fn run_clean(path: Option<&String>) -> i32 {
    if run_mark(path) != 0 {
        return 1;
    }
    let mut input = Vec::new();
    if std::io::stdin().read_to_end(&mut input).is_err() {
        return 1;
    }
    match std::io::stdout().write_all(&input) {
        Ok(()) => 0,
        Err(_error) => 1,
    }
}

fn run_standin(arguments: &[String]) -> i32 {
    let cwd = std::env::current_dir().expect("standin current folder");
    let control = read_control(&cwd);
    let kind = classify(arguments);
    if let Some(log_path) = control.get("log") {
        append_log(log_path, &cwd, arguments, kind);
    }
    let mode = control.get(kind).map(String::as_str).unwrap_or("valid");
    respond(kind, mode, &cwd, requested_path(arguments))
}

fn read_control(folder: &Path) -> HashMap<String, String> {
    let mut entries = HashMap::new();
    let Ok(text) = fs::read_to_string(folder.join(CONTROL_FILE)) else {
        return entries;
    };
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        entries.insert(key.trim().to_string(), value.trim().to_string());
    }
    entries
}

fn classify(arguments: &[String]) -> &'static str {
    let has = |name: &str| arguments.iter().any(|argument| argument == name);
    if has("rev-parse") {
        return if has("--verify") { "head" } else { "info" };
    }
    if has("symbolic-ref") {
        return "branch";
    }
    if has("config") {
        return "config";
    }
    if has("status") {
        return if has("--") {
            "status_file"
        } else {
            "status_repo"
        };
    }
    if has("diff-index") {
        return "numstat_repo";
    }
    if has("diff") {
        let no_index = has("--no-index");
        let numstat = has("--numstat");
        return match (no_index, numstat) {
            (true, true) => "numstat_untracked",
            (true, false) => "patch_untracked",
            (false, true) => "numstat_file",
            (false, false) => "patch_file",
        };
    }
    "other"
}

fn requested_path(arguments: &[String]) -> &str {
    arguments.last().map(String::as_str).unwrap_or("")
}

fn append_log(path: &str, cwd: &Path, arguments: &[String], kind: &str) {
    let mut line = format!(
        "kind={kind}\tcwd={}\targs={}\t",
        cwd.display(),
        arguments.join(" ")
    );
    for name in LOGGED_ENVIRONMENT {
        let value = std::env::var(name).unwrap_or_else(|_error| "<unset>".to_string());
        line.push_str(&format!("{name}={value}\t"));
    }
    line.push('\n');
    if let Ok(mut file) = fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = file.write_all(line.as_bytes());
    }
}

fn respond(kind: &str, mode: &str, cwd: &Path, path: &str) -> i32 {
    if let Some(ms) = mode
        .strip_prefix("sleep:")
        .and_then(|text| text.parse::<u64>().ok())
    {
        thread::sleep(Duration::from_millis(ms));
        let _ = std::io::stdout().write_all(&default_output(kind, cwd, path));
        return 0;
    }
    if let Some(code) = mode
        .strip_prefix("exit:")
        .and_then(|text| text.parse::<i32>().ok())
    {
        let _ = std::io::stderr().write_all(b"standin error\n");
        return code;
    }
    if let Some(result) = respond_stream(mode, kind, cwd, path) {
        return result;
    }
    if mode == "empty" {
        return 0;
    }
    if mode == "untracked_echo" {
        let _ = std::io::stdout().write_all(format!("?? {path}\0").as_bytes());
        return 0;
    }
    if mode == "config_all" {
        let _ = std::io::stdout().write_all(b"all\n");
        return 0;
    }
    if kind == "config" {
        return 1;
    }
    let _ = std::io::stdout().write_all(&default_output(kind, cwd, path));
    0
}

fn respond_stream(mode: &str, kind: &str, cwd: &Path, path: &str) -> Option<i32> {
    if let Some(size) = mode
        .strip_prefix("stderr_fill:")
        .and_then(|text| text.parse::<usize>().ok())
    {
        let _ = std::io::stdout().write_all(&default_output(kind, cwd, path));
        let _ = std::io::stderr().write_all(&vec![b'e'; size]);
        return Some(0);
    }
    respond_stdout_fill(mode, cwd)
}

fn respond_stdout_fill(mode: &str, cwd: &Path) -> Option<i32> {
    if let Some(size) = mode
        .strip_prefix("fill_status:")
        .and_then(|text| text.parse::<usize>().ok())
    {
        let path_length = size.saturating_sub(4);
        let _ = std::io::stdout().write_all(b"?? ");
        let _ = std::io::stdout().write_all(&vec![b'a'; path_length]);
        let _ = std::io::stdout().write_all(b"\0");
        return Some(0);
    }
    if let Some(size) = mode
        .strip_prefix("fill_numstat:")
        .and_then(|text| text.parse::<usize>().ok())
    {
        let path_length = size.saturating_sub(5);
        let _ = std::io::stdout().write_all(b"0\t0\t");
        let _ = std::io::stdout().write_all(&vec![b'a'; path_length]);
        let _ = std::io::stdout().write_all(b"\0");
        return Some(0);
    }
    if let Some(size) = mode
        .strip_prefix("pad_info:")
        .and_then(|text| text.parse::<usize>().ok())
    {
        let prefix = format!("{}\n{}\n", cwd.display(), cwd.join(".git").display());
        let padding = size.saturating_sub(prefix.len());
        let _ = std::io::stdout().write_all(prefix.as_bytes());
        let _ = std::io::stdout().write_all(&vec![b'\n'; padding]);
        return Some(0);
    }
    if let Some(rest) = mode.strip_prefix("fill:") {
        let mut parts = rest.splitn(2, ':');
        let byte = parts
            .next()
            .and_then(|text| text.as_bytes().first().copied());
        let size = parts.next().and_then(|text| text.parse::<usize>().ok());
        if let (Some(byte), Some(size)) = (byte, size) {
            let _ = std::io::stdout().write_all(&vec![byte; size]);
            return Some(0);
        }
    }
    None
}

fn default_output(kind: &str, cwd: &Path, path: &str) -> Vec<u8> {
    match kind {
        "info" => format!("{}\n{}\n", cwd.display(), cwd.join(".git").display()).into_bytes(),
        "branch" => b"main\n".to_vec(),
        "head" => b"deadbeef\n".to_vec(),
        "status_repo" | "numstat_repo" | "status_file" => Vec::new(),
        "numstat_file" => format!("1\t1\t{path}\0").into_bytes(),
        "patch_file" => format!(
            "diff --git a/{path} b/{path}\n--- a/{path}\n+++ b/{path}\n@@ -1 +1 @@\n-old\n+new\n"
        )
        .into_bytes(),
        "numstat_untracked" => format!("1\t0\t\0/dev/null\0{path}\0").into_bytes(),
        "patch_untracked" => format!(
            "diff --git a/{path} b/{path}\nnew file mode 100644\n--- /dev/null\n+++ b/{path}\n@@ -0,0 +1 @@\n+new\n"
        )
        .into_bytes(),
        _ => Vec::new(),
    }
}
