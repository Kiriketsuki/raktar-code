#![allow(dead_code)]

pub mod catalog;
pub mod http;
pub mod process;
pub mod rig;
pub mod thread_support;
pub mod ws;

use std::fs;
use std::io::{BufRead, BufReader, Cursor, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use raktar_launch::{
    STARTUP_WINDOW_SECONDS, ServerReport, derive_startup_token, read_server_report,
    write_stop_request,
};
use raktar_server::state_home;
use serde_json::{Value, json};

pub const WAIT_TIMEOUT: Duration = Duration::from_secs(60);
pub const QUIET_WAIT: Duration = Duration::from_millis(200);
pub const MAX_START_ATTEMPTS: usize = 5;
const FAILURE_EXIT_WAIT: Duration = WAIT_TIMEOUT;
const FAILURE_STDERR_WAIT: Duration = WAIT_TIMEOUT;
const FINISH_READER_WAIT: Duration = WAIT_TIMEOUT;
const MAX_FAILURE_STDERR_LINES: usize = 64;
const MAX_FAILURE_STDERR_BYTES: usize = 16 * 1024;
const EXPECTED_CLEAN_EXIT_CODE: i32 = 0;
const MAX_STOP_OUTPUT_LINES: usize = 64;
const MAX_STOP_OUTPUT_BYTES: usize = 16 * 1024;
const REDACTED_SECRET: &str = "[redacted]";
const LISTENER_BIND_FAILED_TAG: &str = "listener-bind-failed";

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
    stdin: Option<ChildStdin>,
    port: u16,
    exit_status: Option<ExitStatus>,
    stdout_rx: Receiver<String>,
    stderr_rx: Receiver<String>,
    stdout_thread: Option<JoinHandle<()>>,
    stderr_thread: Option<JoinHandle<()>>,
    secrets: Vec<String>,
}

pub fn spawn_server(input: Option<&str>, env: &[(&str, &str)]) -> ServerProcess {
    spawn_server_in_folder(input, env, None)
}

pub fn spawn_server_in_folder(
    input: Option<&str>,
    env: &[(&str, &str)],
    folder: Option<&Path>,
) -> ServerProcess {
    let mut command = Command::new(env!("CARGO_BIN_EXE_raktar-server"));
    if let Some(folder) = folder {
        command.current_dir(folder);
    }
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
    let stdin = input.map(|text| {
        let mut stdin = child.stdin.take().expect("stdin piped");
        stdin
            .write_all(text.as_bytes())
            .expect("write launch message");
        stdin.flush().expect("flush launch message");
        stdin
    });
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
        stdin,
        port: 0,
        exit_status: None,
        stdout_rx,
        stderr_rx,
        stdout_thread: Some(stdout_thread),
        stderr_thread: Some(stderr_thread),
        secrets: Vec::new(),
    }
}

pub fn spawn_ready(home: &Path, host: &str, port: u16) -> ServerProcess {
    let secret = unique_secret("ready-secret");
    let token = derive_token(&secret);
    let (process, _, line) = spawn_ready_reports(home, host, port, &secret, &token);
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
    let (process, _, line) = spawn_ready_reports(home, host, port, secret, token);
    assert_ready_line(&line);
    process
}

pub fn spawn_ready_reports(
    home: &Path,
    host: &str,
    port: u16,
    secret: &str,
    token: &str,
) -> (ServerProcess, Vec<ServerReport>, String) {
    spawn_ready_reports_in_folder(home, None, host, port, secret, token)
}

pub fn spawn_ready_reports_in_folder(
    home: &Path,
    folder: Option<&Path>,
    host: &str,
    port: u16,
    secret: &str,
    token: &str,
) -> (ServerProcess, Vec<ServerReport>, String) {
    spawn_ready_reports_in_folder_with_env(home, folder, host, port, secret, token, &[])
}

pub fn spawn_ready_reports_in_folder_with_env(
    home: &Path,
    folder: Option<&Path>,
    host: &str,
    port: u16,
    secret: &str,
    token: &str,
    env: &[(&str, &str)],
) -> (ServerProcess, Vec<ServerReport>, String) {
    let mut port = port;
    for attempt in 1..=MAX_START_ATTEMPTS {
        let message = launch_line(home, host, port, secret, token);
        let mut process = spawn_server_in_folder(Some(&message), env, folder);
        process.port = port;
        process.register_secret(secret);
        process.register_secret(token);
        match process.wait_reports_result(WAIT_TIMEOUT) {
            Ok((reports, line)) => return (process, reports, line),
            Err(error) if error.is_listener_bind_failure() && attempt < MAX_START_ATTEMPTS => {
                port = free_loopback_port(host);
            }
            Err(error) => panic!("{}", error.message()),
        }
    }
    unreachable!("bounded start attempts return or panic")
}

pub fn spawn_with_secret(home: &Path, host: &str, port: u16) -> ServerProcess {
    let secret = unique_secret("ready-secret");
    let token = derive_token(&secret);
    let message = launch_line(home, host, port, &secret, &token);
    let mut process = spawn_server(Some(&message), &[]);
    process.port = port;
    process.register_secret(&secret);
    process.register_secret(&token);
    process
}

pub fn spawn_exit(home: &Path, host: &str, port: u16) -> (Option<i32>, ProcessOutput) {
    let mut port = port;
    for attempt in 1..=MAX_START_ATTEMPTS {
        let (code, output) = spawn_exit_once(home, host, port);
        let bind_failed = has_error_tag(&output.stderr, LISTENER_BIND_FAILED_TAG);
        if !bind_failed || attempt == MAX_START_ATTEMPTS {
            return (code, output);
        }
        port = free_loopback_port(host);
    }
    unreachable!("bounded start attempts return")
}

pub fn spawn_exit_once(home: &Path, host: &str, port: u16) -> (Option<i32>, ProcessOutput) {
    let mut process = spawn_with_secret(home, host, port);
    let status = process.wait_exit(WAIT_TIMEOUT).expect("server exits");
    (status.code(), process.finish())
}

fn has_error_tag(lines: &[String], tag: &str) -> bool {
    lines.iter().any(|line| {
        serde_json::from_str::<Value>(line)
            .ok()
            .is_some_and(|log| log["error_tag"].as_str() == Some(tag))
    })
}

pub fn listener_bind_failed(lines: &[String]) -> bool {
    has_error_tag(lines, LISTENER_BIND_FAILED_TAG)
}

pub fn assert_ready_line(line: &str) {
    let value: Value = serde_json::from_str(line).expect("readiness report is json");
    assert_eq!(value["protocol_version"], 1);
    assert_eq!(value["state"], "ready");
}

impl ServerProcess {
    pub fn id(&self) -> u32 {
        self.child.id()
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn wait_for_stdout_line(&self, timeout: Duration) -> Result<String, RecvTimeoutError> {
        self.stdout_rx.recv_timeout(timeout)
    }

    pub fn wait_for_readiness_line(&mut self, timeout: Duration) -> String {
        self.wait_for_reports_until_readiness(timeout).1
    }

    pub fn wait_for_reports_until_readiness(
        &mut self,
        timeout: Duration,
    ) -> (Vec<ServerReport>, String) {
        match self.wait_reports_result(timeout) {
            Ok(result) => result,
            Err(error) => panic!("{}", error.message()),
        }
    }

    fn wait_reports_result(
        &mut self,
        timeout: Duration,
    ) -> Result<(Vec<ServerReport>, String), ReadyWaitError> {
        let deadline = Instant::now() + timeout;
        let mut reports = Vec::new();
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(ReadyWaitError::Timeout);
            }
            let line = match self.stdout_rx.recv_timeout(remaining) {
                Ok(line) => line,
                Err(RecvTimeoutError::Timeout) => return Err(ReadyWaitError::Timeout),
                Err(RecvTimeoutError::Disconnected) => return Err(self.ended_error()),
            };
            match read_server_report(Cursor::new(line.as_bytes())) {
                Ok(Some(ServerReport::Readiness(_))) => return Ok((reports, line)),
                Ok(Some(report)) => reports.push(report),
                Ok(None) => {
                    return Err(ReadyWaitError::BadReport(
                        "stdout ended before readiness".to_string(),
                    ));
                }
                Err(error) => {
                    return Err(ReadyWaitError::BadReport(format!(
                        "bad stdout report: {error:?}"
                    )));
                }
            }
        }
    }

    fn ended_error(&mut self) -> ReadyWaitError {
        let status = self.wait_exit(FAILURE_EXIT_WAIT);
        let output = self.read_stderr_bounded();
        ReadyWaitError::Ended { status, output }
    }

    fn read_stderr_bounded(&self) -> BoundedOutput {
        let deadline = Instant::now() + FAILURE_STDERR_WAIT;
        let mut lines = Vec::new();
        let mut bytes = 0usize;
        let mut truncated = false;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                truncated = true;
                break;
            }
            match self.stderr_rx.recv_timeout(remaining) {
                Ok(line) => {
                    if lines.len() >= MAX_FAILURE_STDERR_LINES
                        || bytes + line.len() > MAX_FAILURE_STDERR_BYTES
                    {
                        truncated = true;
                        break;
                    }
                    bytes += line.len();
                    lines.push(line);
                }
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {
                    truncated = true;
                    break;
                }
            }
        }
        BoundedOutput { lines, truncated }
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

    pub fn register_secret(&mut self, secret: &str) {
        if !secret.is_empty() && !self.secrets.iter().any(|existing| existing == secret) {
            self.secrets.push(secret.to_string());
        }
    }

    pub fn stop_in_order(&mut self) {
        let Some(stdin) = self.stdin.as_mut() else {
            panic!("the server was started without a launch stream");
        };
        write_stop_request(stdin).expect("write stop request");
        self.stdin = None;
    }

    pub fn stop_in_order_expect_zero(mut self, timeout: Duration) -> ProcessOutput {
        self.stop_in_order();
        let status = self.wait_exit(timeout);
        let secrets = std::mem::take(&mut self.secrets);
        let output = self.finish();
        if status.and_then(|value| value.code()) != Some(EXPECTED_CLEAN_EXIT_CODE) {
            let failure = stop_failure_kind(status, timeout);
            panic!("{}", format_stop_failure(&failure, &output, &secrets));
        }
        output
    }

    pub fn finish(mut self) -> ProcessOutput {
        self.terminate();
        if let Some(handle) = self.stdout_thread.take() {
            join_reader(handle, "stdout");
        }
        if let Some(handle) = self.stderr_thread.take() {
            join_reader(handle, "stderr");
        }
        ProcessOutput {
            exit_code: self.exit_status.and_then(|status| status.code()),
            stdout: drain(&self.stdout_rx),
            stderr: drain(&self.stderr_rx),
        }
    }
}

fn join_reader(handle: JoinHandle<()>, stream: &str) {
    let deadline = Instant::now() + FINISH_READER_WAIT;
    while !handle.is_finished() {
        if Instant::now() >= deadline {
            panic!(
                "the server {stream} reader did not finish within {FINISH_READER_WAIT:?}, so a child process may hold the pipe"
            );
        }
        thread::sleep(Duration::from_millis(10));
    }
    handle.join().expect("join server output reader");
}

struct BoundedOutput {
    lines: Vec<String>,
    truncated: bool,
}

enum ReadyWaitError {
    Timeout,
    BadReport(String),
    Ended {
        status: Option<ExitStatus>,
        output: BoundedOutput,
    },
}

impl ReadyWaitError {
    fn is_listener_bind_failure(&self) -> bool {
        match self {
            Self::Ended { output, .. } => has_error_tag(&output.lines, LISTENER_BIND_FAILED_TAG),
            Self::Timeout | Self::BadReport(_) => false,
        }
    }

    fn message(&self) -> String {
        match self {
            Self::Timeout => "timed out waiting for readiness report".to_string(),
            Self::BadReport(message) => message.clone(),
            Self::Ended { status, output } => ended_message(status, output),
        }
    }
}

fn ended_message(status: &Option<ExitStatus>, output: &BoundedOutput) -> String {
    let status_text = match status {
        Some(status) => match status.code() {
            Some(code) => format!("exit code {code}"),
            None => format!("ended without exit code ({status})"),
        },
        None => "not reaped".to_string(),
    };
    let mut message = format!("no readiness report: server exit status: {status_text}");
    message.push_str("\nserver stderr:");
    for line in &output.lines {
        message.push_str("\n  ");
        message.push_str(line);
    }
    if output.truncated {
        message.push_str("\n  [stderr output truncated]");
    }
    message
}

pub enum StopFailureKind {
    ExitCode(i32),
    NoExitCode(String),
    TimedOut(Duration),
}

fn stop_failure_kind(status: Option<ExitStatus>, timeout: Duration) -> StopFailureKind {
    match status {
        Some(status) => match status.code() {
            Some(code) => StopFailureKind::ExitCode(code),
            None => StopFailureKind::NoExitCode(status.to_string()),
        },
        None => StopFailureKind::TimedOut(timeout),
    }
}

pub fn format_stop_failure(
    failure: &StopFailureKind,
    output: &ProcessOutput,
    secrets: &[String],
) -> String {
    let reason = match failure {
        StopFailureKind::ExitCode(code) => format!(
            "the server stopped in order with exit code {code} instead of {EXPECTED_CLEAN_EXIT_CODE}"
        ),
        StopFailureKind::NoExitCode(status) => {
            format!("the server stopped in order without an exit code ({status})")
        }
        StopFailureKind::TimedOut(timeout) => {
            format!("the server did not stop in order within {timeout:?}")
        }
    };
    let mut message = reason;
    append_redacted_tail(&mut message, "server stdout:", &output.stdout, secrets);
    append_redacted_tail(&mut message, "server stderr:", &output.stderr, secrets);
    message
}

fn append_redacted_tail(message: &mut String, label: &str, lines: &[String], secrets: &[String]) {
    message.push('\n');
    message.push_str(label);
    let (kept, truncated) = tail_redacted_lines(lines, secrets);
    if truncated {
        message.push_str("\n  [earlier output truncated]");
    }
    if kept.is_empty() && !truncated {
        message.push_str("\n  <empty>");
        return;
    }
    for line in kept {
        message.push_str("\n  ");
        message.push_str(&line);
    }
}

fn tail_redacted_lines(lines: &[String], secrets: &[String]) -> (Vec<String>, bool) {
    let mut kept = Vec::new();
    let mut bytes = 0usize;
    let mut truncated = false;
    for line in lines.iter().rev() {
        let redacted = redact_secrets(line, secrets);
        if kept.len() >= MAX_STOP_OUTPUT_LINES || bytes + redacted.len() > MAX_STOP_OUTPUT_BYTES {
            if kept.is_empty() {
                kept.push(trim_utf8_tail(&redacted, MAX_STOP_OUTPUT_BYTES));
            }
            truncated = true;
            break;
        }
        bytes += redacted.len();
        kept.push(redacted);
    }
    kept.reverse();
    (kept, truncated)
}

fn trim_utf8_tail(text: &str, max_bytes: usize) -> String {
    if text.len() <= max_bytes {
        return text.to_string();
    }
    let mut start = text.len().saturating_sub(max_bytes);
    while start < text.len() && !text.is_char_boundary(start) {
        start += 1;
    }
    text[start..].to_string()
}

fn redact_secrets(line: &str, secrets: &[String]) -> String {
    let mut text = line.to_string();
    for secret in secrets {
        if !secret.is_empty() && text.contains(secret.as_str()) {
            text = text.replace(secret.as_str(), REDACTED_SECRET);
        }
    }
    text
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
