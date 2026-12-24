#![allow(dead_code)]

use std::io::Write;
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use raktar_core::{
    ACTIVITY_ITEM_STATUS_CANCELLED, ACTIVITY_ITEM_STATUS_FAILED, ACTIVITY_ITEM_STATUS_INTERRUPTED,
    ACTIVITY_ITEM_STATUS_PENDING, ACTIVITY_ITEM_STATUS_RUNNING, ACTIVITY_ITEM_STATUS_WAITING,
    ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST, ACTIVITY_ITEM_TYPE_ERROR, ACTIVITY_ITEM_TYPE_MESSAGE,
    LOCAL_PROVIDER_ID, PERMISSION_MODE_ASK_FIRST, PERMISSION_MODE_UNRESTRICTED,
};
use raktar_wire::{CREATE_THREAD, EnvelopeKind, LOCAL_AGENT_SETTINGS_UPDATE, SEND_MESSAGE};
use serde_json::{Value, json};

use crate::common::WAIT_TIMEOUT;
use crate::common::http::envelope;
use crate::common::ws::WebSocketClient;
use crate::conversation_support::{PROJECT_ID, RunningServer, log_lines, thread_projection};
use crate::engine_support::{
    ENVIRONMENT_STREAM, HTTP_OK, command_payload, command_response, fake_agent_path, open_socket,
    send_payload, subscribe, wait_for_frame, wait_snapshot,
};

pub const THREAD_ONE: &str = "thread-1";
pub const THREAD_TWO: &str = "thread-2";
pub const THREAD_ONE_TITLE: &str = "Thread one";
pub const THREAD_TWO_TITLE: &str = "Thread two";
pub const DEFAULT_MODEL: &str = "default";
pub const DEFAULT_WORK_STYLE: &str = "normal_work";
pub const DELIVERY_AUTOMATIC: &str = "automatic";
pub const DELIVERY_QUEUE: &str = "queue";

pub const PROVIDER_READY: &str = "ready";
pub const PROVIDER_DISABLED: &str = "disabled";

pub const RUN_QUEUED: &str = "queued";
pub const RUN_RUNNING: &str = "running";
pub const RUN_COMPLETED: &str = "completed";
pub const RUN_FAILED: &str = "failed";

pub const ITEM_COMMAND: &str = "command";
pub const ITEM_FILE_READ: &str = "file_read";
pub const ITEM_MESSAGE: &str = ACTIVITY_ITEM_TYPE_MESSAGE;
pub const ITEM_PLAN: &str = "plan";
pub const ITEM_ERROR: &str = ACTIVITY_ITEM_TYPE_ERROR;
pub const ITEM_APPROVAL_REQUEST: &str = ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST;

pub const STATUS_PENDING: &str = ACTIVITY_ITEM_STATUS_PENDING;
pub const STATUS_RUNNING: &str = ACTIVITY_ITEM_STATUS_RUNNING;
pub const STATUS_WAITING: &str = ACTIVITY_ITEM_STATUS_WAITING;
pub const STATUS_FAILED: &str = ACTIVITY_ITEM_STATUS_FAILED;
pub const STATUS_CANCELLED: &str = ACTIVITY_ITEM_STATUS_CANCELLED;
pub const STATUS_INTERRUPTED: &str = ACTIVITY_ITEM_STATUS_INTERRUPTED;

pub const MODE_UNRESTRICTED: &str = PERMISSION_MODE_UNRESTRICTED;
pub const MODE_ASK_FIRST: &str = PERMISSION_MODE_ASK_FIRST;

pub const OPEN_TOOL_OUTPUT_MARKER: &str = "partial output";
pub const PENDING_TOOL_TITLE_MARKER: &str = "Pending tool call";
pub const MESSAGE_TEXT_MARKER: &str = "Growing text.";
pub const PENDING_PLAN_MARKER: &str = "Pending plan step";
pub const TAG_SETTINGS_CHANGED: &str = "provider-settings-changed";

pub const MODEL_PAIR_ARG: &str = "a=Alpha,b=Beta";
pub const MODEL_B: &str = "b";
pub const REQ_SET_CONFIG: &str = "session/set_config_option";
pub const REQ_SESSION_LOAD: &str = "session/load";
pub const REQ_SESSION_PROMPT: &str = "session/prompt";

pub const COUNT_ZERO: usize = 0;
pub const COUNT_ONE: usize = 1;
pub const COUNT_TWO: usize = 2;
pub const COUNT_THREE: usize = 3;
pub const COUNT_FOUR: usize = 4;

pub const POLL_INTERVAL: Duration = Duration::from_millis(20);
const ENV_SUB_ID: &str = "settings-env-sub";
const PROVIDER_RECORDS_PART: &str = "provider_records";
const COPY_NAME_WINDOWS: &str = "fake-agent-copy.exe";
const COPY_NAME_UNIX: &str = "fake-agent-copy";

pub struct AgentSettingsSpec<'a> {
    pub enabled: bool,
    pub display_name: Option<&'a str>,
    pub executable: &'a Path,
    pub arguments: &'a [String],
    pub environment_variables: Vec<Value>,
}

impl<'a> AgentSettingsSpec<'a> {
    pub fn enabled(executable: &'a Path, arguments: &'a [String]) -> Self {
        Self {
            enabled: true,
            display_name: None,
            executable,
            arguments,
            environment_variables: Vec::new(),
        }
    }

    pub fn with_display_name(mut self, display_name: &'a str) -> Self {
        self.display_name = Some(display_name);
        self
    }

    pub fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn with_env(mut self, environment_variables: Vec<Value>) -> Self {
        self.environment_variables = environment_variables;
        self
    }

    pub fn to_payload(&self) -> Value {
        let mut payload = json!({
            "enabled": self.enabled,
            "executable": self.executable.to_string_lossy(),
            "arguments": self.arguments,
            "environment_variables": self.environment_variables,
        });
        if let Some(name) = self.display_name {
            payload["display_name"] = Value::String(name.to_string());
        }
        payload
    }
}

pub fn env_var(name: &str, value: &str, sensitive: bool, redacted: bool) -> Value {
    json!({
        "name": name,
        "value": value,
        "sensitive": sensitive,
        "redacted": redacted,
    })
}

pub fn path_text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

pub fn args_vec(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| (*item).to_string()).collect()
}

pub fn copy_fake_agent(dir: &Path) -> PathBuf {
    let name = if cfg!(windows) {
        COPY_NAME_WINDOWS
    } else {
        COPY_NAME_UNIX
    };
    let target = dir.join(name);
    std::fs::copy(fake_agent_path(), &target).expect("copy fake agent binary");
    target
}

pub fn save_settings_wait_status(
    server: &RunningServer,
    command_id: &str,
    spec: &AgentSettingsSpec<'_>,
    expected_status: &str,
) {
    let mut env_ws = open_socket(server.port, &server.session);
    subscribe(&mut env_ws, ENV_SUB_ID, ENVIRONMENT_STREAM, json!({}));
    wait_snapshot(&mut env_ws, ENV_SUB_ID);
    let response = command_response(
        server.port,
        &server.session,
        command_id,
        LOCAL_AGENT_SETTINGS_UPDATE,
        spec.to_payload(),
    );
    assert_eq!(
        response.status,
        HTTP_OK,
        "settings save failed: {}",
        String::from_utf8_lossy(&response.body)
    );
    wait_provider_status(&mut env_ws, expected_status);
}

fn wait_provider_status(client: &mut WebSocketClient, expected_status: &str) {
    let label = format!("provider status {expected_status}");
    wait_for_frame(client, &label, |frame| {
        frame.kind == EnvelopeKind::Update
            && frame.name == ENVIRONMENT_STREAM
            && frame.payload["part"] == PROVIDER_RECORDS_PART
            && frame.payload["value"][0]["status"] == expected_status
    });
}

pub fn create_thread(
    server: &RunningServer,
    command_id: &str,
    thread_id: &str,
    title: &str,
    model: &str,
    permission_mode: &str,
) {
    let payload = json!({
        "thread_id": thread_id,
        "project_id": PROJECT_ID,
        "title": title,
        "provider_id": LOCAL_PROVIDER_ID,
        "model": model,
        "permission_mode": permission_mode,
        "work_style": DEFAULT_WORK_STYLE,
    });
    let reply = command_payload(
        server.port,
        &server.session,
        command_id,
        CREATE_THREAD,
        payload,
    );
    assert_eq!(reply["thread_id"], thread_id);
}

pub fn send_message(
    server: &RunningServer,
    command_id: &str,
    thread_id: &str,
    message_id: &str,
    text: &str,
    delivery: &str,
) {
    let reply = command_payload(
        server.port,
        &server.session,
        command_id,
        SEND_MESSAGE,
        send_payload(thread_id, message_id, text, delivery),
    );
    assert!(reply["cursor"].as_i64().is_some());
}

pub fn wait_projection<F>(
    server: &RunningServer,
    thread_id: &str,
    label: &str,
    mut pred: F,
) -> Value
where
    F: FnMut(&Value) -> bool,
{
    let deadline = Instant::now() + WAIT_TIMEOUT;
    loop {
        let projection = thread_projection(server.port, &server.session, thread_id);
        if pred(&projection) {
            return projection;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {label}");
        std::thread::sleep(POLL_INTERVAL);
    }
}

pub fn run_with_status<'a>(projection: &'a Value, status: &str) -> Option<&'a Value> {
    projection["runs"]
        .as_array()?
        .iter()
        .find(|run| run["status"] == status)
}

pub fn run_by_id<'a>(projection: &'a Value, run_id: &str) -> Option<&'a Value> {
    projection["runs"]
        .as_array()?
        .iter()
        .find(|run| run["run_id"] == run_id)
}

pub fn wait_run_id_with_status(server: &RunningServer, thread_id: &str, status: &str) -> String {
    let label = format!("{thread_id} run status {status}");
    let projection = wait_projection(server, thread_id, &label, |proj| {
        run_with_status(proj, status).is_some()
    });
    run_with_status(&projection, status)
        .and_then(|run| run["run_id"].as_str())
        .expect("run id")
        .to_string()
}

pub fn wait_run_status_for_id(
    server: &RunningServer,
    thread_id: &str,
    run_id: &str,
    expected_status: &str,
) -> Value {
    let label = format!("{thread_id} run {run_id} status {expected_status}");
    wait_projection(server, thread_id, &label, |proj| {
        run_by_id(proj, run_id).is_some_and(|run| run["status"] == expected_status)
    })
}

pub fn wait_path_exists(path: &Path, label: &str) {
    let deadline = Instant::now() + WAIT_TIMEOUT;
    loop {
        if path.is_file() {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {label}");
        std::thread::sleep(POLL_INTERVAL);
    }
}

pub fn read_pid_log(path: &Path) -> Vec<u32> {
    log_lines(path)
        .into_iter()
        .map(|line| line.trim().parse::<u32>().expect("pid line"))
        .collect()
}

pub fn wait_pid_log_len(path: &Path, expected_len: usize) -> Vec<u32> {
    let deadline = Instant::now() + WAIT_TIMEOUT;
    loop {
        let pids = read_pid_log(path);
        if pids.len() >= expected_len {
            return pids;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {expected_len} pid lines, got {}",
            pids.len()
        );
        std::thread::sleep(POLL_INTERVAL);
    }
}

pub fn has_item_for_run(projection: &Value, run_id: &str, item_type: &str, status: &str) -> bool {
    projection["items"].as_array().is_some_and(|items| {
        items.iter().any(|item| {
            item["run_id"] == run_id && item["type"] == item_type && item["status"] == status
        })
    })
}

pub fn has_any_item_of_type(projection: &Value, item_type: &str) -> bool {
    projection["items"]
        .as_array()
        .is_some_and(|items| items.iter().any(|item| item["type"] == item_type))
}

pub fn find_item_id(
    projection: &Value,
    item_type: &str,
    status: &str,
    body_field: &str,
    marker: &str,
) -> Option<String> {
    projection["items"].as_array()?.iter().find_map(|item| {
        let matches = item["type"] == item_type
            && item["status"] == status
            && item["body"][body_field]
                .as_str()
                .is_some_and(|text| text.contains(marker));
        if matches {
            item["item_id"].as_str().map(str::to_string)
        } else {
            None
        }
    })
}

pub fn item_status(projection: &Value, item_id: &str) -> Option<String> {
    find_item(projection, item_id).and_then(|item| item["status"].as_str().map(str::to_string))
}

pub fn find_item<'a>(projection: &'a Value, item_id: &str) -> Option<&'a Value> {
    projection["items"]
        .as_array()?
        .iter()
        .find(|item| item["item_id"] == item_id)
}

pub fn has_error_tag_for_run(projection: &Value, run_id: &str, tag: &str) -> bool {
    projection["items"].as_array().is_some_and(|items| {
        items.iter().any(|item| {
            item["run_id"] == run_id
                && item["type"] == ITEM_ERROR
                && item["status"] == STATUS_FAILED
                && item["body"]["tag"] == tag
        })
    })
}

pub fn post_command_no_read(
    port: u16,
    session: &str,
    command_id: &str,
    name: &str,
    payload: Value,
) -> TcpStream {
    let body = envelope("command", Some(command_id), name, payload);
    let head = format!(
        "POST /v1/commands HTTP/1.1\r\n\
         Host: 127.0.0.1:{port}\r\n\
         Connection: close\r\n\
         Content-Type: application/json\r\n\
         Authorization: Bearer {session}\r\n\
         Content-Length: {}\r\n\r\n",
        body.len()
    );
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect to server");
    stream
        .set_write_timeout(Some(WAIT_TIMEOUT))
        .expect("write timeout");
    stream.write_all(head.as_bytes()).expect("write head");
    stream.write_all(&body).expect("write body");
    stream.flush().expect("flush request");
    stream
}

pub fn add_thread(server: &RunningServer, id: &str, title: &str, model: &str, mode: &str) {
    create_thread(server, &format!("cmd-{id}"), id, title, model, mode);
}

pub fn add_open_thread(server: &RunningServer, id: &str, title: &str) {
    add_thread(server, id, title, DEFAULT_MODEL, MODE_UNRESTRICTED);
}

pub fn send_text(server: &RunningServer, thread_id: &str, msg_id: &str, text: &str, deliv: &str) {
    let cmd = format!("cmd-{thread_id}-{msg_id}");
    send_message(server, &cmd, thread_id, msg_id, text, deliv);
}

pub fn pending_request_count(projection: &Value) -> usize {
    projection["pending_requests"]
        .as_array()
        .map_or(0, Vec::len)
}

pub fn write_gate(path: &Path) {
    std::fs::write(path, b"open").expect("write gate file");
}

pub fn remove_gate(path: &Path) {
    std::fs::remove_file(path).expect("remove gate file");
}

pub fn end_turn_args(pid_log: &Path, req_log: &Path) -> Vec<String> {
    args_vec(&[
        "--load-session",
        "--turn-script",
        "end-turn",
        "--prompt-pid-log",
        &path_text(pid_log),
        "--request-log",
        &path_text(req_log),
    ])
}

pub fn wait_completed_count(server: &RunningServer, thread_id: &str, expected: usize) {
    let label = format!("{thread_id} completed run count {expected}");
    wait_projection(server, thread_id, &label, |proj| {
        proj["runs"].as_array().is_some_and(|runs| {
            runs.iter()
                .filter(|run| run["status"] == RUN_COMPLETED)
                .count()
                == expected
        })
    });
}

pub fn active_run_id(projection: &Value) -> String {
    projection["runs"]
        .as_array()
        .expect("runs")
        .iter()
        .find(|run| run["status"] == RUN_RUNNING)
        .and_then(|run| run["run_id"].as_str())
        .expect("active run id")
        .to_string()
}

pub fn find_item_id_by_type_and_status(
    projection: &Value,
    item_type: &str,
    status: &str,
) -> String {
    projection["items"]
        .as_array()
        .expect("items")
        .iter()
        .find(|item| item["type"] == item_type && item["status"] == status)
        .and_then(|item| item["item_id"].as_str())
        .expect("item id")
        .to_string()
}

pub fn save_enabled_args(server: &RunningServer, command_id: &str, fake: &Path, args: &[String]) {
    save_settings_wait_status(
        server,
        command_id,
        &AgentSettingsSpec::enabled(fake, args),
        PROVIDER_READY,
    );
}

pub fn assert_failed_with_error(projection: &Value, run_id: &str) {
    assert!(has_item_for_run(
        projection,
        run_id,
        ITEM_ERROR,
        STATUS_FAILED
    ));
}
