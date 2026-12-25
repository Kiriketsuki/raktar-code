//! Proof test for spec 01 A12 and B20 startup secret lifetime rules.
//! Covers row 01-A12-03: the launcher keeps one random secret in memory across restarts.

use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use raktar_app::launcher::{LauncherConfig, LocalServerLauncher};
use raktar_app::server_binary::find_server_binary;
use raktar_app::startup_secret::{current_window_number, is_valid_secret_shape};
use raktar_app::supervision::SupervisionState;
use raktar_launch::derive_startup_token;
use raktar_wire::{Envelope, EnvelopeKind, SESSION_START, encode_http};
use serde_json::{Value, json};

const TEST_TIMEOUT: Duration = Duration::from_secs(20);
const POLL_INTERVAL: Duration = Duration::from_millis(20);
const HTTP_TIMEOUT: Duration = Duration::from_secs(10);
const HEADER_END: &[u8] = b"\r\n\r\n";
const READ_CHUNK_BYTES: usize = 8 * 1024;
const LOOPBACK_HOST: &str = "127.0.0.1";
const HTTP_STATUS_OK: u16 = 200;
const OWNER_RECORD_FILE: &str = "owner-runtime.json";
const IDENTITY_FILE: &str = "environment-identity";
const LOCK_FILE_NAME: &str = "state-home.lock";
const STATE_DB_FILE: &str = "state.db";
const STATE_HOME_DIR: &str = "state-home";
const OTHER_HOME_DIR: &str = "other-home";
const MIN_LIVE_FILES: usize = 3;
const MIN_STOPPED_FILES: usize = 2;

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

struct TempRoot {
    path: PathBuf,
}

impl TempRoot {
    fn new(name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-app-proof-{name}-{}-{id}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create temp root");
        Self { path }
    }
}

impl Drop for TempRoot {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.path)
            && error.kind() != ErrorKind::NotFound
        {
            eprintln!("could not remove temp root: {error}");
        }
    }
}

struct LauncherGuard {
    launcher: LocalServerLauncher,
    started: Instant,
}

impl LauncherGuard {
    fn new(launcher: LocalServerLauncher) -> Self {
        Self {
            launcher,
            started: Instant::now(),
        }
    }

    fn start_and_wait(&mut self) {
        self.started = Instant::now();
        self.launcher.start(Duration::ZERO).expect("start launcher");
        wait_for_running(&mut self.launcher, self.started);
    }

    fn quit_expect_idle(&mut self) {
        self.launcher
            .quit(self.started.elapsed())
            .expect("quit launcher");
        assert_eq!(self.launcher.state(), &SupervisionState::Idle);
    }
}

impl Drop for LauncherGuard {
    fn drop(&mut self) {
        if !matches!(self.launcher.state(), SupervisionState::Idle)
            && let Err(error) = self.launcher.quit(self.started.elapsed())
        {
            eprintln!("could not quit launcher during drop: {error:?}");
        }
    }
}

fn wait_for_running(launcher: &mut LocalServerLauncher, started: Instant) {
    while !matches!(launcher.state(), SupervisionState::Running) {
        launcher.step(started.elapsed()).expect("launcher step");
        assert!(
            started.elapsed() < TEST_TIMEOUT,
            "timed out waiting for running state, got {:?}",
            launcher.state()
        );
        thread::sleep(POLL_INTERVAL);
    }
}

fn read_owner_pid(state_home: &Path) -> u64 {
    let text = fs::read_to_string(state_home.join(OWNER_RECORD_FILE)).expect("read owner record");
    let record: Value = serde_json::from_str(&text).expect("parse owner record");
    record["process_id"].as_u64().expect("owner process id")
}

fn derive_current_token(secret: &str) -> String {
    let window = current_window_number(SystemTime::now()).expect("current window");
    derive_startup_token(secret, window).expect("derive startup token")
}

fn start_session(port: u16, startup_token: &str) -> String {
    let envelope = Envelope::new(
        EnvelopeKind::Command,
        Some("proof-session-start".to_string()),
        SESSION_START,
        json!({"startup_token": startup_token}),
    )
    .expect("session envelope");
    let body = encode_http(&envelope).expect("encode session request");
    let (status, reply_body) = post_json(port, "/v1/session/start", &body);
    assert_eq!(status, HTTP_STATUS_OK, "session start must succeed");
    let value: Value = serde_json::from_slice(&reply_body).expect("parse session reply");
    let token = value["payload"]["session_token"]
        .as_str()
        .expect("session token field");
    assert!(!token.is_empty(), "session token must be non-empty");
    token.to_string()
}

fn post_json(port: u16, path: &str, body: &[u8]) -> (u16, Vec<u8>) {
    let mut stream = TcpStream::connect((LOOPBACK_HOST, port)).expect("connect to local server");
    stream
        .set_read_timeout(Some(HTTP_TIMEOUT))
        .expect("set read timeout");
    stream
        .set_write_timeout(Some(HTTP_TIMEOUT))
        .expect("set write timeout");
    let head = format!(
        "POST {path} HTTP/1.1\r\nHost: {LOOPBACK_HOST}:{port}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
        body.len()
    );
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
            Err(error) if error.kind() == ErrorKind::ConnectionReset => return raw,
            Err(error) => panic!("read reply failed: {error}"),
        }
    }
}

fn reply_complete(raw: &[u8]) -> bool {
    let Some(split) = raw
        .windows(HEADER_END.len())
        .position(|window| window == HEADER_END)
    else {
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

fn parse_response(raw: &[u8]) -> (u16, Vec<u8>) {
    let split = raw
        .windows(HEADER_END.len())
        .position(|window| window == HEADER_END)
        .expect("response header terminator");
    let head = std::str::from_utf8(&raw[..split]).expect("response head is utf-8");
    let status = head
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|value| value.parse::<u16>().ok())
        .expect("response status code");
    (status, raw[split + HEADER_END.len()..].to_vec())
}

fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty()
        && haystack
            .windows(needle.len())
            .any(|window| window == needle)
}

#[cfg(windows)]
fn is_windows_lock_violation(error: &std::io::Error) -> bool {
    const WINDOWS_LOCK_VIOLATION: i32 = 33;
    error.raw_os_error() == Some(WINDOWS_LOCK_VIOLATION)
}

#[cfg(not(windows))]
fn is_windows_lock_violation(_error: &std::io::Error) -> bool {
    false
}

fn scan_dir_for_secret(root: &Path, secret: &[u8], allow_locked_empty: bool) -> usize {
    let mut file_count = 0;
    let entries = fs::read_dir(root).expect("read directory for secret scan");
    for entry in entries {
        let entry = entry.expect("directory entry");
        let path = entry.path();
        if path.is_dir() {
            file_count += scan_dir_for_secret(&path, secret, allow_locked_empty);
            continue;
        }
        let name = entry.file_name();
        assert!(
            !contains_bytes(name.to_string_lossy().as_bytes(), secret),
            "file name contains startup secret: {}",
            path.display()
        );
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error)
                if allow_locked_empty
                    && name == LOCK_FILE_NAME
                    && is_windows_lock_violation(&error) =>
            {
                let length = fs::metadata(&path).expect("lock file metadata").len();
                assert_eq!(length, 0, "locked state file must stay empty");
                file_count += 1;
                continue;
            }
            Err(error) => panic!("read file for secret scan {}: {error}", path.display()),
        };
        assert!(
            !contains_bytes(&bytes, secret),
            "file content contains startup secret: {}",
            path.display()
        );
        file_count += 1;
    }
    file_count
}

fn assert_temp_dir_names_hide_secret(secret: &str) {
    let entries = fs::read_dir(std::env::temp_dir()).expect("read system temp folder");
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) if error.kind() == ErrorKind::NotFound => continue,
            Err(error) => panic!("read system temp entry: {error}"),
        };
        let name = entry.file_name().to_string_lossy().into_owned();
        assert!(
            !name.contains(secret),
            "system temp entry name contains startup secret"
        );
    }
}

fn assert_secret_debug_redacted(launcher: &LocalServerLauncher, secret: &str) {
    let debug_text = format!("{:?}", launcher.startup_secret());
    assert!(
        !debug_text.contains(secret),
        "debug output must hide the startup secret"
    );
    assert!(
        debug_text.contains("redacted"),
        "debug output must mark the startup secret as redacted"
    );
}

fn assert_initial_secret(launcher: &LocalServerLauncher, other_secret: &str) -> String {
    let secret = launcher.startup_secret().as_str().to_owned();
    assert!(!secret.is_empty(), "startup secret must be non-empty");
    assert!(
        is_valid_secret_shape(&secret),
        "startup secret must match the launch shape rules"
    );
    assert_ne!(
        secret, other_secret,
        "each launcher must generate a distinct random secret"
    );
    assert_secret_debug_redacted(launcher, &secret);
    secret
}

#[test]
fn spec01_a12_03_startup_secret_stays_in_memory_across_restart() {
    let root = TempRoot::new("spec01-a12-03");
    let state_home = root.path.join(STATE_HOME_DIR);
    fs::create_dir_all(&state_home).expect("create state home");
    let binary = find_server_binary().expect("find real server binary");
    let other_launcher = LocalServerLauncher::with_binary(
        LauncherConfig::new(root.path.join(OTHER_HOME_DIR)),
        binary.clone(),
    )
    .expect("create second launcher");
    let other_secret = other_launcher.startup_secret().as_str().to_owned();
    let launcher =
        LocalServerLauncher::with_binary(LauncherConfig::new(state_home.clone()), binary)
            .expect("create launcher");
    let mut guard = LauncherGuard::new(launcher);
    let secret_before = assert_initial_secret(&guard.launcher, &other_secret);

    guard.start_and_wait();
    let first_pid = read_owner_pid(&state_home);
    let first_port = guard.launcher.selected_port().expect("first server port");
    start_session(first_port, &derive_current_token(&secret_before));
    assert_eq!(guard.launcher.startup_secret().as_str(), secret_before);
    assert!(scan_dir_for_secret(&root.path, secret_before.as_bytes(), true) >= MIN_LIVE_FILES);

    guard.quit_expect_idle();
    guard.start_and_wait();
    let second_pid = read_owner_pid(&state_home);
    assert_ne!(first_pid, second_pid, "restart must launch a new server");
    let second_port = guard.launcher.selected_port().expect("second server port");
    assert_eq!(guard.launcher.startup_secret().as_str(), secret_before);
    assert_secret_debug_redacted(&guard.launcher, &secret_before);
    start_session(second_port, &derive_current_token(&secret_before));
    assert!(state_home.join(IDENTITY_FILE).is_file());
    assert!(state_home.join(STATE_DB_FILE).is_file());
    assert!(scan_dir_for_secret(&root.path, secret_before.as_bytes(), true) >= MIN_LIVE_FILES);
    assert_temp_dir_names_hide_secret(&secret_before);

    guard.quit_expect_idle();
    assert!(scan_dir_for_secret(&root.path, secret_before.as_bytes(), false) >= MIN_STOPPED_FILES);
}
