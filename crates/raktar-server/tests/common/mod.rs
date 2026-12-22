#![allow(dead_code)]

pub mod http;
pub mod rig;
pub mod ws;

use std::fs;
use std::io::{BufRead, BufReader, Cursor, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use raktar_launch::{
    STARTUP_WINDOW_SECONDS, ServerReport, derive_startup_token, read_server_report,
};
use raktar_server::state_home;
use serde_json::{Value, json};

pub const WAIT_TIMEOUT: Duration = Duration::from_secs(10);
pub const QUIET_WAIT: Duration = Duration::from_millis(200);

static NEXT_ID: AtomicU64 = AtomicU64::new(0);
const SECRET_PADDING: &str = "0123456789abcdef0123456789abcdef";

pub fn unique_name(label: &str) -> String {
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    format!("{label}-{}-{id}", std::process::id())
}

pub fn unique_secret(label: &str) -> String {
    format!("{}-{SECRET_PADDING}", unique_name(label))
}

pub struct TempHome {
    pub path: PathBuf,
}

impl TempHome {
    pub fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("raktar-server-{}", unique_name(name)));
        fs::create_dir_all(&path).expect("create temp home");
        Self { path }
    }
}

impl Drop for TempHome {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

pub fn free_loopback_port(host: &str) -> u16 {
    let listener = TcpListener::bind((host, 0)).expect("bind free port");
    listener.local_addr().expect("local addr").port()
}

pub fn current_window() -> u64 {
    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system time after epoch");
    elapsed.as_secs() / STARTUP_WINDOW_SECONDS
}

pub fn derive_token(secret: &str) -> String {
    derive_startup_token(secret, current_window()).expect("derive token")
}

pub fn launch_line(home: &Path, host: &str, port: u16, secret: &str, token: &str) -> String {
    let message = json!({
        "home_path": home.to_string_lossy(),
        "bind_host": host,
        "port": port,
        "startup_secret": secret,
        "startup_token": token,
    });
    format!("{message}\n")
}

pub struct ProcessOutput {
    pub exit_code: Option<i32>,
    pub stdout: Vec<String>,
    pub stderr: Vec<String>,
}

pub struct ServerProcess {
    child: Child,
    exit_status: Option<ExitStatus>,
    stdout_rx: Receiver<String>,
    stderr_rx: Receiver<String>,
    stdout_thread: Option<JoinHandle<()>>,
    stderr_thread: Option<JoinHandle<()>>,
}

pub fn spawn_server(input: Option<&str>, env: &[(&str, &str)]) -> ServerProcess {
    let mut command = Command::new(env!("CARGO_BIN_EXE_raktar-server"));
    command.stdin(if input.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    });
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    for (key, value) in env {
        command.env(key, value);
    }
    let mut child = command.spawn().expect("spawn server");
    if let Some(text) = input {
        let mut stdin = child.stdin.take().expect("stdin piped");
        stdin
            .write_all(text.as_bytes())
            .expect("write launch message");
        stdin.flush().expect("flush launch message");
    }
    let stdout = child.stdout.take().expect("stdout piped");
    let stderr = child.stderr.take().expect("stderr piped");
    let (stdout_tx, stdout_rx) = mpsc::channel();
    let (stderr_tx, stderr_rx) = mpsc::channel();
    let stdout_thread = thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            if stdout_tx.send(line).is_err() {
                break;
            }
        }
    });
    let stderr_thread = thread::spawn(move || {
        for line in BufReader::new(stderr).lines() {
            let Ok(line) = line else { break };
            if stderr_tx.send(line).is_err() {
                break;
            }
        }
    });
    ServerProcess {
        child,
        exit_status: None,
        stdout_rx,
        stderr_rx,
        stdout_thread: Some(stdout_thread),
        stderr_thread: Some(stderr_thread),
    }
}

pub fn spawn_ready(home: &Path, host: &str, port: u16) -> ServerProcess {
    let process = spawn_with_secret(home, host, port);
    let line = process.wait_for_readiness_line(WAIT_TIMEOUT);
    assert_ready_line(&line);
    process
}

pub fn spawn_ready_with_token(
    home: &Path,
    host: &str,
    port: u16,
    secret: &str,
    token: &str,
) -> ServerProcess {
    let message = launch_line(home, host, port, secret, token);
    let process = spawn_server(Some(&message), &[]);
    let line = process.wait_for_readiness_line(WAIT_TIMEOUT);
    assert_ready_line(&line);
    process
}

pub fn spawn_with_secret(home: &Path, host: &str, port: u16) -> ServerProcess {
    let secret = unique_secret("ready-secret");
    let token = derive_token(&secret);
    let message = launch_line(home, host, port, &secret, &token);
    spawn_server(Some(&message), &[])
}

pub fn spawn_exit(home: &Path, host: &str, port: u16) -> (Option<i32>, ProcessOutput) {
    let mut process = spawn_with_secret(home, host, port);
    let status = process.wait_exit(WAIT_TIMEOUT).expect("server exits");
    (status.code(), process.finish())
}

pub fn assert_ready_line(line: &str) {
    let value: Value = serde_json::from_str(line).expect("readiness report is json");
    assert_eq!(value["protocol_version"], 1);
    assert_eq!(value["state"], "ready");
    assert!(
        value["address"]
            .as_str()
            .is_some_and(|address| address.starts_with("http://")),
        "missing readiness address: {line}"
    );
}

impl ServerProcess {
    pub fn id(&self) -> u32 {
        self.child.id()
    }

    pub fn wait_for_stdout_line(&self, timeout: Duration) -> Result<String, RecvTimeoutError> {
        self.stdout_rx.recv_timeout(timeout)
    }

    pub fn wait_for_readiness_line(&self, timeout: Duration) -> String {
        self.wait_for_reports_until_readiness(timeout).1
    }

    pub fn wait_for_reports_until_readiness(
        &self,
        timeout: Duration,
    ) -> (Vec<ServerReport>, String) {
        let deadline = Instant::now() + timeout;
        let mut reports = Vec::new();
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            assert!(
                remaining > Duration::ZERO,
                "timed out waiting for readiness"
            );
            let line = self
                .stdout_rx
                .recv_timeout(remaining)
                .expect("readiness report");
            match read_server_report(Cursor::new(line.as_bytes())) {
                Ok(Some(ServerReport::Readiness(_))) => return (reports, line),
                Ok(Some(report)) => reports.push(report),
                Ok(None) => panic!("stdout ended before readiness"),
                Err(error) => panic!("bad stdout report: {error:?}"),
            }
        }
    }

    pub fn wait_for_stderr_line(&self, needle: &str, timeout: Duration) -> String {
        let deadline = Instant::now() + timeout;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                panic!("timed out waiting for stderr containing {needle:?}");
            }
            match self.stderr_rx.recv_timeout(remaining) {
                Ok(line) if line.contains(needle) => return line,
                Ok(_) => {}
                Err(error) => panic!("stderr wait failed for {needle:?}: {error:?}"),
            }
        }
    }

    pub fn is_running(&mut self) -> bool {
        if self.exit_status.is_some() {
            return false;
        }
        match self.child.try_wait().expect("try wait") {
            Some(status) => {
                self.exit_status = Some(status);
                false
            }
            None => true,
        }
    }

    pub fn wait_exit(&mut self, timeout: Duration) -> Option<ExitStatus> {
        if let Some(status) = self.exit_status {
            return Some(status);
        }
        let deadline = Instant::now() + timeout;
        loop {
            match self.child.try_wait().expect("try wait") {
                Some(status) => {
                    self.exit_status = Some(status);
                    return Some(status);
                }
                None if Instant::now() >= deadline => return None,
                None => thread::sleep(Duration::from_millis(10)),
            }
        }
    }

    fn terminate(&mut self) {
        if self.exit_status.is_some() {
            return;
        }
        if let Ok(Some(status)) = self.child.try_wait() {
            self.exit_status = Some(status);
            return;
        }
        let _ = self.child.kill();
        self.exit_status = self.child.wait().ok();
    }

    pub fn hard_kill(&mut self) {
        self.terminate();
    }

    pub fn finish(mut self) -> ProcessOutput {
        self.terminate();
        if let Some(handle) = self.stdout_thread.take() {
            handle.join().expect("join stdout reader");
        }
        if let Some(handle) = self.stderr_thread.take() {
            handle.join().expect("join stderr reader");
        }
        ProcessOutput {
            exit_code: self.exit_status.and_then(|status| status.code()),
            stdout: drain(&self.stdout_rx),
            stderr: drain(&self.stderr_rx),
        }
    }
}

impl Drop for ServerProcess {
    fn drop(&mut self) {
        self.terminate();
        if let Some(handle) = self.stdout_thread.take() {
            let _ = handle.join();
        }
        if let Some(handle) = self.stderr_thread.take() {
            let _ = handle.join();
        }
    }
}

fn drain(receiver: &Receiver<String>) -> Vec<String> {
    let mut lines = Vec::new();
    while let Ok(line) = receiver.try_recv() {
        lines.push(line);
    }
    lines
}

pub fn parse_logs(lines: &[String]) -> Vec<Value> {
    lines
        .iter()
        .map(|line| serde_json::from_str(line).expect("stderr line is json"))
        .collect()
}

pub fn owner_record(home: &Path) -> Value {
    let path = home.join(state_home::OWNER_RUNTIME_FILE_NAME);
    let text = fs::read_to_string(path).expect("read owner runtime record");
    serde_json::from_str(&text).expect("owner runtime record is json")
}

pub fn read_identity(home: &Path) -> String {
    raktar_server::identity::read_environment_identity(home).expect("read identity")
}

pub fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty()
        && haystack
            .windows(needle.len())
            .any(|window| window == needle)
}

pub fn state_home_contains(home: &Path, needle: &str) -> bool {
    let entries = fs::read_dir(home).expect("read state home");
    for entry in entries {
        let path = entry.expect("state home entry").path();
        if path.is_file() {
            let bytes = fs::read(&path).expect("read state home file");
            if contains_bytes(&bytes, needle.as_bytes()) {
                return true;
            }
        }
    }
    false
}
