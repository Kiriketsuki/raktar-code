use std::time::Duration;

use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::error::{HostError, HostErrorTag};
use crate::messages::{HostEvent, OutputStream, ProcessId};
use crate::process::{ProcessEntry, spawn_process};
use crate::task::HostConfig;

const CAPTURE_PROCESS_ID: ProcessId = ProcessId(0);
const CAPTURE_EVENT_CAPACITY: usize = 64;

#[derive(Clone, Copy)]
pub(crate) struct CaptureLimits {
    pub(crate) stdout_bytes: usize,
    pub(crate) stderr_bytes: usize,
    pub(crate) stop_on_stdout_limit: bool,
    pub(crate) stop_on_stderr_limit: bool,
}

impl CaptureLimits {
    pub(crate) fn bounded(bytes: usize) -> Self {
        Self {
            stdout_bytes: bytes,
            stderr_bytes: bytes,
            stop_on_stdout_limit: true,
            stop_on_stderr_limit: true,
        }
    }

    pub(crate) fn patch(bytes: usize) -> Self {
        Self {
            stdout_bytes: bytes,
            stderr_bytes: bytes,
            stop_on_stdout_limit: true,
            stop_on_stderr_limit: false,
        }
    }
}

pub(crate) struct ProcessCapture {
    pub(crate) exit_code: Option<i32>,
    pub(crate) stdout: Vec<u8>,
    pub(crate) stderr: Vec<u8>,
    pub(crate) stdout_overflow: bool,
    pub(crate) stderr_overflow: bool,
}

pub(crate) async fn capture_process(
    request: &crate::messages::StartProcess,
    config: &HostConfig,
    timeout_ms: u64,
    limits: CaptureLimits,
) -> Result<ProcessCapture, HostError> {
    crate::process_tree::validate_start_process(request)?;
    let (event_tx, event_rx) = mpsc::channel(CAPTURE_EVENT_CAPACITY);
    let (notice_tx, _notice_rx) = mpsc::channel(CAPTURE_EVENT_CAPACITY);
    let entry = spawn_process(request, CAPTURE_PROCESS_ID, config, event_tx, notice_tx)?;
    let ProcessEntry {
        input,
        control,
        force: _force,
        exit: _exit,
        tasks,
    } = entry;
    drop(input);
    let capture = collect_capture(event_rx, &tasks, timeout_ms, limits).await;
    drop(control);
    capture
}

async fn collect_capture(
    mut event_rx: mpsc::Receiver<HostEvent>,
    tasks: &[JoinHandle<()>],
    timeout_ms: u64,
    limits: CaptureLimits,
) -> Result<ProcessCapture, HostError> {
    let deadline = tokio::time::sleep(Duration::from_millis(timeout_ms));
    tokio::pin!(deadline);
    let mut capture = ProcessCapture {
        exit_code: None,
        stdout: Vec::new(),
        stderr: Vec::new(),
        stdout_overflow: false,
        stderr_overflow: false,
    };
    loop {
        tokio::select! {
            _ = &mut deadline => {
                abort_tasks(tasks);
                return Err(HostError::new(HostErrorTag::ProcessWaitTimeout));
            }
            event = event_rx.recv() => match event {
                Some(HostEvent::Output { stream, bytes, .. }) => {
                    collect_output(&mut capture, stream, &bytes, limits);
                    if limit_reached(&capture, limits) {
                        abort_tasks(tasks);
                        break;
                    }
                }
                Some(HostEvent::Exited { exit_code, .. }) => {
                    capture.exit_code = exit_code;
                    break;
                }
                None => {
                    abort_tasks(tasks);
                    return Err(HostError::new(HostErrorTag::ProcessWaitFailed));
                }
            }
        }
    }
    Ok(capture)
}

fn limit_reached(capture: &ProcessCapture, limits: CaptureLimits) -> bool {
    (limits.stop_on_stdout_limit && capture.stdout_overflow)
        || (limits.stop_on_stderr_limit && capture.stderr_overflow)
}

fn abort_tasks(tasks: &[JoinHandle<()>]) {
    for task in tasks {
        task.abort();
    }
}

fn collect_output(
    capture: &mut ProcessCapture,
    stream: OutputStream,
    bytes: &[u8],
    limits: CaptureLimits,
) {
    match stream {
        OutputStream::StandardOutput => append_capped(
            &mut capture.stdout,
            bytes,
            limits.stdout_bytes,
            &mut capture.stdout_overflow,
        ),
        OutputStream::StandardError => append_capped(
            &mut capture.stderr,
            bytes,
            limits.stderr_bytes,
            &mut capture.stderr_overflow,
        ),
    }
}

fn append_capped(target: &mut Vec<u8>, bytes: &[u8], limit: usize, overflow: &mut bool) {
    let room = limit.saturating_sub(target.len());
    let take = bytes.len().min(room);
    if let Some(part) = bytes.get(..take) {
        target.extend_from_slice(part);
    }
    if bytes.len() > take {
        *overflow = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn append_capped_allows_exact_limit_and_flags_extra_byte() {
        let mut target = Vec::new();
        let mut overflow = false;
        append_capped(&mut target, b"abcd", 4, &mut overflow);
        assert_eq!(target, b"abcd");
        assert!(!overflow);
        append_capped(&mut target, b"e", 4, &mut overflow);
        assert_eq!(target, b"abcd");
        assert!(overflow);
    }
}
