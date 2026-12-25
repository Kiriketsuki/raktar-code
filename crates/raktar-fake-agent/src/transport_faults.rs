use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};

use agent_client_protocol::v1::schema::PromptResponse;
use agent_client_protocol::v1::{ConnectionTo, Responder};
use agent_client_protocol::{Client, Result};

use crate::child_proc;

const OVERLONG_BYTES: usize = 16 * 1024 * 1024 + 4096;
const OVERLONG_CHUNK_BYTES: usize = 64 * 1024;
const OVERLONG_BYTE: u8 = b'a';

static FAULT_TRIGGERED: AtomicBool = AtomicBool::new(false);

pub(crate) fn should_hold_after_disconnect() -> bool {
    FAULT_TRIGGERED.load(Ordering::SeqCst)
}

pub(crate) fn handle_break_transport(
    responder: Responder<PromptResponse>,
    cx: ConnectionTo<Client>,
) -> Result<()> {
    FAULT_TRIGGERED.store(true, Ordering::SeqCst);
    std::thread::spawn(|| write_overlong(true));
    hold_turn_open(responder, cx)
}

pub(crate) fn handle_overlong_line(
    responder: Responder<PromptResponse>,
    cx: ConnectionTo<Client>,
) -> Result<()> {
    FAULT_TRIGGERED.store(true, Ordering::SeqCst);
    std::thread::spawn(|| write_overlong(false));
    hold_turn_open(responder, cx)
}

fn write_overlong(end_with_newline: bool) {
    let chunk = [OVERLONG_BYTE; OVERLONG_CHUNK_BYTES];
    let mut stdout = std::io::stdout().lock();
    let mut written = 0usize;
    while written < OVERLONG_BYTES {
        let count = (OVERLONG_BYTES - written).min(chunk.len());
        if stdout.write_all(&chunk[..count]).is_err() {
            return;
        }
        written += count;
    }
    if end_with_newline && stdout.write_all(b"\n").is_err() {
        return;
    }
    if let Err(error) = stdout.flush()
        && error.kind() != std::io::ErrorKind::BrokenPipe
    {
        // The server closes stdout as soon as it rejects the overlong frame.
        eprintln!("transport fault flush failed: {error}");
    }
}

fn hold_turn_open(responder: Responder<PromptResponse>, cx: ConnectionTo<Client>) -> Result<()> {
    cx.spawn(async move {
        let _held = responder;
        child_proc::hold_ignoring_stop().await;
        Ok(())
    })
}
