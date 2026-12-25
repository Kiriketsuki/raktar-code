use std::path::Path;
use std::time::{Duration, Instant};

use raktar_core::{ACTIVITY_ITEM_STATUS_RUNNING, ACTIVITY_ITEM_TYPE_MESSAGE, MESSAGE_MAKER_AGENT};
use raktar_wire::{Envelope, EnvelopeKind, LOCAL_AGENT_SETTINGS_UPDATE, SEND_MESSAGE};
use serde_json::{Value, json};

use super::{
    DECISION_DECLINE, DELIVERY_AUTOMATIC, FRAME_POLL_TIMEOUT, READY_TIMEOUT, RealServer,
    RunObservation, TURN_TIMEOUT, ThreadSession, TranscriptLog, answer_approval, empty_observation,
    extract_settled_provider_record, frame_to_json, is_active_run_frame, is_agent_output_frame,
    is_terminal_run_status, record_thread_frame, recv_frame, thread_event,
};
use crate::engine_support::{
    command_payload, command_response, open_socket, send_payload, subscribe,
};

pub const DELIVERY_STEER: &str = "steer";
pub const SETTINGS_SAVE_ENV_NAME: &str = "RAKTAR_REAL_AGENT_SETTINGS_SAVE";
pub const SETTINGS_SAVE_ENV_VALUE: &str = "idle-save-1";

const STREAM_ENVIRONMENT: &str = "environment";
const ENV_SAVE_SUB_ID: &str = "env-save-sub";
const HTTP_OK: u16 = 200;
const STEER_FALLBACK_WAIT: Duration = Duration::from_secs(20);
const TRIGGER_AGENT_MESSAGE: &str = "agent_message_running";
const TRIGGER_AGENT_OUTPUT_FALLBACK: &str = "agent_output_fallback";
const TRIGGER_RUNNING_TIMEOUT: &str = "running_fallback_timeout";
const EVENT_ACTIVITY_ITEM_CHANGED: &str = "activity_item.changed";

pub struct SteerPrompts<'a> {
    pub initial_command_id: &'a str,
    pub initial_message_id: &'a str,
    pub initial_text: &'a str,
    pub steer_command_id: &'a str,
    pub steer_message_id: &'a str,
    pub steer_text: &'a str,
}

pub struct SteerRunObservation {
    pub run: RunObservation,
    pub steer_sent: bool,
    pub steer_trigger: String,
}

struct SteerLoopState {
    obs: RunObservation,
    steer_sent: bool,
    steer_trigger: String,
    running_since: Option<Instant>,
}

pub fn settings_save_env_vars() -> Vec<Value> {
    vec![json!({
        "name": SETTINGS_SAVE_ENV_NAME,
        "value": SETTINGS_SAVE_ENV_VALUE,
        "sensitive": false,
        "redacted": false,
    })]
}

impl RealServer {
    pub fn save_agent_settings_and_wait_ready(
        &self,
        command_id: &str,
        program: &Path,
        arguments: &[String],
        environment_variables: Vec<Value>,
        log: &TranscriptLog,
    ) -> Value {
        let mut env_ws = open_socket(self.port, &self.session);
        subscribe(&mut env_ws, ENV_SAVE_SUB_ID, STREAM_ENVIRONMENT, json!({}));
        wait_env_snapshot(&mut env_ws, log);
        let payload = json!({
            "enabled": true,
            "executable": program.to_string_lossy(),
            "arguments": arguments,
            "environment_variables": environment_variables,
        });
        let response = command_response(
            self.port,
            &self.session,
            command_id,
            LOCAL_AGENT_SETTINGS_UPDATE,
            payload,
        );
        log.record(
            "settings_save_reply",
            json!({
                "status": response.status,
                "body": String::from_utf8_lossy(&response.body),
            }),
        );
        assert_eq!(
            response.status,
            HTTP_OK,
            "settings save failed: {}",
            String::from_utf8_lossy(&response.body)
        );
        wait_env_settled_provider_record(&mut env_ws, log)
    }
}

fn wait_env_snapshot(client: &mut crate::common::ws::WebSocketClient, log: &TranscriptLog) {
    let deadline = Instant::now() + READY_TIMEOUT;
    loop {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for environment snapshot before settings save"
        );
        let Some(frame) = recv_frame(client, FRAME_POLL_TIMEOUT) else {
            continue;
        };
        log.record("env_save_frame", frame_to_json(&frame));
        if frame.kind == EnvelopeKind::Snapshot && frame.name == STREAM_ENVIRONMENT {
            return;
        }
    }
}

fn wait_env_settled_provider_record(
    client: &mut crate::common::ws::WebSocketClient,
    log: &TranscriptLog,
) -> Value {
    let deadline = Instant::now() + READY_TIMEOUT;
    loop {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for provider record after settings save"
        );
        let Some(frame) = recv_frame(client, FRAME_POLL_TIMEOUT) else {
            continue;
        };
        log.record("env_save_frame", frame_to_json(&frame));
        if let Some(record) = extract_settled_provider_record(&frame, false) {
            return record;
        }
    }
}

impl ThreadSession {
    pub fn send_and_steer_during_run(
        &mut self,
        server: &RealServer,
        prompts: &SteerPrompts<'_>,
        log: &TranscriptLog,
    ) -> SteerRunObservation {
        let sent = command_payload(
            server.port,
            &server.session,
            prompts.initial_command_id,
            SEND_MESSAGE,
            send_payload(
                &self.thread_id,
                prompts.initial_message_id,
                prompts.initial_text,
                DELIVERY_AUTOMATIC,
            ),
        );
        assert!(sent["cursor"].as_i64().is_some());
        self.observe_and_steer(server, prompts, log)
    }

    fn observe_and_steer(
        &mut self,
        server: &RealServer,
        prompts: &SteerPrompts<'_>,
        log: &TranscriptLog,
    ) -> SteerRunObservation {
        let deadline = Instant::now() + TURN_TIMEOUT;
        let mut state = SteerLoopState {
            obs: empty_observation(),
            steer_sent: false,
            steer_trigger: String::new(),
            running_since: None,
        };
        loop {
            assert!(
                Instant::now() < deadline,
                "timed out waiting for steered run to end"
            );
            let Some(frame) = recv_frame(&mut self.client, FRAME_POLL_TIMEOUT) else {
                maybe_fire_timeout_steer(server, &self.thread_id, prompts, &mut state, log);
                continue;
            };
            self.handle_steer_frame(server, prompts, &frame, &mut state, log);
            if !state.obs.run_id.is_empty() && is_terminal_run_status(&state.obs.status) {
                self.known_runs.insert(state.obs.run_id.clone());
                return SteerRunObservation {
                    run: state.obs,
                    steer_sent: state.steer_sent,
                    steer_trigger: state.steer_trigger,
                };
            }
        }
    }

    fn handle_steer_frame(
        &mut self,
        server: &RealServer,
        prompts: &SteerPrompts<'_>,
        frame: &Envelope,
        state: &mut SteerLoopState,
        log: &TranscriptLog,
    ) {
        log.record("thread_frame", frame_to_json(frame));
        if is_active_run_frame(frame, &self.known_runs) && state.running_since.is_none() {
            state.running_since = Some(Instant::now());
        }
        if let Some(request_id) = record_thread_frame(frame, &mut state.obs, &self.known_runs) {
            answer_approval(
                server,
                &self.thread_id,
                &format!("cmd-steer-decline-{request_id}"),
                &request_id,
                DECISION_DECLINE,
                log,
            );
        }
        if !state.steer_sent
            && let Some(trigger) =
                steer_trigger_for_frame(frame, &state.obs.run_id, state.running_since)
        {
            send_steer_command(server, &self.thread_id, prompts, log);
            state.steer_sent = true;
            state.steer_trigger = trigger.to_string();
        }
    }
}

fn maybe_fire_timeout_steer(
    server: &RealServer,
    thread_id: &str,
    prompts: &SteerPrompts<'_>,
    state: &mut SteerLoopState,
    log: &TranscriptLog,
) {
    if !state.steer_sent && fallback_elapsed(state.running_since) {
        send_steer_command(server, thread_id, prompts, log);
        state.steer_sent = true;
        state.steer_trigger = TRIGGER_RUNNING_TIMEOUT.to_string();
    }
}

fn fallback_elapsed(running_since: Option<Instant>) -> bool {
    running_since.is_some_and(|start| start.elapsed() >= STEER_FALLBACK_WAIT)
}

fn steer_trigger_for_frame(
    frame: &Envelope,
    run_id: &str,
    running_since: Option<Instant>,
) -> Option<&'static str> {
    running_since?;
    if is_running_agent_message_frame(frame, run_id) {
        return Some(TRIGGER_AGENT_MESSAGE);
    }
    if fallback_elapsed(running_since) && is_agent_output_frame(frame) {
        return Some(TRIGGER_AGENT_OUTPUT_FALLBACK);
    }
    None
}

fn send_steer_command(
    server: &RealServer,
    thread_id: &str,
    prompts: &SteerPrompts<'_>,
    log: &TranscriptLog,
) {
    let reply = command_response(
        server.port,
        &server.session,
        prompts.steer_command_id,
        SEND_MESSAGE,
        send_payload(
            thread_id,
            prompts.steer_message_id,
            prompts.steer_text,
            DELIVERY_STEER,
        ),
    );
    log.record(
        "steer_send_reply",
        json!({
            "status": reply.status,
            "body": String::from_utf8_lossy(&reply.body),
        }),
    );
    assert_eq!(
        reply.status,
        HTTP_OK,
        "steer send failed: {}",
        String::from_utf8_lossy(&reply.body)
    );
}

pub fn is_running_agent_message_frame(frame: &Envelope, run_id: &str) -> bool {
    let Some(event) = thread_event(frame) else {
        return false;
    };
    if event["type"] != EVENT_ACTIVITY_ITEM_CHANGED {
        return false;
    }
    let item = &event["payload"]["item"];
    item["run_id"].as_str() == Some(run_id)
        && item["type"] == ACTIVITY_ITEM_TYPE_MESSAGE
        && item["body"]["maker"] == MESSAGE_MAKER_AGENT
        && item["status"] == ACTIVITY_ITEM_STATUS_RUNNING
}
