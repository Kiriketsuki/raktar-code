//! Standalone ACP stdio agent for steer cut-work fold tests.

use std::env;
use std::fs::OpenOptions;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

const JSONRPC_VERSION: &str = "2.0";
const PROTOCOL_VERSION: u64 = 1;
const AGENT_NAME: &str = "steer-fold-agent";
const AGENT_VERSION: &str = "0.1.0";
const SESSION_ID: &str = "steer-fold-session";
const FIRST_TOOL_ID: &str = "cmd-1";
const FIRST_TOOL_TITLE: &str = "Run first command";
const FIRST_TOOL_COMMAND: &str = "echo first";
const FIRST_TOOL_OUTPUT: &str = "first done";
const SECOND_TOOL_ID: &str = "cmd-2";
const SECOND_TOOL_TITLE: &str = "Run second command";
const SECOND_TOOL_COMMAND: &str = "echo second";
const THIRD_TOOL_ID: &str = "cmd-3";
const THIRD_TOOL_TITLE: &str = "Run third command";
const THIRD_TOOL_COMMAND: &str = "echo third";
const THIRD_TOOL_OUTPUT: &str = "third done";
const SECOND_TURN_TEXT: &str = "Steer finished.";
const METHOD_NOT_FOUND_CODE: i64 = -32601;
const FINISH_POLL_STEP: Duration = Duration::from_millis(10);
const FINISH_WAIT_LIMIT: Duration = Duration::from_secs(60);
const LOG_FLAG: &str = "--log";
const LOG_PREFIX: &str = "--log=";
const FINISH_FLAG: &str = "--finish-file";
const FINISH_PREFIX: &str = "--finish-file=";

struct AgentOptions {
    log_path: Option<PathBuf>,
    finish_path: Option<PathBuf>,
}

struct AgentState {
    options: AgentOptions,
    prompt_count: u64,
    pending_prompt_id: Option<Value>,
}

impl AgentState {
    fn new(options: AgentOptions) -> Self {
        Self {
            options,
            prompt_count: 0,
            pending_prompt_id: None,
        }
    }

    fn log_line(&self, line: &str) -> io::Result<()> {
        let Some(path) = self.options.log_path.as_deref() else {
            return Ok(());
        };
        append_log_line(path, line)
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let _ = writeln!(io::stderr(), "{AGENT_NAME} failed: {error}");
            ExitCode::from(1)
        }
    }
}

fn run() -> io::Result<()> {
    let options = parse_options(env::args_os().skip(1))?;
    let mut state = AgentState::new(options);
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

fn parse_options(mut args: impl Iterator<Item = std::ffi::OsString>) -> io::Result<AgentOptions> {
    let mut log_path = None;
    let mut finish_path = None;
    while let Some(arg) = args.next() {
        let text = arg.to_string_lossy();
        if text == LOG_FLAG {
            log_path = Some(next_path(&mut args, LOG_FLAG)?);
        } else if let Some(value) = text.strip_prefix(LOG_PREFIX) {
            log_path = Some(PathBuf::from(value));
        } else if text == FINISH_FLAG {
            finish_path = Some(next_path(&mut args, FINISH_FLAG)?);
        } else if let Some(value) = text.strip_prefix(FINISH_PREFIX) {
            finish_path = Some(PathBuf::from(value));
        }
    }
    Ok(AgentOptions {
        log_path,
        finish_path,
    })
}

fn next_path(
    args: &mut impl Iterator<Item = std::ffi::OsString>,
    flag: &str,
) -> io::Result<PathBuf> {
    args.next()
        .map(PathBuf::from)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, format!("missing {flag} value")))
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
    let Some(method) = message.get("method").and_then(Value::as_str) else {
        return Ok(());
    };
    let id = message.get("id").cloned();
    let params = message.get("params");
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
    state.log_line("cancel")?;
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
    finish_second_prompt(state, prompt_id, writer)
}

fn start_first_prompt(
    state: &mut AgentState,
    prompt_id: Value,
    writer: &mut impl Write,
) -> io::Result<()> {
    state.pending_prompt_id = Some(prompt_id);
    send_tool_call(writer, FIRST_TOOL_ID, FIRST_TOOL_TITLE, FIRST_TOOL_COMMAND)?;
    send_tool_complete(writer, FIRST_TOOL_ID, FIRST_TOOL_OUTPUT)?;
    send_tool_call(
        writer,
        SECOND_TOOL_ID,
        SECOND_TOOL_TITLE,
        SECOND_TOOL_COMMAND,
    )
}

fn finish_second_prompt(
    state: &AgentState,
    prompt_id: Value,
    writer: &mut impl Write,
) -> io::Result<()> {
    if let Some(path) = state.options.finish_path.as_deref() {
        wait_for_finish_file(path);
    }
    send_tool_call(writer, THIRD_TOOL_ID, THIRD_TOOL_TITLE, THIRD_TOOL_COMMAND)?;
    send_tool_complete(writer, THIRD_TOOL_ID, THIRD_TOOL_OUTPUT)?;
    send_agent_message(writer, SECOND_TURN_TEXT)?;
    send_prompt_reply(writer, prompt_id, "end_turn")
}

// Prompt two does not need cancel handling, so polling inline is safe.
fn wait_for_finish_file(path: &Path) {
    let deadline = Instant::now() + FINISH_WAIT_LIMIT;
    while !path.is_file() && Instant::now() < deadline {
        thread::sleep(FINISH_POLL_STEP);
    }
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

fn send_tool_call(
    writer: &mut impl Write,
    tool_id: &str,
    title: &str,
    command: &str,
) -> io::Result<()> {
    send_json(
        writer,
        &json!({
            "jsonrpc": JSONRPC_VERSION,
            "method": "session/update",
            "params": {
                "sessionId": SESSION_ID,
                "update": {
                    "sessionUpdate": "tool_call",
                    "toolCallId": tool_id,
                    "title": title,
                    "kind": "execute",
                    "status": "in_progress",
                    "rawInput": {
                        "command": command
                    }
                }
            }
        }),
    )
}

fn send_tool_complete(writer: &mut impl Write, tool_id: &str, output: &str) -> io::Result<()> {
    send_json(
        writer,
        &json!({
            "jsonrpc": JSONRPC_VERSION,
            "method": "session/update",
            "params": {
                "sessionId": SESSION_ID,
                "update": {
                    "sessionUpdate": "tool_call_update",
                    "toolCallId": tool_id,
                    "status": "completed",
                    "content": [
                        {
                            "type": "content",
                            "content": {
                                "type": "text",
                                "text": output
                            }
                        }
                    ]
                }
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
