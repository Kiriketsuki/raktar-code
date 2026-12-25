//! Shared test fixtures and recording fakes for queue edit window tests.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use raktar_app::approval_card::{ApprovalAnswerCall, ApprovalAnswerPort};
use raktar_app::environment_data::EnvironmentViewData;
use raktar_app::environment_parts::{EnvironmentParts, LocalAgentSettings};
use raktar_app::permission_mode_view::SetPermissionModeCall;
use raktar_app::queue_host::QueueCall;
use raktar_client::{
    ClientError, EditQueuedMessageInput, RemoveQueuedMessageInput, SetThreadPermissionModeInput,
};
use raktar_wire::{ErrorPayload, ErrorTag};
use serde_json::{Value, json};

use super::composer::THREAD_ID;

pub const ACTIVE_RUN: &str = "r1";
pub const Q1: &str = "q1";
pub const Q2: &str = "q2";
pub const Q3: &str = "q3";
pub const M1: &str = "qm1";
pub const M2: &str = "qm2";
pub const M3: &str = "qm3";
pub const TEXT_1: &str = "first queued note";
pub const TEXT_2: &str = "second queued note";
pub const TEXT_3: &str = "third queued note";
pub const LOCAL_MODES: [&str; 3] = ["ask_first", "accept_edits", "unrestricted"];
pub const TIMESTAMP: &str = "2026-12-24T12:00:00Z";

pub type AnswerCalls = Rc<RefCell<Vec<ApprovalAnswerCall>>>;

#[derive(Default)]
pub struct RecordingQueueCall {
    edits: Mutex<Vec<(String, u64, EditQueuedMessageInput)>>,
    removes: Mutex<Vec<(String, RemoveQueuedMessageInput)>>,
}

impl RecordingQueueCall {
    pub fn edits(&self) -> Vec<(String, u64, EditQueuedMessageInput)> {
        self.edits.lock().expect("edits lock").clone()
    }

    pub fn removes(&self) -> Vec<(String, RemoveQueuedMessageInput)> {
        self.removes.lock().expect("removes lock").clone()
    }
}

impl QueueCall for RecordingQueueCall {
    fn start_edit_queued_message(
        &self,
        id: String,
        attempt_id: u64,
        input: EditQueuedMessageInput,
    ) {
        self.edits
            .lock()
            .expect("edits lock")
            .push((id, attempt_id, input));
    }

    fn start_remove_queued_message(&self, id: String, input: RemoveQueuedMessageInput) {
        self.removes.lock().expect("removes lock").push((id, input));
    }
}

pub struct RecordingAnswerPort {
    pub calls: AnswerCalls,
}

impl ApprovalAnswerPort for RecordingAnswerPort {
    fn start_answer(&mut self, call: ApprovalAnswerCall) -> Result<(), String> {
        self.calls.borrow_mut().push(call);
        Ok(())
    }
}

#[derive(Default)]
pub struct RecordingModeCall {
    calls: Mutex<Vec<(String, SetThreadPermissionModeInput)>>,
}

impl RecordingModeCall {
    pub fn calls(&self) -> Vec<(String, SetThreadPermissionModeInput)> {
        self.calls.lock().expect("mode calls lock").clone()
    }
}

impl SetPermissionModeCall for RecordingModeCall {
    fn start_set_permission_mode(&self, id: String, input: SetThreadPermissionModeInput) {
        self.calls
            .lock()
            .expect("mode calls lock")
            .push((id, input));
    }
}

pub fn live_environment() -> EnvironmentViewData {
    let record = json!({
        "provider_id": "local", "status": "ready", "found": true,
        "version": null, "sign_in_status": "unknown", "message": null,
        "checked_at": TIMESTAMP,
        "models": [{"id": "m1", "name": "Model 1", "default_flag": true}],
        "permission_modes": LOCAL_MODES
    });
    let settings = LocalAgentSettings {
        provider_id: "local".to_string(),
        enabled: true,
        display_name: Some("Local agent".to_string()),
        executable: String::new(),
        arguments: Vec::new(),
        environment_variables: Vec::new(),
    };
    EnvironmentViewData::Live(Arc::new(EnvironmentParts {
        environment_profile: Arc::new(json!({})),
        server_settings: Arc::new(json!({})),
        keyboard_bindings: Arc::new(Default::default()),
        provider_records: Arc::new(Value::Array(vec![record])),
        local_agent_settings: Arc::new(vec![settings]),
        startup_report: Arc::new(None),
    }))
}

pub fn run_json(
    run_id: &str,
    ordinal: u64,
    msg_id: &str,
    status: &str,
    started: bool,
    on_hold: bool,
    queued_text: Option<&str>,
) -> Value {
    let started_at = started.then_some(TIMESTAMP);
    let mut run = json!({
        "run_id": run_id, "thread_id": THREAD_ID, "ordinal": ordinal,
        "user_message_id": msg_id, "status": status, "provider": "local",
        "model": "m1", "requested_at": TIMESTAMP, "started_at": started_at,
        "completed_at": null, "on_hold": on_hold
    });
    if let Some(text) = queued_text {
        run["queued_message"] = json!({
            "message_id": msg_id, "maker": "user", "text": text, "created_at": TIMESTAMP
        });
    }
    run
}

pub fn active_run() -> Value {
    run_json(ACTIVE_RUN, 1, "u1", "running", false, false, None)
}

pub fn queued_run(id: &str, ordinal: u64, msg_id: &str, text: &str, on_hold: bool) -> Value {
    run_json(id, ordinal, msg_id, "queued", false, on_hold, Some(text))
}

pub fn started_run(id: &str, ordinal: u64, msg_id: &str) -> Value {
    run_json(id, ordinal, msg_id, "running", true, false, None)
}

pub fn promoted_item(run_id: &str, item_id: &str, ordinal: u64, text: &str) -> Value {
    json!({
        "item_id": item_id, "thread_id": THREAD_ID, "run_id": run_id,
        "ordinal": ordinal, "type": "message", "status": "completed",
        "body": { "role": "user", "maker": "user", "text": text, "created_at": TIMESTAMP },
        "updated_at": TIMESTAMP
    })
}

pub fn pending_entry(request_id: &str) -> Value {
    json!({
        "request_id": request_id, "kind": "command", "state": "pending",
        "answer_state": "live", "created_at": TIMESTAMP
    })
}

pub fn approval_item(request_id: &str, ordinal: u64) -> Value {
    json!({
        "item_id": format!("request:{request_id}"), "thread_id": THREAD_ID,
        "run_id": ACTIVE_RUN, "ordinal": ordinal, "type": "approval_request",
        "status": "waiting",
        "body": {
            "request_id": request_id, "kind": "command", "detail": "echo wait",
            "reason": "Need permission.", "paths_unknown": false, "started_at": TIMESTAMP
        },
        "updated_at": TIMESTAMP
    })
}

pub fn proj(runs: Vec<Value>) -> Value {
    proj_with(runs, Vec::new(), Vec::new())
}

pub fn proj_with(runs: Vec<Value>, pending: Vec<Value>, items: Vec<Value>) -> Value {
    json!({
        "thread": {
            "thread_id": THREAD_ID, "title": "Release plan", "provider": "local",
            "model": "m1", "permission_mode": "ask_first", "status": "running"
        },
        "runs": runs, "pending_requests": pending, "items": items
    })
}

pub fn two_queued(first: &str, second: &str) -> Value {
    proj(vec![
        active_run(),
        queued_run(Q2, 3, M2, second, false),
        queued_run(Q1, 2, M1, first, false),
    ])
}

pub fn with_approval(runs: Vec<Value>) -> Value {
    proj_with(
        runs,
        vec![pending_entry("req-1")],
        vec![approval_item("req-1", 1)],
    )
}

pub fn qid(prefix: &str, run_id: &str) -> String {
    format!("{prefix}{run_id}")
}

pub fn server_error(tag: ErrorTag, message: &str) -> ClientError {
    ClientError::server(ErrorPayload::new(tag, message))
}
