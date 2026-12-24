//! Standalone ACP stdio agent that sends two concurrent permission requests on prompt one.

use std::collections::BTreeSet;
use std::env;
use std::fs::OpenOptions;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde_json::{Value, json};

const JSONRPC_VERSION: &str = "2.0";
const PROTOCOL_VERSION: u64 = 1;
const AGENT_NAME: &str = "two-approval-agent";
const AGENT_VERSION: &str = "0.1.0";
const SESSION_ID: &str = "two-approval-session";
const FIRST_TOOL_ID: &str = "tool-1";
const SECOND_TOOL_ID: &str = "tool-2";
const FIRST_TOOL_TITLE: &str = "Run first command";
const SECOND_TOOL_TITLE: &str = "Run second command";
const FIRST_TOOL_COMMAND: &str = "echo first";
const SECOND_TOOL_COMMAND: &str = "echo second";
const FIRST_REQUEST_ID: u64 = 1001;
const SECOND_REQUEST_ID: u64 = 1002;
const ALLOW_OPTION_ID: &str = "allow-once";
const ALLOW_OPTION_NAME: &str = "Allow once";
const REJECT_OPTION_ID: &str = "reject-once";
const REJECT_OPTION_NAME: &str = "Reject once";
const FIRST_TURN_DONE_TEXT: &str = "First turn ended.";
const LATER_TURN_DONE_TEXT: &str = "Handled new direction.";
const METHOD_NOT_FOUND_CODE: i64 = -32601;
const LOG_FLAG: &str = "--log";
const LOG_PREFIX: &str = "--log=";

struct AgentState {
    log_path: Option<PathBuf>,
    prompt_count: u64,
    pending_prompt_id: Option<Value>,
    waiting_requests: BTreeSet<u64>,
    cancelled: bool,
}

impl AgentState {
    fn new(log_path: Option<PathBuf>) -> Self {
        Self {
            log_path,
            prompt_count: 0,
            pending_prompt_id: None,
            waiting_requests: BTreeSet::new(),
            cancelled: false,
        }
    }

    fn log_line(&self, line: &str) -> io::Result<()> {
        let Some(path) = self.log_path.as_deref() else {
            return Ok(());
        };
        append_log_line(path, line)
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let _ = writeln!(io::stderr(), "two-approval-agent failed: {error}");
            ExitCode::from(1)
        }
    }
}

fn run() -> io::Result<()> {
    let mut state = AgentState::new(parse_log_path());
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut reader = stdin.lock();
    let mut writer = stdout.lock();
    let mut line = String::new();
    loop {
        line.clear();
        let read = reader.read_line(&mut line)?;
        if read == 0 {
            return Ok(());
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(message) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        handle_message(&mut state, &message, &mut writer)?;
    }
}

fn parse_log_path() -> Option<PathBuf> {
    let mut args = env::args_os().skip(1);
    while let Some(arg) = args.next() {
        let text = arg.to_string_lossy();
        if text == LOG_FLAG {
            return args.next().map(PathBuf::from);
        }
        if let Some(value) = text.strip_prefix(LOG_PREFIX) {
            return Some(PathBuf::from(value));
        }
    }
    None
}

fn append_log_line(path: &Path, line: &str) -> io::Result<()> {
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    writeln!(file, "{line}")?;
    file.flush()
}

fn send_json(writer: &mut impl Write, message: &Value) -> io::Result<()> {
    let encoded = serde_json::to_string(message).map_err(io::Error::other)?;
    writeln!(writer, "{encoded}")?;
    writer.flush()
}

fn handle_message(
    state: &mut AgentState,
    message: &Value,
    writer: &mut impl Write,
) -> io::Result<()> {
    if let Some(method) = message.get("method").and_then(Value::as_str) {
        let id = message.get("id").cloned();
        let params = message.get("params");
        return handle_call(state, method, id, params, writer);
    }
    handle_response(state, message, writer)
}

fn handle_call(
    state: &mut AgentState,
    method: &str,
    id: Option<Value>,
    params: Option<&Value>,
    writer: &mut impl Write,
) -> io::Result<()> {
    match method {
        "initialize" => send_initialize_reply(id, writer),
        "session/new" => send_new_session_reply(id, writer),
        "session/set_config_option" => send_config_option_reply(id, writer),
        "session/set_mode" => send_empty_reply(id, writer),
        "session/cancel" => handle_cancel(state, writer),
        "session/prompt" => handle_prompt(state, id, params, writer),
        _ => send_method_not_found(id, writer),
    }
}

fn send_initialize_reply(id: Option<Value>, writer: &mut impl Write) -> io::Result<()> {
    let Some(id) = id else {
        return Ok(());
    };
    send_json(
        writer,
        &json!({
            "jsonrpc": JSONRPC_VERSION,
            "id": id,
            "result": {
                "protocolVersion": PROTOCOL_VERSION,
                "agentCapabilities": {
                    "loadSession": false,
                    "sessionCapabilities": {}
                },
                "authMethods": [],
                "agentInfo": {
                    "name": AGENT_NAME,
                    "version": AGENT_VERSION
                }
            }
        }),
    )
}

fn send_new_session_reply(id: Option<Value>, writer: &mut impl Write) -> io::Result<()> {
    let Some(id) = id else {
        return Ok(());
    };
    send_json(
        writer,
        &json!({
            "jsonrpc": JSONRPC_VERSION,
            "id": id,
            "result": {
                "sessionId": SESSION_ID
            }
        }),
    )
}

fn send_config_option_reply(id: Option<Value>, writer: &mut impl Write) -> io::Result<()> {
    let Some(id) = id else {
        return Ok(());
    };
    send_json(
        writer,
        &json!({
            "jsonrpc": JSONRPC_VERSION,
            "id": id,
            "result": {
                "configOptions": []
            }
        }),
    )
}

fn send_empty_reply(id: Option<Value>, writer: &mut impl Write) -> io::Result<()> {
    let Some(id) = id else {
        return Ok(());
    };
    send_json(
        writer,
        &json!({
            "jsonrpc": JSONRPC_VERSION,
            "id": id,
            "result": {}
        }),
    )
}

fn send_method_not_found(id: Option<Value>, writer: &mut impl Write) -> io::Result<()> {
    let Some(id) = id else {
        return Ok(());
    };
    send_json(
        writer,
        &json!({
            "jsonrpc": JSONRPC_VERSION,
            "id": id,
            "error": {
                "code": METHOD_NOT_FOUND_CODE,
                "message": "method not found"
            }
        }),
    )
}

fn handle_cancel(state: &mut AgentState, writer: &mut impl Write) -> io::Result<()> {
    state.cancelled = true;
    state.waiting_requests.clear();
    let Some(prompt_id) = state.pending_prompt_id.take() else {
        return Ok(());
    };
    send_prompt_reply(writer, prompt_id, "cancelled")
}

fn handle_prompt(
    state: &mut AgentState,
    id: Option<Value>,
    params: Option<&Value>,
    writer: &mut impl Write,
) -> io::Result<()> {
    let text = extract_prompt_text(params);
    state.log_line(&format!("prompt:{text}"))?;
    state.prompt_count = state.prompt_count.saturating_add(1);
    let Some(prompt_id) = id else {
        return Ok(());
    };
    if state.prompt_count == 1 {
        return start_first_prompt(state, prompt_id, writer);
    }
    send_agent_message(writer, LATER_TURN_DONE_TEXT)?;
    send_prompt_reply(writer, prompt_id, "end_turn")
}

fn start_first_prompt(
    state: &mut AgentState,
    prompt_id: Value,
    writer: &mut impl Write,
) -> io::Result<()> {
    state.cancelled = false;
    state.pending_prompt_id = Some(prompt_id);
    state.waiting_requests.clear();
    state.waiting_requests.insert(FIRST_REQUEST_ID);
    state.waiting_requests.insert(SECOND_REQUEST_ID);
    send_tool_call(writer, FIRST_TOOL_ID, FIRST_TOOL_TITLE, FIRST_TOOL_COMMAND)?;
    send_tool_call(
        writer,
        SECOND_TOOL_ID,
        SECOND_TOOL_TITLE,
        SECOND_TOOL_COMMAND,
    )?;
    send_permission_request(
        writer,
        FIRST_REQUEST_ID,
        FIRST_TOOL_ID,
        FIRST_TOOL_TITLE,
        FIRST_TOOL_COMMAND,
    )?;
    send_permission_request(
        writer,
        SECOND_REQUEST_ID,
        SECOND_TOOL_ID,
        SECOND_TOOL_TITLE,
        SECOND_TOOL_COMMAND,
    )
}

fn handle_response(
    state: &mut AgentState,
    message: &Value,
    writer: &mut impl Write,
) -> io::Result<()> {
    let Some(id) = message.get("id").and_then(Value::as_u64) else {
        return Ok(());
    };
    if id != FIRST_REQUEST_ID && id != SECOND_REQUEST_ID {
        return Ok(());
    }
    let choice = extract_permission_choice(message);
    state.log_line(&format!("answer:{id}:{choice}"))?;
    state.waiting_requests.remove(&id);
    if state.cancelled || !state.waiting_requests.is_empty() {
        return Ok(());
    }
    let Some(prompt_id) = state.pending_prompt_id.take() else {
        return Ok(());
    };
    send_agent_message(writer, FIRST_TURN_DONE_TEXT)?;
    send_prompt_reply(writer, prompt_id, "end_turn")
}

fn extract_prompt_text(params: Option<&Value>) -> String {
    let Some(blocks) = params
        .and_then(|value| value.get("prompt"))
        .and_then(Value::as_array)
    else {
        return String::new();
    };
    let mut text = String::new();
    for block in blocks {
        if block.get("type").and_then(Value::as_str) != Some("text") {
            continue;
        }
        if let Some(chunk) = block.get("text").and_then(Value::as_str) {
            text.push_str(chunk);
        }
    }
    text
}

fn extract_permission_choice(message: &Value) -> &str {
    let Some(outcome) = message.get("result").and_then(|value| value.get("outcome")) else {
        return "unknown";
    };
    if let Some(option_id) = outcome.get("optionId").and_then(Value::as_str) {
        return option_id;
    }
    if outcome.get("outcome").and_then(Value::as_str) == Some("cancelled") {
        return "cancelled";
    }
    "unknown"
}

fn tool_call_payload(tool_id: &str, title: &str, command: &str) -> Value {
    json!({
        "toolCallId": tool_id,
        "title": title,
        "kind": "execute",
        "status": "pending",
        "rawInput": {
            "command": command
        }
    })
}

fn send_tool_call(
    writer: &mut impl Write,
    tool_id: &str,
    title: &str,
    command: &str,
) -> io::Result<()> {
    let mut update = tool_call_payload(tool_id, title, command);
    if let Some(object) = update.as_object_mut() {
        object.insert("sessionUpdate".to_string(), Value::from("tool_call"));
    }
    send_json(
        writer,
        &json!({
            "jsonrpc": JSONRPC_VERSION,
            "method": "session/update",
            "params": {
                "sessionId": SESSION_ID,
                "update": update
            }
        }),
    )
}

fn send_permission_request(
    writer: &mut impl Write,
    request_id: u64,
    tool_id: &str,
    title: &str,
    command: &str,
) -> io::Result<()> {
    send_json(
        writer,
        &json!({
            "jsonrpc": JSONRPC_VERSION,
            "id": request_id,
            "method": "session/request_permission",
            "params": {
                "sessionId": SESSION_ID,
                "toolCall": tool_call_payload(tool_id, title, command),
                "options": [
                    {
                        "optionId": ALLOW_OPTION_ID,
                        "name": ALLOW_OPTION_NAME,
                        "kind": "allow_once"
                    },
                    {
                        "optionId": REJECT_OPTION_ID,
                        "name": REJECT_OPTION_NAME,
                        "kind": "reject_once"
                    }
                ]
            }
        }),
    )
}

fn send_agent_message(writer: &mut impl Write, text: &str) -> io::Result<()> {
    send_json(
        writer,
        &json!({
            "jsonrpc": JSONRPC_VERSION,
            "method": "session/update",
            "params": {
                "sessionId": SESSION_ID,
                "update": {
                    "sessionUpdate": "agent_message_chunk",
                    "content": {
                        "type": "text",
                        "text": text
                    }
                }
            }
        }),
    )
}

fn send_prompt_reply(
    writer: &mut impl Write,
    prompt_id: Value,
    stop_reason: &str,
) -> io::Result<()> {
    send_json(
        writer,
        &json!({
            "jsonrpc": JSONRPC_VERSION,
            "id": prompt_id,
            "result": {
                "stopReason": stop_reason
            }
        }),
    )
}
