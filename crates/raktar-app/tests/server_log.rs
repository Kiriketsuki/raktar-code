use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use raktar_app::app_log;
use raktar_app::launcher::{LauncherConfig, LocalServerLauncher};
use raktar_app::server_binary::find_server_binary;
use raktar_app::startup_secret::current_window_number;
use raktar_app::supervision::SupervisionState;
use raktar_wire::{
    CHECK_REQUEST, CREATE_THREAD, Envelope, EnvelopeKind, LOCAL_AGENT_SETTINGS_UPDATE,
    PAYLOAD_FIELD_DISPLAY_NAME, PROJECT_CREATE, SEND_MESSAGE, SESSION_START, encode_http,
};
use serde_json::{Value, json};

const TEST_TIMEOUT: Duration = Duration::from_secs(30);
const POLL_INTERVAL: Duration = Duration::from_millis(20);
const HTTP_TIMEOUT: Duration = Duration::from_secs(10);
const HEADER_END: &[u8] = b"\r\n\r\n";
const READ_CHUNK_BYTES: usize = 8 * 1024;
const RARE_WORD: &str = "ZQ7RARE451MESSAGE";
const AGENT_SECRET: &str = "ZQ7SECRET451VALUE";
const PANIC_SECRET: &str = "ZQ7PANIC451SECRET";
const LOCAL_PROVIDER_ID: &str = "local-acp";

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

struct TempHome {
    path: PathBuf,
}

impl TempHome {
    fn new(name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-app-server-log-{name}-{}-{id}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create temp home");
        Self { path }
    }
}

impl Drop for TempHome {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

struct Response {
    status: u16,
    body: Vec<u8>,
}

fn fake_agent_path() -> PathBuf {
    if let Some(path) = std::env::var_os("RAKTAR_FAKE_AGENT_BIN") {
        return PathBuf::from(path);
    }
    let current = std::env::current_exe().expect("current exe");
    let name = format!("raktar-fake-agent{}", std::env::consts::EXE_SUFFIX);
    let mut folder = current.parent();
    while let Some(ancestor) = folder {
        let candidate = ancestor.join(&name);
        if candidate.is_file() {
            return candidate;
        }
        folder = ancestor.parent();
    }
    panic!("raktar-fake-agent binary was not found");
}

fn post(port: u16, path: &str, headers: &[(&str, &str)], body: &[u8]) -> Response {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect to server");
    stream
        .set_read_timeout(Some(HTTP_TIMEOUT))
        .expect("read timeout");
    stream
        .set_write_timeout(Some(HTTP_TIMEOUT))
        .expect("write timeout");
    let mut head = format!(
        "POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\nContent-Length: {}\r\n",
        body.len()
    );
    for (name, value) in headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes()).expect("write head");
    stream.write_all(body).expect("write body");
    let raw = read_reply(&mut stream);
    parse_response(&raw)
}

fn read_reply(stream: &mut TcpStream) -> Vec<u8> {
    let mut raw = Vec::new();
    let mut chunk = [0_u8; READ_CHUNK_BYTES];
    loop {
        if reply_complete(&raw) {
            return raw;
        }
        match stream.read(&mut chunk) {
            Ok(0) => return raw,
            Ok(count) => raw.extend_from_slice(&chunk[..count]),
            Err(_) => return raw,
        }
    }
}

fn reply_complete(raw: &[u8]) -> bool {
    let Some(split) = raw.windows(HEADER_END.len()).position(|w| w == HEADER_END) else {
        return false;
    };
    let Ok(head) = std::str::from_utf8(&raw[..split]) else {
        return false;
    };
    let Some(length) = content_length(head) else {
        return false;
    };
    raw.len() >= split + HEADER_END.len() + length
}

fn content_length(head: &str) -> Option<usize> {
    head.split("\r\n").find_map(|line| {
        let (name, value) = line.split_once(':')?;
        if !name.eq_ignore_ascii_case("content-length") {
            return None;
        }
        value.trim().parse().ok()
    })
}

fn parse_response(raw: &[u8]) -> Response {
    let split = raw
        .windows(HEADER_END.len())
        .position(|w| w == HEADER_END)
        .expect("response header end");
    let head = std::str::from_utf8(&raw[..split]).expect("response head");
    let status = head
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|value| value.parse::<u16>().ok())
        .expect("response status");
    Response {
        status,
        body: raw[split + HEADER_END.len()..].to_vec(),
    }
}

fn start_session(port: u16, startup_token: &str) -> String {
    let envelope = Envelope::new(
        EnvelopeKind::Command,
        Some("session-log-start".to_string()),
        SESSION_START,
        json!({"startup_token": startup_token}),
    )
    .expect("session envelope");
    let body = encode_http(&envelope).expect("encode session");
    let response = post(
        port,
        "/v1/session/start",
        &[("Content-Type", "application/json")],
        &body,
    );
    assert_eq!(response.status, 200, "session start failed");
    let value: Value = serde_json::from_slice(&response.body).expect("session JSON");
    value["payload"]["session_token"]
        .as_str()
        .expect("session token")
        .to_string()
}

fn command(port: u16, session: &str, id: &str, name: &str, payload: Value) -> Value {
    let envelope = Envelope::new(EnvelopeKind::Command, Some(id.to_string()), name, payload)
        .expect("command envelope");
    let body = encode_http(&envelope).expect("encode command");
    let auth = format!("Bearer {session}");
    let response = post(
        port,
        "/v1/commands",
        &[
            ("Content-Type", "application/json"),
            ("Authorization", &auth),
        ],
        &body,
    );
    assert_eq!(
        response.status,
        200,
        "{name} failed: {}",
        String::from_utf8_lossy(&response.body)
    );
    let value: Value = serde_json::from_slice(&response.body).expect("reply JSON");
    assert_eq!(value["kind"], "reply");
    value["payload"].clone()
}

fn wait_for_running(launcher: &mut LocalServerLauncher, started: Instant) {
    while !matches!(launcher.state(), SupervisionState::Running) {
        launcher.step(started.elapsed()).expect("launcher step");
        assert!(
            started.elapsed() < TEST_TIMEOUT,
            "server did not become ready: {:?}",
            launcher.state()
        );
        thread::sleep(POLL_INTERVAL);
    }
}

fn wait_for_prompt(counter: &Path, request_log: &Path) {
    let deadline = Instant::now() + TEST_TIMEOUT;
    loop {
        let counted = fs::read_to_string(counter)
            .map(|text| text.lines().any(|line| line == "prompt"))
            .unwrap_or(false);
        let logged = fs::read_to_string(request_log)
            .map(|text| text.lines().any(|line| line == "session/prompt"))
            .unwrap_or(false);
        if counted && logged {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for the fake agent prompt"
        );
        thread::sleep(POLL_INTERVAL);
    }
}

fn read_log_files(logs: &Path) -> Vec<String> {
    let mut texts = Vec::new();
    let Ok(entries) = fs::read_dir(logs) else {
        return texts;
    };
    for entry in entries.flatten() {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if !app_log::is_log_file_name(&name) {
            continue;
        }
        if let Ok(text) = fs::read_to_string(entry.path()) {
            texts.push(text);
        }
    }
    texts
}

fn wait_for_log_text(logs: &Path, needle: &str) -> Vec<String> {
    let deadline = Instant::now() + TEST_TIMEOUT;
    loop {
        let texts = read_log_files(logs);
        if texts.iter().any(|text| text.contains(needle)) {
            return texts;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for log text: {needle}"
        );
        thread::sleep(POLL_INTERVAL);
    }
}

fn turn_settings(fake_agent: &Path, counter: &Path, request_log: &Path) -> Value {
    let counter_text = counter.to_string_lossy().into_owned();
    let log_text = request_log.to_string_lossy().into_owned();
    let executable = fake_agent.to_string_lossy().into_owned();
    json!({
        "enabled": true,
        PAYLOAD_FIELD_DISPLAY_NAME: "Local Agent",
        "executable": executable,
        "arguments": [
            "--models", "default=Default,other=Other",
            "--strict-ready-check",
            "--turn-script", "end-turn",
            "--prompt-counter", counter_text,
            "--request-log", log_text,
        ],
        "environment_variables": [{
            "name": "AGENT_SECRET",
            "value": AGENT_SECRET,
            "sensitive": true,
            "redacted": false,
        }],
    })
}

fn create_turn(port: u16, session: &str, home: &Path) {
    let workspace = home.join("workspace");
    fs::create_dir_all(&workspace).expect("create workspace");
    let workspace_text = workspace.to_string_lossy().into_owned();
    command(
        port,
        session,
        "cmd-451-project",
        PROJECT_CREATE,
        json!({
            "project_id": "project-451",
            "title": "Project",
            "workspace_root": workspace_text,
            "create_folder": false,
        }),
    );
    command(
        port,
        session,
        "cmd-451-thread",
        CREATE_THREAD,
        json!({
            "thread_id": "thread-451",
            "project_id": "project-451",
            "title": "Thread",
            "provider_id": LOCAL_PROVIDER_ID,
            "model": "default",
            "permission_mode": "unrestricted",
            "work_style": "normal_work",
        }),
    );
    command(
        port,
        session,
        "cmd-451-send",
        SEND_MESSAGE,
        json!({
            "thread_id": "thread-451",
            "message_id": "message-451",
            "text": format!("Please keep {RARE_WORD} out of the log."),
            "delivery": "automatic",
        }),
    );
}

fn check_panic_hook(logs: &Path) {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    raktar_app::app_log_writer::install_panic_hook();
    let caught = std::panic::catch_unwind(|| {
        panic!("safe prefix \"{PANIC_SECRET}\"");
    });
    std::panic::set_hook(previous);
    assert!(caught.is_err());
    raktar_app::log_event("a30_panic_observer", &[]);
    let combined = wait_for_log_text(logs, "a30_panic_observer").join("");
    assert!(combined.contains("panic location="));
    assert!(combined.contains("safe prefix"));
    assert!(!combined.contains(PANIC_SECRET));
}

#[test]
fn b56_a30_turn_keeps_secret_and_message_text_out_of_log_file() {
    let home = TempHome::new("turn");
    raktar_app::app_log_writer::start_app_log(&home.path);
    let binary = find_server_binary().expect("find server binary");
    let mut launcher =
        LocalServerLauncher::with_binary(LauncherConfig::new(home.path.clone()), binary)
            .expect("create launcher");
    launcher.start(Duration::ZERO).expect("start server");
    let started = Instant::now();
    wait_for_running(&mut launcher, started);
    let port = launcher.selected_port().expect("selected port");
    let window = current_window_number(SystemTime::now()).expect("startup window");
    let startup_token = launcher
        .startup_secret()
        .startup_token(window)
        .expect("startup token");
    let session = start_session(port, &startup_token);
    let prompt_counter = home.path.join("a30-prompts.txt");
    let request_log = home.path.join("a30-requests.txt");
    command(
        port,
        &session,
        "cmd-451-settings",
        LOCAL_AGENT_SETTINGS_UPDATE,
        turn_settings(&fake_agent_path(), &prompt_counter, &request_log),
    );
    let checked = command(port, &session, "cmd-451-check", CHECK_REQUEST, json!({}));
    assert_eq!(checked["provider_records"][0]["status"], "ready");
    create_turn(port, &session, &home.path);
    wait_for_prompt(&prompt_counter, &request_log);
    let logs = app_log::log_folder(&home.path);
    wait_for_log_text(&logs, "server_ready");
    raktar_app::log_event("a30_turn_observer", &[]);
    wait_for_log_text(&logs, "a30_turn_observer");
    check_panic_hook(&logs);
    let texts = read_log_files(&logs);
    let header = app_log::header_line(env!("CARGO_PKG_VERSION"), std::env::consts::OS);
    assert!(!texts.is_empty());
    for text in &texts {
        assert_eq!(text.lines().next(), Some(header.as_str()));
        assert!(!text.contains(AGENT_SECRET));
        assert!(!text.contains(RARE_WORD));
        assert!(!text.contains(PANIC_SECRET));
    }
    launcher.quit(started.elapsed()).expect("quit server");
}
