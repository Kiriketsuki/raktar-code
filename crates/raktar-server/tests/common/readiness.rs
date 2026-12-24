use std::process::ExitStatus;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use serde_json::Value;

const MAX_FAILURE_STDERR_LINES: usize = 64;
const MAX_FAILURE_STDERR_BYTES: usize = 16 * 1024;
pub const LISTENER_BIND_FAILED_TAG: &str = "listener-bind-failed";

pub struct BoundedOutput {
    pub lines: Vec<String>,
    pub truncated: bool,
}

pub enum ReadyWaitError {
    Timeout,
    BadReport(String),
    Ended {
        status: Option<ExitStatus>,
        output: BoundedOutput,
    },
}

impl ReadyWaitError {
    pub fn is_listener_bind_failure(&self) -> bool {
        match self {
            Self::Ended { output, .. } => has_error_tag(&output.lines, LISTENER_BIND_FAILED_TAG),
            Self::Timeout | Self::BadReport(_) => false,
        }
    }

    pub fn message(&self) -> String {
        match self {
            Self::Timeout => "timed out waiting for readiness report".to_string(),
            Self::BadReport(message) => message.clone(),
            Self::Ended { status, output } => ended_message(status, output),
        }
    }
}

pub fn read_stderr_bounded(stderr_rx: &Receiver<String>, timeout: Duration) -> BoundedOutput {
    let deadline = Instant::now() + timeout;
    let mut lines = Vec::new();
    let mut bytes = 0usize;
    let mut truncated = false;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            truncated = true;
            break;
        }
        match stderr_rx.recv_timeout(remaining) {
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

pub fn has_error_tag(lines: &[String], tag: &str) -> bool {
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
