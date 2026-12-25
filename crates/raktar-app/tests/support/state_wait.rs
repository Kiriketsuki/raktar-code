#![allow(dead_code)]
//! Shared polling waits for saved local state files.

use std::thread;
use std::time::{Duration, Instant};

use raktar_app::state_writer::StateWriteRunner;

const SAVED_WAIT_LIMIT: Duration = Duration::from_secs(5);
const SAVED_WAIT_STEP: Duration = Duration::from_millis(10);

/// Return an error when a scheduled write is due after `start_ms` before the first poll.
pub fn check_initial_due_time(runner: &StateWriteRunner, start_ms: i64) -> Result<(), String> {
    if let Some(due_ms) = runner.latest_due_ms()
        && due_ms > start_ms
    {
        return Err(format!(
            "scheduled write is not due at start_ms={start_ms}: latest_due_ms={due_ms}"
        ));
    }
    Ok(())
}

/// Poll at `drain_ms` until a failed write is drained and schedules the retry at `expected_due_ms`.
pub fn wait_for_retry_schedule_at(
    runner: &mut StateWriteRunner,
    drain_ms: i64,
    expected_due_ms: i64,
) -> bool {
    let started = Instant::now();
    loop {
        runner.poll(drain_ms);
        if let Some(due_ms) = runner.latest_due_ms() {
            assert_eq!(
                due_ms, expected_due_ms,
                "retry deadline after drain at {drain_ms} must match expected"
            );
            return true;
        }
        if started.elapsed() >= SAVED_WAIT_LIMIT {
            break;
        }
        thread::sleep(SAVED_WAIT_STEP);
    }
    runner.poll(drain_ms);
    if let Some(due_ms) = runner.latest_due_ms() {
        assert_eq!(
            due_ms, expected_due_ms,
            "retry deadline after drain at {drain_ms} must match expected"
        );
        return true;
    }
    false
}

/// Poll the runner at `start_ms`, then follow retry deadlines until writes end and the condition holds.
pub fn wait_for_saved_state(
    runner: &mut StateWriteRunner,
    start_ms: i64,
    mut condition: impl FnMut() -> bool,
) -> bool {
    if let Err(reason) = check_initial_due_time(runner, start_ms) {
        panic!("{reason}");
    }
    let started = Instant::now();
    let mut now_ms = start_ms;
    runner.poll(now_ms);
    loop {
        if !runner.has_pending_writes() && condition() {
            return true;
        }
        if started.elapsed() >= SAVED_WAIT_LIMIT {
            break;
        }
        thread::sleep(SAVED_WAIT_STEP);
        if let Some(due_ms) = runner.latest_due_ms() {
            now_ms = now_ms.max(due_ms);
        }
        runner.poll(now_ms);
    }
    if let Some(due_ms) = runner.latest_due_ms() {
        now_ms = now_ms.max(due_ms);
    }
    runner.poll(now_ms);
    !runner.has_pending_writes() && condition()
}
