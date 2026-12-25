#![allow(dead_code)]

mod steer_and_settings;
mod step_checks;
pub use steer_and_settings::{
    SETTINGS_SAVE_ENV_NAME, SETTINGS_SAVE_ENV_VALUE, SteerPrompts, settings_save_env_vars,
};
pub use step_checks::{
    assert_idle_projection_clean, verify_settings_save_projection, verify_steer_projection,
};

use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::common::ws::{WebSocketClient, WsRead};
use crate::common::{
    ProcessOutput, ServerProcess, WAIT_TIMEOUT, derive_token, free_loopback_port,
    spawn_ready_with_token, unique_secret,
};
use crate::engine_support::{
    command_payload, command_response, open_socket, process_session, project_payload, send_payload,
    subscribe,
};
use raktar_core::{LOCAL_PROVIDER_ID, PERMISSION_MODE_ACCEPT_EDITS, PERMISSION_MODE_ASK_FIRST};
use raktar_server::state_home;
use raktar_store::Store;
use raktar_wire::{
    ANSWER_APPROVAL_REQUEST, CREATE_THREAD, Envelope, EnvelopeKind, LOCAL_AGENT_SETTINGS_UPDATE,
    PROJECT_CREATE, SEND_MESSAGE, SET_THREAD_PERMISSION_MODE, STOP_THREAD,
};
use serde_json::{Value, json};

pub const ENV_PROGRAM: &str = "RAKTAR_REAL_AGENT_PROGRAM";
pub const ENV_ARGS: &str = "RAKTAR_REAL_AGENT_ARGS";
pub const ENV_WORK_DIR: &str = "RAKTAR_REAL_AGENT_WORK_DIR";
pub const ENV_DATA_DIR: &str = "RAKTAR_REAL_AGENT_DATA_DIR";
pub const ENV_LOG_FILE: &str = "RAKTAR_REAL_AGENT_LOG_FILE";
pub const ENV_MODEL: &str = "RAKTAR_REAL_AGENT_MODEL";

pub const HOST: &str = "127.0.0.1";
pub const PROJECT_ID: &str = "real-agent-project";
pub const THREAD_ID: &str = "real-agent-thread";
pub const MODEL_THREAD_ID: &str = "real-agent-model-thread";
pub const THREAD_CONVERSATION_RECORD_KIND: &str = "thread_conversation";
pub const READY_TIMEOUT: Duration = Duration::from_secs(90);
pub const TURN_TIMEOUT: Duration = Duration::from_secs(120);
pub const FRAME_POLL_TIMEOUT: Duration = Duration::from_secs(5);
pub const STOP_WAIT_TIMEOUT: Duration = Duration::from_secs(60);
const DEFAULT_LOG_FILE_NAME: &str = "real-agent-transcript.jsonl";
const DEFAULT_MODEL_ID: &str = "default";
const WORK_STYLE_NORMAL: &str = "normal_work";
pub(super) const DELIVERY_AUTOMATIC: &str = "automatic";
const DECISION_APPROVE: &str = "approve";
pub(super) const DECISION_DECLINE: &str = "decline";

pub struct RealAgentConfig {
    pub program: PathBuf,
    pub arguments: Vec<String>,
    pub work_dir: PathBuf,
    pub data_dir: PathBuf,
    pub log_file: PathBuf,
    pub model: Option<String>,
}

impl RealAgentConfig {
    pub fn from_env() -> Result<Self, String> {
        let missing = missing_required_vars();
        if !missing.is_empty() {
            return Err(format!(
                "missing required environment variables for the real agent test: {}. Set {ENV_PROGRAM}, {ENV_WORK_DIR}, {ENV_DATA_DIR}, and optionally {ENV_ARGS}, {ENV_LOG_FILE}, and {ENV_MODEL}.",
                missing.join(", ")
            ));
        }
        let program = PathBuf::from(read_trimmed_env(ENV_PROGRAM));
        let work_dir = PathBuf::from(read_trimmed_env(ENV_WORK_DIR));
        let data_dir = PathBuf::from(read_trimmed_env(ENV_DATA_DIR));
        let arguments = parse_arguments(&read_trimmed_env(ENV_ARGS))?;
        let log_file = match read_trimmed_env(ENV_LOG_FILE) {
            text if !text.is_empty() => PathBuf::from(text),
            _ => data_dir.join(DEFAULT_LOG_FILE_NAME),
        };
        let model = match read_trimmed_env(ENV_MODEL) {
            text if !text.is_empty() => Some(text),
            _ => None,
        };
        Ok(Self {
            program,
            arguments,
            work_dir,
            data_dir,
            log_file,
            model,
        })
    }

    pub fn prepare_folders(&self) {
        fs::create_dir_all(&self.work_dir).expect("create work folder");
        fs::create_dir_all(&self.data_dir).expect("create data folder");
        if let Some(parent) = self.log_file.parent() {
            fs::create_dir_all(parent).expect("create log parent folder");
        }
    }
}

fn missing_required_vars() -> Vec<&'static str> {
    [ENV_PROGRAM, ENV_WORK_DIR, ENV_DATA_DIR]
        .into_iter()
        .filter(|name| read_trimmed_env(name).is_empty())
        .collect()
}

fn read_trimmed_env(name: &str) -> String {
    std::env::var(name)
        .map(|value| value.trim().to_string())
        .unwrap_or_default()
}

fn parse_arguments(raw: &str) -> Result<Vec<String>, String> {
    if raw.is_empty() {
        return Ok(Vec::new());
    }
    if raw.starts_with('[') {
        serde_json::from_str::<Vec<String>>(raw)
            .map_err(|error| format!("invalid JSON array in {ENV_ARGS}: {error}"))
    } else {
        Ok(raw.split_whitespace().map(str::to_string).collect())
    }
}

pub struct TranscriptLog {
    path: PathBuf,
}

impl TranscriptLog {
    pub fn open(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn record(&self, kind: &str, payload: Value) {
        let line = json!({ "kind": kind, "payload": payload });
        let Ok(text) = serde_json::to_string(&line) else {
            return;
        };
        if let Ok(mut file) = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
        {
            let _ = writeln!(file, "{text}");
        }
    }

    pub fn note(&self, step: &str, status: &str, detail: &str) {
        println!("STEP {step}: {status} - {detail}");
        self.record(
            "step",
            json!({ "step": step, "status": status, "detail": detail }),
        );
    }
}

pub struct RealServer {
    process: ServerProcess,
    pub port: u16,
    pub session: String,
    pub env: WebSocketClient,
}

impl RealServer {
    pub fn start(data_dir: &Path) -> Self {
        let port = free_loopback_port(HOST);
        let secret = unique_secret("real-agent-secret");
        let token = derive_token(&secret);
        let process = spawn_ready_with_token(data_dir, HOST, port, &secret, &token);
        let port = process.port();
        let session = process_session(port, &token);
        let mut env = open_socket(port, &session);
        subscribe(&mut env, "env-sub", "environment", json!({}));
        Self {
            process,
            port,
            session,
            env,
        }
    }

    pub fn configure_agent(&self, command_id: &str, program: &Path, arguments: &[String]) {
        let payload = json!({
            "enabled": true,
            "executable": program.to_string_lossy(),
            "arguments": arguments,
            "environment_variables": [],
        });
        let response = command_response(
            self.port,
            &self.session,
            command_id,
            LOCAL_AGENT_SETTINGS_UPDATE,
            payload,
        );
        assert_eq!(
            response.status,
            200,
            "configure agent failed: {}",
            String::from_utf8_lossy(&response.body)
        );
    }

    pub fn wait_provider_record(
        &mut self,
        log: &TranscriptLog,
        accept_snapshot_ready: bool,
    ) -> Value {
        let deadline = Instant::now() + READY_TIMEOUT;
        loop {
            assert!(
                Instant::now() < deadline,
                "timed out waiting for provider record from the real agent"
            );
            let frame = recv_frame(&mut self.env, FRAME_POLL_TIMEOUT);
            let Some(frame) = frame else { continue };
            log.record("env_frame", frame_to_json(&frame));
            if let Some(record) = extract_settled_provider_record(&frame, accept_snapshot_ready) {
                return record;
            }
        }
    }

    pub fn create_project(&self, workspace: &Path) {
        let payload = project_payload(
            PROJECT_ID,
            "Real Agent Project",
            &workspace.to_string_lossy(),
        );
        let reply = command_payload(
            self.port,
            &self.session,
            "cmd-project-create",
            PROJECT_CREATE,
            payload,
        );
        assert_eq!(reply["project"]["project_id"], PROJECT_ID);
    }

    pub fn create_ask_first_thread(&self) {
        let _ = self.create_ask_first_thread_with_model(
            "cmd-thread-create",
            THREAD_ID,
            "Real Agent Thread",
            DEFAULT_MODEL_ID,
        );
    }

    pub fn create_ask_first_thread_with_model(
        &self,
        command_id: &str,
        thread_id: &str,
        title: &str,
        model: &str,
    ) -> (Value, Value) {
        let payload = json!({
            "thread_id": thread_id,
            "project_id": PROJECT_ID,
            "title": title,
            "provider_id": LOCAL_PROVIDER_ID,
            "model": model,
            "permission_mode": PERMISSION_MODE_ASK_FIRST,
            "work_style": WORK_STYLE_NORMAL,
        });
        let reply = command_payload(
            self.port,
            &self.session,
            command_id,
            CREATE_THREAD,
            payload.clone(),
        );
        assert_eq!(reply["thread_id"], thread_id);
        (payload, reply)
    }

    pub fn set_permission_mode(&self, command_id: &str, mode: &str) {
        assert!(
            mode == PERMISSION_MODE_ASK_FIRST || mode == PERMISSION_MODE_ACCEPT_EDITS,
            "the real agent test never sets unrestricted mode"
        );
        let reply = command_payload(
            self.port,
            &self.session,
            command_id,
            SET_THREAD_PERMISSION_MODE,
            json!({ "thread_id": THREAD_ID, "permission_mode": mode }),
        );
        assert!(reply["cursor"].as_i64().is_some());
    }

    pub fn open_thread(&self, log: &TranscriptLog) -> ThreadSession {
        self.open_thread_id(THREAD_ID, log)
    }

    pub fn open_thread_id(&self, thread_id: &str, log: &TranscriptLog) -> ThreadSession {
        ThreadSession::open(self.port, &self.session, thread_id, log)
    }

    pub fn stop_in_order(mut self, log: &TranscriptLog) -> (Option<i32>, ProcessOutput) {
        self.process.stop_in_order();
        let status = self.process.wait_exit(STOP_WAIT_TIMEOUT);
        let output = self.process.finish();
        for line in &output.stderr {
            log.record("server_stderr", json!(line));
        }
        (status.and_then(|value| value.code()), output)
    }
}

pub(super) fn extract_settled_provider_record(
    frame: &Envelope,
    accept_snapshot_ready: bool,
) -> Option<Value> {
    if frame.name != "environment" {
        return None;
    }
    if frame.kind == EnvelopeKind::Snapshot && accept_snapshot_ready {
        let record = frame.payload["provider_records"]
            .as_array()?
            .first()?
            .clone();
        if record["status"].as_str() == Some("ready") {
            return Some(record);
        }
    }
    if frame.kind == EnvelopeKind::Update && frame.payload["part"] == "provider_records" {
        let record = frame.payload["value"].as_array()?.first()?.clone();
        let status = record["status"].as_str().unwrap_or("");
        if status != "checking" && !status.is_empty() {
            return Some(record);
        }
    }
    None
}

pub struct RunObservation {
    pub run_id: String,
    pub status: String,
    pub approval_requests: Vec<Value>,
    pub agent_texts: Vec<String>,
    pub error_items: Vec<Value>,
}

pub struct ThreadSession {
    pub(super) thread_id: String,
    pub(super) client: WebSocketClient,
    pub(super) known_runs: HashSet<String>,
}

impl ThreadSession {
    fn open(port: u16, session: &str, thread_id: &str, log: &TranscriptLog) -> Self {
        let mut client = open_socket(port, session);
        subscribe(
            &mut client,
            "thread-sub",
            "thread",
            json!({ "thread_id": thread_id, "stream_text": true }),
        );
        let snapshot = wait_thread_snapshot(&mut client, log);
        let known_runs = snapshot["runs"]
            .as_array()
            .map(|runs| {
                runs.iter()
                    .filter_map(|run| run["run_id"].as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        Self {
            thread_id: thread_id.to_string(),
            client,
            known_runs,
        }
    }

    pub fn send_and_observe(
        &mut self,
        server: &RealServer,
        command_id: &str,
        message_id: &str,
        text: &str,
        auto_decision: Option<&str>,
        log: &TranscriptLog,
    ) -> RunObservation {
        let sent = command_payload(
            server.port,
            &server.session,
            command_id,
            SEND_MESSAGE,
            send_payload(&self.thread_id, message_id, text, DELIVERY_AUTOMATIC),
        );
        assert!(sent["cursor"].as_i64().is_some());
        self.observe_until_terminal(server, auto_decision, log)
    }

    pub fn send_and_stop_during_run(
        &mut self,
        server: &RealServer,
        command_id: &str,
        message_id: &str,
        text: &str,
        log: &TranscriptLog,
    ) -> RunObservation {
        let sent = command_payload(
            server.port,
            &server.session,
            command_id,
            SEND_MESSAGE,
            send_payload(&self.thread_id, message_id, text, DELIVERY_AUTOMATIC),
        );
        assert!(sent["cursor"].as_i64().is_some());
        self.observe_and_stop(server, log)
    }

    fn observe_until_terminal(
        &mut self,
        server: &RealServer,
        auto_decision: Option<&str>,
        log: &TranscriptLog,
    ) -> RunObservation {
        let deadline = Instant::now() + TURN_TIMEOUT;
        let mut obs = empty_observation();
        let mut answer_seq = 0u32;
        loop {
            assert!(
                Instant::now() < deadline,
                "timed out waiting for the real agent run to end"
            );
            let Some(frame) = recv_frame(&mut self.client, FRAME_POLL_TIMEOUT) else {
                continue;
            };
            log.record("thread_frame", frame_to_json(&frame));
            if let Some(request_id) = record_thread_frame(&frame, &mut obs, &self.known_runs)
                && let Some(decision) = auto_decision
            {
                answer_seq += 1;
                answer_approval(
                    server,
                    &self.thread_id,
                    &format!("cmd-ans-{answer_seq}-{request_id}"),
                    &request_id,
                    decision,
                    log,
                );
            }
            if !obs.run_id.is_empty() && is_terminal_run_status(&obs.status) {
                self.known_runs.insert(obs.run_id.clone());
                return obs;
            }
        }
    }

    fn observe_and_stop(&mut self, server: &RealServer, log: &TranscriptLog) -> RunObservation {
        let deadline = Instant::now() + TURN_TIMEOUT;
        let mut obs = empty_observation();
        let mut stop_sent = false;
        let mut saw_running = false;
        loop {
            assert!(
                Instant::now() < deadline,
                "timed out waiting for stopped run to end"
            );
            let Some(frame) = recv_frame(&mut self.client, FRAME_POLL_TIMEOUT) else {
                if saw_running && !stop_sent {
                    send_stop_command(server, &self.thread_id, log);
                    stop_sent = true;
                }
                continue;
            };
            log.record("thread_frame", frame_to_json(&frame));
            let active = is_active_run_frame(&frame, &self.known_runs);
            let has_output = is_agent_output_frame(&frame);
            if let Some(request_id) = record_thread_frame(&frame, &mut obs, &self.known_runs) {
                answer_approval(
                    server,
                    &self.thread_id,
                    &format!("cmd-stop-decline-{request_id}"),
                    &request_id,
                    DECISION_DECLINE,
                    log,
                );
            }
            if active {
                saw_running = true;
            }
            if saw_running && has_output && !stop_sent {
                send_stop_command(server, &self.thread_id, log);
                stop_sent = true;
            }
            if !obs.run_id.is_empty() && is_terminal_run_status(&obs.status) {
                self.known_runs.insert(obs.run_id.clone());
                return obs;
            }
        }
    }
}

pub(super) fn empty_observation() -> RunObservation {
    RunObservation {
        run_id: String::new(),
        status: String::new(),
        approval_requests: Vec::new(),
        agent_texts: Vec::new(),
        error_items: Vec::new(),
    }
}

pub(super) fn answer_approval(
    server: &RealServer,
    thread_id: &str,
    command_id: &str,
    request_id: &str,
    decision: &str,
    log: &TranscriptLog,
) {
    assert!(decision == DECISION_APPROVE || decision == DECISION_DECLINE);
    let reply = command_response(
        server.port,
        &server.session,
        command_id,
        ANSWER_APPROVAL_REQUEST,
        json!({
            "thread_id": thread_id,
            "request_id": request_id,
            "approval_decision": decision,
        }),
    );
    log.record(
        "approval_answer_reply",
        json!({
            "request_id": request_id,
            "decision": decision,
            "status": reply.status,
            "body": String::from_utf8_lossy(&reply.body),
        }),
    );
    assert_eq!(reply.status, 200);
}

fn send_stop_command(server: &RealServer, thread_id: &str, log: &TranscriptLog) {
    let reply = command_response(
        server.port,
        &server.session,
        "cmd-stop-thread",
        STOP_THREAD,
        json!({ "thread_id": thread_id }),
    );
    log.record(
        "stop_thread_reply",
        json!({
            "status": reply.status,
            "body": String::from_utf8_lossy(&reply.body),
        }),
    );
    assert_eq!(reply.status, 200);
}

pub(super) fn is_active_run_frame(frame: &Envelope, known_runs: &HashSet<String>) -> bool {
    let Some(event) = thread_event(frame) else {
        return false;
    };
    event["type"] == "run.updated"
        && event["payload"]["status"] == "running"
        && event["payload"]["run_id"]
            .as_str()
            .is_some_and(|id| !known_runs.contains(id))
}

pub(super) fn is_agent_output_frame(frame: &Envelope) -> bool {
    if frame.kind == EnvelopeKind::Update && frame.name == "thread" {
        if frame.payload.get("chunk").is_some() || frame.payload.get("text_chunk").is_some() {
            return true;
        }
        if let Some(event) = thread_event(frame)
            && event["type"] == "activity_item.changed"
            && event["payload"]["item"]["body"]["maker"] == "agent"
        {
            return true;
        }
    }
    false
}

pub(super) fn record_thread_frame(
    frame: &Envelope,
    obs: &mut RunObservation,
    known_runs: &HashSet<String>,
) -> Option<String> {
    let event = thread_event(frame)?;
    match event["type"].as_str()? {
        "approval_request.pending" => {
            let payload = event["payload"].clone();
            let id = payload["request_id"].as_str().map(str::to_string);
            obs.approval_requests.push(payload);
            id
        }
        "activity_item.changed" => {
            let item = &event["payload"]["item"];
            if item["body"]["maker"] == "agent"
                && let Some(text) = item["body"]["text"].as_str()
            {
                obs.agent_texts.push(text.to_string());
            }
            if item["type"] == "error" {
                obs.error_items.push(item.clone());
            }
            None
        }
        "run.updated" => {
            if let Some(run_id) = event["payload"]["run_id"].as_str()
                && !known_runs.contains(run_id)
                && let Some(status) = event["payload"]["status"].as_str()
            {
                obs.run_id = run_id.to_string();
                obs.status = status.to_string();
            }
            None
        }
        _ => None,
    }
}

pub fn thread_projection(server: &RealServer, log: &TranscriptLog) -> Value {
    thread_projection_for(server, THREAD_ID, log)
}

pub fn thread_projection_for(server: &RealServer, thread_id: &str, log: &TranscriptLog) -> Value {
    let mut client = open_socket(server.port, &server.session);
    subscribe(
        &mut client,
        "projection-sub",
        "thread",
        json!({ "thread_id": thread_id, "stream_text": false }),
    );
    wait_thread_snapshot(&mut client, log)
}

pub fn read_conversation_record(data_dir: &Path) -> Option<String> {
    let store = Store::open(state_home::database_path(data_dir)).expect("open store");
    store
        .read_model_row(THREAD_CONVERSATION_RECORD_KIND, THREAD_ID)
        .expect("read conversation record")
}

fn wait_thread_snapshot(client: &mut WebSocketClient, log: &TranscriptLog) -> Value {
    let deadline = Instant::now() + WAIT_TIMEOUT;
    loop {
        assert!(Instant::now() < deadline, "thread snapshot timeout");
        let Some(frame) = recv_frame(client, FRAME_POLL_TIMEOUT) else {
            continue;
        };
        log.record("thread_snapshot", frame_to_json(&frame));
        if frame.kind == EnvelopeKind::Snapshot && frame.name == "thread" {
            return frame.payload["projection"].clone();
        }
    }
}

pub(super) fn recv_frame(client: &mut WebSocketClient, timeout: Duration) -> Option<Envelope> {
    match client.recv(timeout) {
        WsRead::Frame(envelope) => Some(envelope),
        WsRead::Timeout => None,
        WsRead::Closed => panic!("socket closed while waiting for frame"),
    }
}

pub(super) fn thread_event(frame: &Envelope) -> Option<&Value> {
    if frame.kind == EnvelopeKind::Update && frame.name == "thread" {
        frame.payload.get("event")
    } else {
        None
    }
}

pub(super) fn frame_to_json(frame: &Envelope) -> Value {
    json!({
        "kind": format!("{:?}", frame.kind),
        "id": frame.id,
        "name": frame.name,
        "payload": frame.payload,
    })
}

pub(super) fn is_terminal_run_status(status: &str) -> bool {
    matches!(status, "completed" | "failed" | "interrupted" | "cancelled")
}
