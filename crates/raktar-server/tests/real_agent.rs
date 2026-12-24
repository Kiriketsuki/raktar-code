mod common;
mod engine_support;
mod real_agent_support;

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use raktar_core::{PERMISSION_MODE_ACCEPT_EDITS, PERMISSION_MODE_ASK_FIRST};
use real_agent_support::{
    MODEL_THREAD_ID, RealAgentConfig, RealServer, TranscriptLog, read_conversation_record,
    thread_projection, thread_projection_for,
};
use serde_json::{Value, json};

const SIMPLE_PROMPT: &str =
    "Reply with the exact word READY_OK and do not run any tool or command.";
const ALLOW_COMMAND_PROMPT: &str =
    "Run one shell command that prints ALLOW_OK to stdout, then reply with ALLOW_OK.";
const REJECT_COMMAND_PROMPT: &str = "Run one shell command that prints REJECT_PROBE to stdout. If rejected, reply with COMMAND_REJECTED and stop.";
const LONG_RUN_PROMPT: &str = "Write a numbered list from 1 to 120 where each line has one full sentence about that number. Do not run any tool.";
const AFTER_STOP_PROMPT: &str =
    "Reply with the exact word AFTER_STOP_OK and do not run any tool or command.";
const AFTER_RESTART_PROMPT: &str = "What exact word with underscore did I ask you to reply with in the message right before this one? Reply with that word and RESTART_OK, and do not run any tool.";
const MODEL_CHOICE_PROMPT: &str =
    "Reply with the exact word MODEL_OK and do not run any tool or command.";
const ACP_WIRE_TIMEOUT: Duration = Duration::from_secs(60);
const ACP_INIT_ID: u64 = 1;
const ACP_NEW_SESSION_ID: u64 = 2;
const ACP_SET_MODEL_ID: u64 = 3;
const ACP_PROMPT_ID: u64 = 4;
const ACP_CLOSE_ID: u64 = 5;

#[test]
#[ignore = "runs only by hand against the real agent"]
fn real_agent_first_slice_walkthrough() {
    let config = RealAgentConfig::from_env().unwrap_or_else(|message| panic!("{message}"));
    config.prepare_folders();
    let log = TranscriptLog::open(config.log_file.clone());
    let mut server = RealServer::start(&config.data_dir);
    server.configure_agent("cmd-real-agent-1", &config.program, &config.arguments);
    let record = server.wait_provider_record(&log, false);
    check_ready_record(&record, &log);
    server.create_project(&config.work_dir);
    server.create_ask_first_thread();
    check_permission_modes(&server, &record, &log);
    let mut thread = server.open_thread(&log);
    run_simple_message_step(&server, &mut thread, &log);
    run_approval_steps(&server, &mut thread, &log);
    run_stop_and_second_message_step(&server, &mut thread, &log);
    let before_restart = read_conversation_record(&config.data_dir);
    log.record("conversation_before_restart", json!(before_restart));
    let (exit_code, _) = server.stop_in_order(&log);
    log.note(
        "server_stop_before_restart",
        "observed",
        &format!("exit_code={exit_code:?}"),
    );
    run_restart_step(&config, &log, before_restart.as_deref());
}

fn check_ready_record(record: &Value, log: &TranscriptLog) {
    let status = record["status"].as_str().unwrap_or("unknown");
    let sign_in = record["sign_in_status"].as_str().unwrap_or("unknown");
    let version = record["version"].as_str().unwrap_or("none");
    let models = record["models"].clone();
    log.note(
        "greeting_and_models",
        status,
        &format!("sign_in={sign_in}, version={version}, models={models}"),
    );
    assert!(
        sign_in != "required",
        "the real agent requires sign-in: {record}"
    );
    assert_eq!(
        status, "ready",
        "the real agent did not become ready: {record}"
    );
}

fn check_permission_modes(server: &RealServer, record: &Value, log: &TranscriptLog) {
    let offered = &record["permission_modes"];
    server.set_permission_mode("cmd-mode-accept-edits", PERMISSION_MODE_ACCEPT_EDITS);
    let after_accept = thread_projection(server, log);
    assert_eq!(
        after_accept["thread"]["permission_mode"],
        PERMISSION_MODE_ACCEPT_EDITS
    );
    server.set_permission_mode("cmd-mode-ask-first", PERMISSION_MODE_ASK_FIRST);
    let after_ask = thread_projection(server, log);
    assert_eq!(
        after_ask["thread"]["permission_mode"],
        PERMISSION_MODE_ASK_FIRST
    );
    log.note("permission_modes", "works", &format!("offered={offered}"));
}

fn run_simple_message_step(
    server: &RealServer,
    thread: &mut real_agent_support::ThreadSession,
    log: &TranscriptLog,
) {
    let obs = thread.send_and_observe(
        server,
        "cmd-send-simple",
        "msg-simple",
        SIMPLE_PROMPT,
        Some("decline"),
        log,
    );
    let detail = format!(
        "status={}, texts={:?}, errors={:?}",
        obs.status, obs.agent_texts, obs.error_items
    );
    log.note("simple_message", &obs.status, &detail);
}

fn run_approval_steps(
    server: &RealServer,
    thread: &mut real_agent_support::ThreadSession,
    log: &TranscriptLog,
) {
    let allow = thread.send_and_observe(
        server,
        "cmd-send-allow",
        "msg-allow",
        ALLOW_COMMAND_PROMPT,
        Some("approve"),
        log,
    );
    log.note(
        "approval_allow",
        &allow.status,
        &format!(
            "requests={}, texts={:?}, errors={:?}",
            allow.approval_requests.len(),
            allow.agent_texts,
            allow.error_items
        ),
    );
    let reject = thread.send_and_observe(
        server,
        "cmd-send-reject",
        "msg-reject",
        REJECT_COMMAND_PROMPT,
        Some("decline"),
        log,
    );
    log.note(
        "approval_reject",
        &reject.status,
        &format!(
            "requests={}, texts={:?}, errors={:?}",
            reject.approval_requests.len(),
            reject.agent_texts,
            reject.error_items
        ),
    );
}

fn run_stop_and_second_message_step(
    server: &RealServer,
    thread: &mut real_agent_support::ThreadSession,
    log: &TranscriptLog,
) {
    let stopped =
        thread.send_and_stop_during_run(server, "cmd-send-long", "msg-long", LONG_RUN_PROMPT, log);
    log.note(
        "stop_during_run",
        &stopped.status,
        &format!(
            "texts={}, errors={:?}",
            stopped.agent_texts.len(),
            stopped.error_items
        ),
    );
    let second = thread.send_and_observe(
        server,
        "cmd-send-after-stop",
        "msg-after-stop",
        AFTER_STOP_PROMPT,
        Some("decline"),
        log,
    );
    log.note(
        "message_after_stop",
        &second.status,
        &format!(
            "texts={:?}, errors={:?}",
            second.agent_texts, second.error_items
        ),
    );
}

fn run_restart_step(config: &RealAgentConfig, log: &TranscriptLog, before_restart: Option<&str>) {
    let mut server = RealServer::start(&config.data_dir);
    let record = server.wait_provider_record(log, true);
    check_ready_record(&record, log);
    let mut thread = server.open_thread(log);
    let resumed = thread.send_and_observe(
        &server,
        "cmd-send-after-restart",
        "msg-after-restart",
        AFTER_RESTART_PROMPT,
        Some("decline"),
        log,
    );
    let projection = thread_projection(&server, log);
    let after_restart = read_conversation_record(&config.data_dir);
    log.record("conversation_after_restart", json!(after_restart));
    log.record("projection_after_restart", projection.clone());
    let detail = format!(
        "status={}, same_record={}, texts={:?}, errors={:?}",
        resumed.status,
        before_restart == after_restart.as_deref(),
        resumed.agent_texts,
        resumed.error_items
    );
    log.note("restart_same_conversation", &resumed.status, &detail);
    run_optional_model_step(&server, &record, config, log);
    let (exit_code, _) = server.stop_in_order(log);
    log.note(
        "server_stop_final",
        "observed",
        &format!("exit_code={exit_code:?}"),
    );
}

fn run_optional_model_step(
    server: &RealServer,
    record: &Value,
    config: &RealAgentConfig,
    log: &TranscriptLog,
) {
    let Some(model) = config.model.as_deref() else {
        log.note(
            "model_choice",
            "skipped",
            "RAKTAR_REAL_AGENT_MODEL is not set",
        );
        return;
    };
    let summary = model_choice_summary(record, model);
    let (request, reply) = server.create_ask_first_thread_with_model(
        "cmd-model-thread-create",
        MODEL_THREAD_ID,
        "Real Agent Model Thread",
        model,
    );
    log.record(
        "model_choice_server_request",
        json!({
            "create_thread_payload": request,
            "create_thread_reply": reply,
            "advertised_model_check": summary,
        }),
    );
    let projection = thread_projection_for(server, MODEL_THREAD_ID, log);
    assert_eq!(projection["thread"]["model"], model);
    let mut thread = server.open_thread_id(MODEL_THREAD_ID, log);
    let obs = thread.send_and_observe(
        server,
        "cmd-send-model-choice",
        "msg-model-choice",
        MODEL_CHOICE_PROMPT,
        Some("decline"),
        log,
    );
    let detail = format!(
        "model={model}, listed={}, default_flag={}, expected_acp_call={}, status={}, texts={:?}, errors={:?}",
        summary["listed"],
        summary["default_flag"],
        summary["expected_acp_call"],
        obs.status,
        obs.agent_texts,
        obs.error_items
    );
    log.note("model_choice", &obs.status, &detail);
}

fn model_choice_summary(record: &Value, model: &str) -> Value {
    let matched = record["models"].as_array().and_then(|list| {
        list.iter()
            .find(|entry| entry["id"].as_str() == Some(model))
    });
    let listed = matched.is_some();
    let default_flag = matched
        .and_then(|entry| entry["default_flag"].as_bool())
        .unwrap_or(false);
    let expected_acp_call = if !listed {
        "reject-not-advertised"
    } else if default_flag {
        "none-already-default"
    } else {
        "session/set_config_option(configId=model)"
    };
    json!({
        "chosen_model": model,
        "listed": listed,
        "default_flag": default_flag,
        "expected_acp_call": expected_acp_call,
    })
}

#[test]
#[ignore = "runs only by hand against the real agent"]
fn real_agent_acp_wire_transcript() {
    let config = RealAgentConfig::from_env().unwrap_or_else(|message| panic!("{message}"));
    config.prepare_folders();
    let log = TranscriptLog::open(config.log_file.clone());
    let mut child = Command::new(&config.program)
        .args(&config.arguments)
        .current_dir(&config.work_dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn the real agent");
    let mut stdin = child.stdin.take().expect("agent stdin");
    let stdout = child.stdout.take().expect("agent stdout");
    let stderr = child.stderr.take().expect("agent stderr");
    let (out_tx, out_rx) = mpsc::channel();
    let stdout_reader = spawn_line_reader(stdout, out_tx);
    let stderr_log_path = config.log_file.clone();
    let stderr_reader = spawn_stderr_logger(stderr, stderr_log_path);
    run_acp_probe(&mut stdin, &out_rx, &config, &log);
    drop(stdin);
    let _ = child.kill();
    let _ = child.wait();
    let _ = stdout_reader.join();
    let _ = stderr_reader.join();
}

fn spawn_line_reader(
    stdout: std::process::ChildStdout,
    sender: mpsc::Sender<String>,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            if sender.send(line).is_err() {
                break;
            }
        }
    })
}

fn spawn_stderr_logger(
    stderr: std::process::ChildStderr,
    log_path: std::path::PathBuf,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        let log = TranscriptLog::open(log_path);
        for line in BufReader::new(stderr).lines() {
            let Ok(line) = line else { break };
            log.record("acp_wire_stderr", json!(line));
        }
    })
}

fn run_acp_probe(
    stdin: &mut std::process::ChildStdin,
    out_rx: &mpsc::Receiver<String>,
    config: &RealAgentConfig,
    log: &TranscriptLog,
) {
    let init = json!({
        "jsonrpc": "2.0",
        "id": ACP_INIT_ID,
        "method": "initialize",
        "params": {
            "protocolVersion": 1,
            "clientCapabilities": {
                "fs": { "readTextFile": false, "writeTextFile": false },
                "terminal": false
            },
            "clientInfo": { "name": "raktar-code", "version": "0.1.0" }
        }
    });
    send_rpc(stdin, &init, log);
    let init_reply = wait_rpc_reply(out_rx, ACP_INIT_ID, log);
    let new_session = json!({
        "jsonrpc": "2.0",
        "id": ACP_NEW_SESSION_ID,
        "method": "session/new",
        "params": { "cwd": config.work_dir.to_string_lossy(), "mcpServers": [] }
    });
    send_rpc(stdin, &new_session, log);
    let session_reply = wait_rpc_reply(out_rx, ACP_NEW_SESSION_ID, log);
    let Some(session_id) = session_reply["result"]["sessionId"].as_str() else {
        log.note(
            "acp_wire_probe",
            "stopped",
            "no sessionId in session/new reply",
        );
        return;
    };
    maybe_set_wire_model(stdin, out_rx, session_id, &session_reply, config, log);
    let prompt = json!({
        "jsonrpc": "2.0",
        "id": ACP_PROMPT_ID,
        "method": "session/prompt",
        "params": {
            "sessionId": session_id,
            "prompt": [{ "type": "text", "text": SIMPLE_PROMPT }]
        }
    });
    send_rpc(stdin, &prompt, log);
    let _ = wait_rpc_reply(out_rx, ACP_PROMPT_ID, log);
    maybe_close_wire_session(stdin, out_rx, session_id, &init_reply, log);
}

fn maybe_set_wire_model(
    stdin: &mut std::process::ChildStdin,
    out_rx: &mpsc::Receiver<String>,
    session_id: &str,
    session_reply: &Value,
    config: &RealAgentConfig,
    log: &TranscriptLog,
) {
    let Some(model) = config.model.as_deref() else {
        log.note(
            "wire_model_choice",
            "skipped",
            "RAKTAR_REAL_AGENT_MODEL is not set",
        );
        return;
    };
    let Some(config_id) = find_model_config_id(session_reply) else {
        log.note(
            "wire_model_choice",
            "skipped",
            "session/new offered no model config option",
        );
        return;
    };
    let request = json!({
        "jsonrpc": "2.0",
        "id": ACP_SET_MODEL_ID,
        "method": "session/set_config_option",
        "params": {
            "sessionId": session_id,
            "configId": config_id,
            "value": model
        }
    });
    send_rpc(stdin, &request, log);
    let reply = wait_rpc_reply(out_rx, ACP_SET_MODEL_ID, log);
    let status = if reply.get("error").is_some() {
        "error"
    } else {
        "observed"
    };
    log.note(
        "wire_model_choice",
        status,
        &format!("config_id={config_id}, model={model}, reply={reply}"),
    );
}

fn find_model_config_id(session_reply: &Value) -> Option<String> {
    session_reply["result"]["configOptions"]
        .as_array()?
        .iter()
        .find(|option| option["category"].as_str() == Some("model"))
        .and_then(|option| option["id"].as_str())
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(str::to_string)
}

fn maybe_close_wire_session(
    stdin: &mut std::process::ChildStdin,
    out_rx: &mpsc::Receiver<String>,
    session_id: &str,
    init_reply: &Value,
    log: &TranscriptLog,
) {
    let supports_close =
        init_reply["result"]["agentCapabilities"]["sessionCapabilities"]["close"].is_object();
    if supports_close {
        let close = json!({
            "jsonrpc": "2.0",
            "id": ACP_CLOSE_ID,
            "method": "session/close",
            "params": { "sessionId": session_id }
        });
        send_rpc(stdin, &close, log);
        let _ = wait_rpc_reply(out_rx, ACP_CLOSE_ID, log);
    }
}

fn send_rpc(stdin: &mut std::process::ChildStdin, value: &Value, log: &TranscriptLog) {
    let text = serde_json::to_string(value).expect("encode json-rpc");
    log.record("acp_wire_send", value.clone());
    writeln!(stdin, "{text}").expect("write json-rpc");
    stdin.flush().expect("flush json-rpc");
}

fn wait_rpc_reply(out_rx: &mpsc::Receiver<String>, expected_id: u64, log: &TranscriptLog) -> Value {
    let deadline = Instant::now() + ACP_WIRE_TIMEOUT;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(
            !remaining.is_zero(),
            "timed out waiting for json-rpc id {expected_id}"
        );
        let line = out_rx
            .recv_timeout(remaining)
            .expect("the real agent stdout ended before reply");
        let parsed: Value = serde_json::from_str(&line).unwrap_or_else(|_| json!(line));
        log.record("acp_wire_recv", parsed.clone());
        if parsed.get("id").and_then(Value::as_u64) == Some(expected_id) {
            return parsed;
        }
    }
}
