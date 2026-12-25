#![allow(dead_code)]

use std::collections::HashSet;
use std::path::Path;
use std::time::{Duration, Instant};

use crate::common::ws::WebSocketClient;
use crate::common::{ProcessOutput, ServerProcess, TempHome, WAIT_TIMEOUT};
use crate::engine_support::{
    FRAME_TIMEOUT, command_payload, command_response, expect_frame, open_socket,
    open_socket_with_pass, process_session, project_payload, send_payload, spawn_process,
    subscribe, thread_payload,
};
use raktar_wire::{
    CREATE_THREAD, Envelope, EnvelopeKind, LOCAL_AGENT_SETTINGS_UPDATE, PROJECT_CREATE,
    SEND_MESSAGE,
};
use serde_json::{Value, json};

pub const PROJECT_ID: &str = "project-1";
pub const THREAD_ID: &str = "thread-1";
pub const THREAD_STREAM: &str = "thread";
pub const THREAD_CONVERSATION_RECORD_KIND: &str = "thread_conversation";
pub const THREAD_CONVERSATION_EVENT: &str = "thread.conversation_opened";
pub const CONVERSATION_NOTICE_TEXT: &str =
    "The agent could not open the earlier conversation and does not know the messages above.";
const RUN_POLL: Duration = Duration::from_millis(20);

pub struct RunningServer {
    pub process: ServerProcess,
    pub port: u16,
    pub session: String,
    env: WebSocketClient,
}

impl RunningServer {
    pub fn start(home: &TempHome) -> Self {
        let (process, port, startup_token) = spawn_process(home);
        let session = process_session(port, &startup_token);
        process.register_secret(&session);
        let (mut env, env_pass) = open_socket_with_pass(port, &session);
        process.register_secret(&env_pass);
        subscribe(&mut env, "env-sub", "environment", json!({}));
        Self {
            process,
            port,
            session,
            env,
        }
    }

    pub fn configure_agent(&mut self, command_id: &str, executable: &Path, arguments: &[&str]) {
        self.configure_agent_expect_status(command_id, executable, arguments, "ready");
    }

    pub fn configure_agent_expect_status(
        &mut self,
        command_id: &str,
        executable: &Path,
        arguments: &[&str],
        expected_status: &str,
    ) {
        let binary = executable.to_string_lossy().into_owned();
        let response = command_response(
            self.port,
            &self.session,
            command_id,
            LOCAL_AGENT_SETTINGS_UPDATE,
            agent_payload(&binary, arguments),
        );
        assert_eq!(response.status, 200);
        self.wait_provider_status(expected_status);
    }

    fn wait_provider_status(&mut self, expected_status: &str) {
        let deadline = Instant::now() + FRAME_TIMEOUT;
        loop {
            assert!(Instant::now() < deadline, "provider status timeout");
            let frame = expect_frame(&mut self.env);
            if frame.kind == EnvelopeKind::Update
                && frame.name == "environment"
                && frame.payload["part"] == "provider_records"
                && provider_has_status(&frame.payload["value"], expected_status)
            {
                return;
            }
        }
    }

    pub fn create_project(&self, workspace: &str) {
        let project = command_payload(
            self.port,
            &self.session,
            "cmd-project",
            PROJECT_CREATE,
            project_payload(PROJECT_ID, "Project", workspace),
        );
        assert_eq!(project["project"]["project_id"], PROJECT_ID);
    }

    pub fn create_thread(&self) {
        let thread = command_payload(
            self.port,
            &self.session,
            "cmd-thread",
            CREATE_THREAD,
            thread_payload(PROJECT_ID, THREAD_ID, "Thread"),
        );
        assert_eq!(thread["thread_id"], THREAD_ID);
    }

    pub fn open_thread(&self) -> ThreadClient {
        let (client, pass) = ThreadClient::open_with_pass(self.port, &self.session, THREAD_ID);
        self.process.register_secret(&pass);
        client
    }

    pub fn wait_exit_expect_zero(self) -> ProcessOutput {
        let output = self.process.wait_exit_expect_zero(WAIT_TIMEOUT);
        assert_no_internal_error(&output);
        output
    }

    pub fn stop_in_order(self) -> ProcessOutput {
        let output = self.process.stop_in_order_expect_zero(WAIT_TIMEOUT);
        assert_no_internal_error(&output);
        output
    }

    pub fn hard_kill(mut self) -> ProcessOutput {
        self.process.hard_kill();
        self.process.finish()
    }
}

pub struct ThreadClient {
    client: WebSocketClient,
    known_runs: HashSet<String>,
}

impl ThreadClient {
    pub fn open(port: u16, session: &str, thread_id: &str) -> Self {
        Self::open_with_pass(port, session, thread_id).0
    }

    pub fn open_with_pass(port: u16, session: &str, thread_id: &str) -> (Self, String) {
        let (mut client, pass) = open_socket_with_pass(port, session);
        subscribe(
            &mut client,
            "thread-sub",
            THREAD_STREAM,
            json!({"thread_id": thread_id, "stream_text": false}),
        );
        let snapshot = wait_thread_snapshot(&mut client);
        let known_runs = snapshot["runs"]
            .as_array()
            .map(|runs| {
                runs.iter()
                    .filter_map(|run| run["run_id"].as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        (Self { client, known_runs }, pass)
    }

    pub fn send_and_wait_answer(
        &mut self,
        server: &RunningServer,
        command_id: &str,
        message_id: &str,
        text: &str,
    ) -> String {
        let (run_id, status) = self.send_and_wait_run_end(server, command_id, message_id, text);
        assert_eq!(status, "completed");
        run_id
    }

    pub fn send_and_wait_run_end(
        &mut self,
        server: &RunningServer,
        command_id: &str,
        message_id: &str,
        text: &str,
    ) -> (String, String) {
        let sent = command_payload(
            server.port,
            &server.session,
            command_id,
            SEND_MESSAGE,
            send_payload(THREAD_ID, message_id, text, "automatic"),
        );
        assert!(sent["cursor"].as_i64().is_some());
        let deadline = Instant::now() + FRAME_TIMEOUT;
        loop {
            assert!(
                Instant::now() < deadline,
                "timed out waiting for the new run to end"
            );
            let frame = expect_frame(&mut self.client);
            let Some(event) = thread_update_event(&frame) else {
                continue;
            };
            if event["type"] == "run.updated"
                && let Some(status) = event["payload"]["status"].as_str()
                && is_terminal_run_status(status)
                && let Some(run_id) = event["payload"]["run_id"].as_str()
                && !self.known_runs.contains(run_id)
            {
                self.known_runs.insert(run_id.to_string());
                return (run_id.to_string(), status.to_string());
            }
        }
    }
}

pub fn thread_projection(port: u16, session: &str, thread_id: &str) -> Value {
    let mut client = open_socket(port, session);
    subscribe(
        &mut client,
        "projection-sub",
        THREAD_STREAM,
        json!({"thread_id": thread_id, "stream_text": false}),
    );
    wait_thread_snapshot(&mut client)
}

pub fn poll_thread_projection<F>(
    port: u16,
    session: &str,
    thread_id: &str,
    timeout: Duration,
    label: &str,
    mut pred: F,
) -> Value
where
    F: FnMut(&Value) -> bool,
{
    let mut client = open_socket(port, session);
    let deadline = Instant::now() + timeout;
    let mut attempt: u64 = 0;
    loop {
        let sub_id = format!("projection-poll-{attempt}");
        attempt += 1;
        subscribe(
            &mut client,
            &sub_id,
            THREAD_STREAM,
            json!({"thread_id": thread_id, "stream_text": false}),
        );
        let projection = wait_thread_snapshot_for(&mut client, &sub_id);
        client.send_envelope(
            EnvelopeKind::Unsubscribe,
            Some(&sub_id),
            THREAD_STREAM,
            json!({}),
        );
        if pred(&projection) {
            return projection;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {label}");
        std::thread::sleep(RUN_POLL);
    }
}

pub fn wait_run_running(port: u16, session: &str, thread_id: &str) -> Value {
    poll_thread_projection(
        port,
        session,
        thread_id,
        FRAME_TIMEOUT,
        "a running run",
        |projection| {
            projection["runs"]
                .as_array()
                .is_some_and(|runs| runs.iter().any(|run| run["status"] == "running"))
        },
    )
}

pub fn wait_thread_snapshot(client: &mut WebSocketClient) -> Value {
    let deadline = Instant::now() + FRAME_TIMEOUT;
    loop {
        assert!(Instant::now() < deadline, "thread snapshot timeout");
        let frame = expect_frame(client);
        if frame.kind == EnvelopeKind::Snapshot && frame.name == THREAD_STREAM {
            return frame.payload["projection"].clone();
        }
    }
}

fn wait_thread_snapshot_for(client: &mut WebSocketClient, sub_id: &str) -> Value {
    let deadline = Instant::now() + FRAME_TIMEOUT;
    loop {
        assert!(Instant::now() < deadline, "thread snapshot timeout");
        let frame = expect_frame(client);
        if frame.kind == EnvelopeKind::Snapshot
            && frame.name == THREAD_STREAM
            && frame.id.as_deref() == Some(sub_id)
        {
            return frame.payload["projection"].clone();
        }
    }
}

fn thread_update_event(frame: &Envelope) -> Option<&Value> {
    if frame.kind == EnvelopeKind::Update && frame.name == THREAD_STREAM {
        frame.payload.get("event")
    } else {
        None
    }
}

fn is_terminal_run_status(status: &str) -> bool {
    matches!(status, "completed" | "failed" | "interrupted" | "cancelled")
}

fn provider_has_status(value: &Value, expected_status: &str) -> bool {
    value
        .as_array()
        .and_then(|records| records.first())
        .is_some_and(|record| record["status"] == expected_status)
}

fn agent_payload(executable: &str, arguments: &[&str]) -> Value {
    json!({
        "enabled": true,
        "executable": executable,
        "arguments": arguments,
        "environment_variables": [],
    })
}

fn assert_no_internal_error(output: &ProcessOutput) {
    for line in output.stderr.iter().chain(output.stdout.iter()) {
        assert!(
            !line.contains("internal-error"),
            "server logged an internal error: {line}"
        );
    }
}

pub fn clear_request_log(path: &Path) {
    std::fs::remove_file(path).expect("clear request log");
}

pub fn log_lines(path: &Path) -> Vec<String> {
    std::fs::read_to_string(path)
        .map(|text| text.lines().map(str::to_owned).collect())
        .unwrap_or_default()
}

pub fn count_log_line(path: &Path, line: &str) -> usize {
    log_lines(path)
        .iter()
        .filter(|entry| *entry == line)
        .count()
}

pub fn count_log_prefix(path: &Path, prefix: &str) -> usize {
    log_lines(path)
        .iter()
        .filter(|entry| entry.starts_with(prefix))
        .count()
}
