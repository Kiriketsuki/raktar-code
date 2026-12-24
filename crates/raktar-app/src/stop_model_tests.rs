use std::time::Duration;

use jiff::Timestamp;
use raktar_client::{EmergencyStopOutcome, EmergencyStopReply, StopThreadReply};
use raktar_wire::{ErrorPayload, ErrorTag};
use serde_json::{Map, json};

use super::*;
use crate::notices::NoticeKind;

fn ts(secs: i64) -> Timestamp {
    Timestamp::from_millisecond(secs * 1_000).expect("timestamp")
}

fn at(mono_ms: u64, wall_secs: i64) -> StopClock {
    StopClock {
        mono: Duration::from_millis(mono_ms),
        wall: ts(wall_secs),
    }
}

fn step(model: StopModel, clock: StopClock, input: StopInput) -> (StopModel, Vec<StopOutput>) {
    model.step(StopEvent { at: clock, input })
}

fn running_run(run_id: &str) -> PresentedRun {
    PresentedRun::from_raw(run_id, "running", None, false)
}

fn ready_in_thread(thread_id: &str, run_id: &str) -> StopModel {
    let clock = at(0, 0);
    let (model, _) = step(
        StopModel::new(),
        clock,
        StopInput::Connection {
            state: ConnectionState::Connected,
        },
    );
    let (model, _) = step(
        model,
        clock,
        StopInput::RunChanged {
            thread_id: thread_id.to_string(),
            run: Some(running_run(run_id)),
        },
    );
    model
}

fn press(thread_id: &str, run_id: &str, command_id: &str) -> StopInput {
    StopInput::Press {
        thread_id: thread_id.to_string(),
        run_id: run_id.to_string(),
        command_id: command_id.to_string(),
    }
}

fn emergency_press(thread_id: &str, run_id: &str, command_id: &str) -> StopInput {
    StopInput::EmergencyPress {
        thread_id: thread_id.to_string(),
        run_id: run_id.to_string(),
        command_id: command_id.to_string(),
    }
}

fn unanswered(thread_id: &str, run_id: &str) -> StopModel {
    let (model, _) = step(
        ready_in_thread(thread_id, run_id),
        at(0, 0),
        press(thread_id, run_id, "stop-1"),
    );
    let (model, _) = step(model, at(10_000, 10), StopInput::Tick);
    model
}

#[path = "stop_model_line_tests.rs"]
mod line_tests;

#[path = "stop_model_emergency_tests.rs"]
mod emergency_tests;

#[path = "stop_model_composer_tests.rs"]
mod composer_tests;
