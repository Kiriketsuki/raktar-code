use std::collections::HashMap;
use std::process::ExitStatus;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use super::ProcessOutput;

pub const EXPECTED_CLEAN_EXIT_CODE: i32 = 0;
const MAX_STOP_OUTPUT_LINES: usize = 64;
const MAX_STOP_OUTPUT_BYTES: usize = 16 * 1024;
const REDACTED_SECRET: &str = "[redacted]";

static PORT_SECRETS: OnceLock<Mutex<HashMap<u16, Vec<String>>>> = OnceLock::new();

pub enum StopFailureKind {
    ExitCode(i32),
    NoExitCode(String),
    TimedOut(Duration),
}

pub fn register_port_secret(port: u16, secret: &str) {
    if port == 0 || secret.is_empty() {
        return;
    }
    let mut guard = lock_port_secrets();
    let secrets = guard.entry(port).or_default();
    if !secrets.iter().any(|existing| existing == secret) {
        secrets.push(secret.to_string());
    }
}

pub fn port_secrets(port: u16) -> Vec<String> {
    if port == 0 {
        return Vec::new();
    }
    lock_port_secrets().get(&port).cloned().unwrap_or_default()
}

pub fn clear_port_secrets(port: u16) {
    if port == 0 {
        return;
    }
    lock_port_secrets().remove(&port);
}

fn lock_port_secrets() -> std::sync::MutexGuard<'static, HashMap<u16, Vec<String>>> {
    match PORT_SECRETS
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
    {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

pub fn stop_failure_kind(status: Option<ExitStatus>, timeout: Duration) -> StopFailureKind {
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
