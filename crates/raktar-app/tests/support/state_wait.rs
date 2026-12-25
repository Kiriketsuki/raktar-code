#![allow(dead_code)]
//! Shared polling waits for saved local state files.

use std::thread;
use std::time::{Duration, Instant};

use raktar_app::state_writer::StateWriteRunner;

const SAVED_WAIT_LIMIT: Duration = Duration::from_secs(5);
const SAVED_WAIT_STEP: Duration = Duration::from_millis(10);

/// Poll the runner at or past its next due write until pending writes end and the condition holds.
pub fn wait_for_saved_state(
    runner: &mut StateWriteRunner,
    start_ms: i64,
    mut condition: impl FnMut() -> bool,
) -> bool {
    let started = Instant::now();
    let mut now_ms = start_ms;
    loop {
        if let Some(due_ms) = runner.latest_due_ms() {
            now_ms = now_ms.max(due_ms);
        }
        runner.poll(now_ms);
        if !runner.has_pending_writes() && condition() {
            return true;
        }
        if started.elapsed() >= SAVED_WAIT_LIMIT {
            break;
        }
        thread::sleep(SAVED_WAIT_STEP);
    }
    if let Some(due_ms) = runner.latest_due_ms() {
        now_ms = now_ms.max(due_ms);
    }
    runner.poll(now_ms);
    !runner.has_pending_writes() && condition()
}
