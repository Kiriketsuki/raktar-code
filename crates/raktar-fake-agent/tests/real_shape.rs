use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

const MIN_HANDSHAKE_DELAY: Duration = Duration::from_millis(20);
const CATALOG_MIN_BYTES: usize = 38_000;
const CATALOG_MAX_BYTES: usize = 45_000;
const EXPECTED_COMMAND_COUNT: usize = 120;
const CATALOG_MARKER: &str = "real-shape-command-catalog-marker";
const EXPECTED_MODEL_COUNT: usize = 12;
const EXPECTED_MODE_COUNT: usize = 4;
const EXPECTED_CONFIG_COUNT: usize = 3;
const CONTEXT_WINDOW_TOKENS: u64 = 1_048_576;
const INPUT_TOKENS: u64 = 21_085;
const OUTPUT_TOKENS: u64 = 35;
const THOUGHT_TOKENS: u64 = 31;
const TOTAL_TOKENS: u64 = 21_120;
const SESSION_TITLE: &str = "Real Shape Session Title";
const TOOL_CALL_ID: &str = "real-shape-tool";
const ALLOW_OPTION_ID: &str = "allow-once";
const REJECT_OPTION_ID: &str = "reject-once";
const THOUGHT_MESSAGE_ID: &str = "thought-1";
const STEP_ONE_MESSAGE_ID: &str = "step-1";
const STEP_TWO_MESSAGE_ID: &str = "step-2";
const OK_OUTPUT_MARKER: &str = "REAL_SHAPE_OK";
const DENIED_TEXT: &str = "Permission denied by user for command: echo real-shape";
const INIT_ID: u64 = 1;
const NEW_SESSION_ID: u64 = 2;
const PROMPT_ID: u64 = 3;
const CLOSE_ID: u64 = 4;
const SESSION_CAP_KEYS: [&str; 6] = [
    "resume",
    "close",
    "load",
    "list",
    "additionalDirectories",
    "fork",
];

struct WireClient {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

struct TurnTrace {
    updates: Vec<(usize, Value)>,
    tool_events: Vec<String>,
    permission_options: Vec<String>,
    result: Value,
}

impl WireClient {
    fn spawn() -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_raktar-fake-agent"))
            .args(["--turn-script", "real-shape"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn fake agent");
        let stdin = child.stdin.take().expect("fake agent stdin");
        let stdout = BufReader::new(child.stdout.take().expect("fake agent stdout"));
        Self {
            child,
            stdin,
            stdout,
        }
    }

    fn send_json(&mut self, message: &Value) {
        let line = serde_json::to_string(message).expect("encode json-rpc line");
        writeln!(self.stdin, "{line}").expect("write json-rpc line");
        self.stdin.flush().expect("flush json-rpc line");
    }

    fn read_json(&mut self) -> (usize, Value) {
        let mut line = String::new();
        let bytes = self
            .stdout
            .read_line(&mut line)
            .expect("read json-rpc line");
        assert!(bytes > 0, "unexpected end of agent stdout");
        let parsed: Value = serde_json::from_str(&line).expect("decode json-rpc line");
        (line.trim_end().len(), parsed)
    }

    fn call(&mut self, id: u64, method: &str, params: Value) -> Value {
        self.send_json(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        }));
        let (_len, message) = self.read_json();
        assert_eq!(message["id"].as_u64(), Some(id), "reply id mismatch");
        assert!(
            message.get("error").is_none(),
            "unexpected error: {message}"
        );
        message["result"].clone()
    }

    fn run_prompt(&mut self, session_id: &str, option_id: &str) -> TurnTrace {
        self.send_json(&json!({
            "jsonrpc": "2.0",
            "id": PROMPT_ID,
            "method": "session/prompt",
            "params": {
                "sessionId": session_id,
                "prompt": [{"type": "text", "text": "Run check"}],
            },
        }));
        let mut trace = TurnTrace {
            updates: Vec::new(),
            tool_events: Vec::new(),
            permission_options: Vec::new(),
            result: Value::Null,
        };
        loop {
            let (line_len, message) = self.read_json();
            if message["id"].as_u64() == Some(PROMPT_ID) {
                assert!(message.get("error").is_none(), "prompt error: {message}");
                trace.result = message["result"].clone();
                return trace;
            }
            self.handle_turn_message(&mut trace, line_len, &message, option_id);
        }
    }

    fn handle_turn_message(
        &mut self,
        trace: &mut TurnTrace,
        line_len: usize,
        message: &Value,
        option_id: &str,
    ) {
        match message["method"].as_str() {
            Some("session/update") => {
                let update = message["params"]["update"].clone();
                record_tool_status(&mut trace.tool_events, &update);
                trace.updates.push((line_len, update));
            }
            Some("session/request_permission") => {
                assert_eq!(
                    message["params"]["toolCall"]["toolCallId"].as_str(),
                    Some(TOOL_CALL_ID)
                );
                trace.permission_options = message["params"]["options"]
                    .as_array()
                    .expect("permission options array")
                    .iter()
                    .map(|item| item["optionId"].as_str().expect("option id").to_owned())
                    .collect();
                trace.tool_events.push("request_permission".to_owned());
                self.send_json(&json!({
                    "jsonrpc": "2.0",
                    "id": message["id"],
                    "result": {
                        "outcome": {
                            "outcome": "selected",
                            "optionId": option_id,
                        }
                    }
                }));
            }
            other => panic!("unexpected wire message method: {other:?}"),
        }
    }

    fn finish(mut self) {
        drop(self.stdin);
        let status = self.child.wait().expect("wait for fake agent");
        assert!(status.success(), "fake agent exited with {status}");
    }
}

fn record_tool_status(events: &mut Vec<String>, update: &Value) {
    let kind = update["sessionUpdate"].as_str();
    if matches!(kind, Some("tool_call" | "tool_call_update"))
        && let Some(status) = update["status"].as_str()
    {
        events.push(status.to_owned());
    }
}

fn expected_usage() -> Value {
    json!({
        "inputTokens": INPUT_TOKENS,
        "outputTokens": OUTPUT_TOKENS,
        "cachedReadTokens": 0,
        "cachedWriteTokens": 0,
        "thoughtTokens": THOUGHT_TOKENS,
        "totalTokens": TOTAL_TOKENS,
    })
}

fn initialize_and_open(client: &mut WireClient) -> String {
    let start = Instant::now();
    let init = client.call(
        INIT_ID,
        "initialize",
        json!({
            "protocolVersion": 1,
            "clientCapabilities": {},
        }),
    );
    assert!(start.elapsed() >= MIN_HANDSHAKE_DELAY);
    assert_initialize(&init);
    let session = client.call(
        NEW_SESSION_ID,
        "session/new",
        json!({
            "cwd": env!("CARGO_MANIFEST_DIR"),
            "mcpServers": [],
        }),
    );
    assert_new_session(&session);
    session["sessionId"]
        .as_str()
        .expect("session id")
        .to_owned()
}

fn assert_initialize(result: &Value) {
    assert_eq!(result["protocolVersion"].as_u64(), Some(1));
    assert_eq!(
        result["agentInfo"]["name"].as_str(),
        Some("raktar-fake-agent")
    );
    assert_eq!(
        result["agentInfo"]["version"].as_str(),
        Some(env!("CARGO_PKG_VERSION"))
    );
    let caps = &result["agentCapabilities"];
    assert_eq!(caps["loadSession"].as_bool(), Some(true));
    assert_eq!(caps["load_session"].as_bool(), Some(true));
    assert_eq!(caps["promptCapabilities"]["image"].as_bool(), Some(true));
    assert_eq!(caps["promptCapabilities"]["audio"].as_bool(), Some(true));
    assert_eq!(
        caps["promptCapabilities"]["embeddedContext"].as_bool(),
        Some(true)
    );
    for key in SESSION_CAP_KEYS {
        assert!(caps["sessionCapabilities"][key].is_object());
        assert!(caps["session_capabilities"][key].is_object());
    }
    assert_eq!(caps["mcpCapabilities"]["http"].as_bool(), Some(true));
    assert_eq!(caps["mcp_capabilities"]["http"].as_bool(), Some(true));
    assert!(caps["auth"]["logout"].is_object());
    let meta = &caps["_meta"]["provider"];
    assert_eq!(meta["tier"].as_bool(), Some(true));
    assert_eq!(meta["systemPrompt"]["append"].as_bool(), Some(true));
    assert_eq!(meta["autoReview"].as_bool(), Some(true));
    assert_eq!(meta["turnUsage"].as_bool(), Some(true));
    let auth_ids: Vec<&str> = result["authMethods"]
        .as_array()
        .expect("auth methods array")
        .iter()
        .map(|entry| entry["id"].as_str().expect("auth method id"))
        .collect();
    assert_eq!(auth_ids, vec!["oauth-browser", "api-key", "enterprise"]);
}

fn assert_new_session(result: &Value) {
    assert_eq!(
        result["models"]["currentModelId"].as_str(),
        Some("model-a-high")
    );
    assert_eq!(
        result["models"]["availableModels"]
            .as_array()
            .expect("available models")
            .len(),
        EXPECTED_MODEL_COUNT
    );
    assert_eq!(result["modes"]["currentModeId"].as_str(), Some("default"));
    assert_eq!(
        result["modes"]["availableModes"]
            .as_array()
            .expect("available modes")
            .len(),
        EXPECTED_MODE_COUNT
    );
    let config_ids: Vec<&str> = result["configOptions"]
        .as_array()
        .expect("config options")
        .iter()
        .map(|entry| entry["id"].as_str().expect("config id"))
        .collect();
    assert_eq!(config_ids.len(), EXPECTED_CONFIG_COUNT);
    assert_eq!(config_ids, vec!["model", "thought_level", "mode"]);
    let tier = &result["_meta"]["provider"]["tier"];
    assert_eq!(tier["id"].as_str(), Some("tier-a"));
    assert_eq!(tier["name"].as_str(), Some("Tier A"));
    assert_eq!(tier["upgradeUri"].as_str(), Some(""));
}

fn assert_catalog_and_usage(trace: &TurnTrace) {
    let (catalog_len, catalog) = trace
        .updates
        .iter()
        .find(|(_, u)| u["sessionUpdate"].as_str() == Some("available_commands_update"))
        .expect("available_commands_update");
    assert!(
        (CATALOG_MIN_BYTES..=CATALOG_MAX_BYTES).contains(catalog_len),
        "catalog bytes out of range: {catalog_len}"
    );
    let commands = catalog["availableCommands"]
        .as_array()
        .expect("availableCommands array");
    assert_eq!(commands.len(), EXPECTED_COMMAND_COUNT);
    assert!(commands.iter().all(|cmd| {
        cmd["description"]
            .as_str()
            .is_some_and(|text| text.contains(CATALOG_MARKER))
    }));
    let usage_updates: Vec<&Value> = trace
        .updates
        .iter()
        .filter(|(_, u)| u["sessionUpdate"].as_str() == Some("usage_update"))
        .map(|(_, u)| u)
        .collect();
    assert_eq!(usage_updates.len(), 2);
    assert_eq!(usage_updates[0]["used"].as_u64(), Some(0));
    assert_eq!(
        usage_updates[0]["size"].as_u64(),
        Some(CONTEXT_WINDOW_TOKENS)
    );
    assert_eq!(usage_updates[1]["used"].as_u64(), Some(TOTAL_TOKENS));
    assert_eq!(
        usage_updates[1]["size"].as_u64(),
        Some(CONTEXT_WINDOW_TOKENS)
    );
    assert_eq!(
        usage_updates[1]["_meta"]["provider"]["turnUsage"],
        expected_usage()
    );
}

fn tool_output_text(update: &Value) -> &str {
    update["content"][0]["content"]["text"]
        .as_str()
        .expect("tool content text")
}

fn message_chunks(trace: &TurnTrace) -> Vec<(&str, &str)> {
    trace
        .updates
        .iter()
        .filter(|(_, u)| u["sessionUpdate"].as_str() == Some("agent_message_chunk"))
        .map(|(_, u)| {
            let text = u["content"]["text"].as_str().expect("message text");
            let id = u["messageId"].as_str().expect("message id");
            (text, id)
        })
        .collect()
}

fn assert_thoughts_before_tool(trace: &TurnTrace) {
    let first_tool = trace
        .updates
        .iter()
        .position(|(_, u)| u["sessionUpdate"].as_str() == Some("tool_call"))
        .expect("tool_call position");
    let thoughts: Vec<(usize, &Value)> = trace
        .updates
        .iter()
        .enumerate()
        .filter(|(_, (_, u))| u["sessionUpdate"].as_str() == Some("agent_thought_chunk"))
        .map(|(idx, (_, u))| (idx, u))
        .collect();
    assert_eq!(thoughts.len(), 3);
    for (idx, thought) in thoughts {
        assert!(idx < first_tool, "thought must appear before tool_call");
        assert_eq!(thought["messageId"].as_str(), Some(THOUGHT_MESSAGE_ID));
    }
}

fn assert_approved_tool(trace: &TurnTrace) {
    assert_eq!(
        trace.permission_options,
        vec![ALLOW_OPTION_ID, REJECT_OPTION_ID]
    );
    assert_eq!(
        trace.tool_events,
        vec![
            "in_progress",
            "pending",
            "request_permission",
            "in_progress",
            "completed",
        ]
    );
    let completed = trace
        .updates
        .iter()
        .find(|(_, u)| u["status"].as_str() == Some("completed"))
        .map(|(_, u)| u)
        .expect("completed tool update");
    assert!(tool_output_text(completed).contains(OK_OUTPUT_MARKER));
}

#[test]
fn real_shape_approve_emits_all_eight_wire_shapes() {
    let mut client = WireClient::spawn();
    let session_id = initialize_and_open(&mut client);
    let trace = client.run_prompt(&session_id, ALLOW_OPTION_ID);
    assert_catalog_and_usage(&trace);
    let info = trace
        .updates
        .iter()
        .find(|(_, u)| u["sessionUpdate"].as_str() == Some("session_info_update"))
        .map(|(_, u)| u)
        .expect("session_info_update");
    assert_eq!(info["title"].as_str(), Some(SESSION_TITLE));
    assert_thoughts_before_tool(&trace);
    assert_approved_tool(&trace);
    assert_eq!(
        message_chunks(&trace),
        vec![
            ("Real shape ", STEP_ONE_MESSAGE_ID),
            ("answer.", STEP_ONE_MESSAGE_ID),
            ("Second step.", STEP_TWO_MESSAGE_ID),
        ]
    );
    assert_eq!(trace.result["stopReason"].as_str(), Some("end_turn"));
    assert_eq!(trace.result["usage"], expected_usage());
    let close = client.call(
        CLOSE_ID,
        "session/close",
        json!({ "sessionId": session_id }),
    );
    assert_eq!(close, json!({}));
    client.finish();
}

#[test]
fn real_shape_decline_fails_tool_with_denial_and_no_answer_text() {
    let mut client = WireClient::spawn();
    let session_id = initialize_and_open(&mut client);
    let trace = client.run_prompt(&session_id, REJECT_OPTION_ID);
    assert_catalog_and_usage(&trace);
    assert_eq!(
        trace.tool_events,
        vec![
            "in_progress",
            "pending",
            "request_permission",
            "in_progress",
            "failed",
        ]
    );
    let failed = trace
        .updates
        .iter()
        .find(|(_, u)| u["status"].as_str() == Some("failed"))
        .map(|(_, u)| u)
        .expect("failed tool update");
    assert!(tool_output_text(failed).contains(DENIED_TEXT));
    assert!(message_chunks(&trace).is_empty());
    assert_eq!(trace.result["stopReason"].as_str(), Some("end_turn"));
    assert_eq!(trace.result["usage"], expected_usage());
    client.finish();
}
