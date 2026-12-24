use std::time::Duration;

use agent_client_protocol::v1::schema::{
    PromptResponse, RequestPermissionOutcome, RequestPermissionResponse,
};
use agent_client_protocol::v1::{ConnectionTo, Dispatch, Responder};
use agent_client_protocol::{Client, Error, Handled, Result, UntypedMessage};
use serde_json::{Value, json};

use crate::options::{ScriptOptions, TurnScript};
use crate::session_calls::wait_for_handshake;
use crate::{ALLOW_OPTION_ID, REJECT_OPTION_ID, current_session_id, log_request};

const DEFAULT_PROTOCOL_VERSION: u64 = 1;
const HANDSHAKE_DELAY: Duration = Duration::from_millis(25);
const CHUNK_DELAY: Duration = Duration::from_millis(15);
const SESSION_TITLE: &str = "Real Shape Session Title";
const TOOL_CALL_ID: &str = "real-shape-tool";
const TOOL_TITLE: &str = "Run real-shape check";
const TOOL_COMMAND: &str = "echo real-shape";
const TOOL_OK_OUTPUT: &str = "Command exited with code 0.\n\nCommand output:\nREAL_SHAPE_OK\n";
const TOOL_DENIED_OUTPUT: &str = "Permission denied by user for command: echo real-shape";
const THOUGHT_MESSAGE_ID: &str = "thought-1";
const STEP_ONE_MESSAGE_ID: &str = "step-1";
const STEP_TWO_MESSAGE_ID: &str = "step-2";
const CONTEXT_WINDOW_TOKENS: u64 = 1_048_576;
const INITIAL_USED_TOKENS: u64 = 0;
const CACHED_READ_TOKENS: u64 = 0;
const CACHED_WRITE_TOKENS: u64 = 0;
const INPUT_TOKENS: u64 = 21_085;
const OUTPUT_TOKENS: u64 = 35;
const THOUGHT_TOKENS: u64 = 31;
const TOTAL_TOKENS: u64 = 21_120;
const COMMAND_COUNT: usize = 120;
const COMMAND_MARKER: &str = "real-shape-command-catalog-marker";
const COMMAND_FILL: &str =
    "This entry checks large command catalog updates across the wire transport. ";
const COMMAND_TAIL: &str = "End of catalog entry.";
const THOUGHT_CHUNKS: [&str; 3] = [
    "Checking the command first.\n\n",
    "Preparing the tool call.\n\n",
    "Waiting for approval.",
];
const MESSAGE_CHUNKS: [(&str, &str); 3] = [
    ("Real shape ", STEP_ONE_MESSAGE_ID),
    ("answer.", STEP_ONE_MESSAGE_ID),
    ("Second step.", STEP_TWO_MESSAGE_ID),
];
const AVAILABLE_MODELS: [(&str, &str); 12] = [
    ("model-a-high", "Model A (High)"),
    ("model-a-xhigh", "Model A (Extra)"),
    ("model-a-medium", "Model A (Medium)"),
    ("model-a-low", "Model A (Low)"),
    ("model-b-high", "Model B (High)"),
    ("model-b-medium", "Model B (Medium)"),
    ("model-b-low", "Model B (Low)"),
    ("model-c-high", "Model C (High)"),
    ("model-c-medium", "Model C (Medium)"),
    ("model-c-low", "Model C (Low)"),
    ("model-d-high", "Model D (High)"),
    ("model-d-low", "Model D (Low)"),
];
const AVAILABLE_MODES: [(&str, &str, &str); 4] = [
    ("default", "Default", "Ask before edits and commands."),
    (
        "accept-edits",
        "Accept edits",
        "Approve file edits in the workspace.",
    ),
    ("auto", "Auto", "Approve routine actions automatically."),
    ("plan", "Plan", "Plan before making changes."),
];
const MODEL_FAMILIES: [(&str, &str); 4] = [
    ("model-a", "Model A"),
    ("model-b", "Model B"),
    ("model-c", "Model C"),
    ("model-d", "Model D"),
];
const THOUGHT_LEVELS: [(&str, &str); 4] = [
    ("low", "Low"),
    ("medium", "Medium"),
    ("high", "High"),
    ("xhigh", "Extra"),
];

pub(crate) async fn handle_dispatch(
    dispatch: Dispatch<UntypedMessage, UntypedMessage>,
    cx: ConnectionTo<Client>,
    options: &ScriptOptions,
) -> Result<Handled<Dispatch<UntypedMessage, UntypedMessage>>> {
    if options.turn_script != TurnScript::RealShape {
        return Ok(Handled::No {
            message: dispatch,
            retry: false,
        });
    }
    match dispatch {
        Dispatch::Request(request, responder) if is_handled_method(&request.method) => {
            handle_request(request, responder, cx, options).await?;
            Ok(Handled::Yes)
        }
        other => Ok(Handled::No {
            message: other,
            retry: false,
        }),
    }
}

pub(crate) fn unexpected_prompt(responder: Responder<PromptResponse>) -> Result<()> {
    responder
        .respond_with_error(Error::invalid_params().data("real-shape prompt bypassed dispatch"))
}

fn is_handled_method(method: &str) -> bool {
    matches!(
        method,
        "initialize"
            | "session/new"
            | "session/load"
            | "session/resume"
            | "session/close"
            | "session/set_config_option"
            | "session/set_mode"
            | "session/prompt"
    )
}

async fn handle_request(
    request: UntypedMessage,
    responder: Responder<Value>,
    cx: ConnectionTo<Client>,
    options: &ScriptOptions,
) -> Result<()> {
    log_request(options, &request.method);
    match request.method.as_str() {
        "initialize" => {
            wait_for_handshake(options).await?;
            tokio::time::sleep(HANDSHAKE_DELAY).await;
            responder.respond(initialize_response(&request.params))
        }
        "session/new" => responder.respond(new_session_response()),
        "session/load" | "session/resume" => responder.respond(session_state_response()),
        "session/close" | "session/set_mode" => responder.respond(json!({})),
        "session/set_config_option" => {
            responder.respond(json!({ "configOptions": config_options_json() }))
        }
        "session/prompt" => spawn_prompt(request, responder, cx),
        _ => responder.respond_with_error(Error::method_not_found()),
    }
}

fn spawn_prompt(
    request: UntypedMessage,
    responder: Responder<Value>,
    cx: ConnectionTo<Client>,
) -> Result<()> {
    let session_id = request
        .params
        .get("sessionId")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| current_session_id().to_owned());
    // Spawn so the dispatch loop stays free while awaiting permission.
    let task_cx = cx.clone();
    cx.spawn(async move { run_prompt_turn(task_cx, session_id, responder).await })
}

fn initialize_response(params: &Value) -> Value {
    let protocol_version = params
        .get("protocolVersion")
        .cloned()
        .unwrap_or_else(|| json!(DEFAULT_PROTOCOL_VERSION));
    json!({
        "protocolVersion": protocol_version,
        "agentCapabilities": {
            "loadSession": true, "load_session": true,
            "promptCapabilities": { "image": true, "audio": true, "embeddedContext": true },
            "sessionCapabilities": session_capabilities_json(),
            "session_capabilities": session_capabilities_json(),
            "mcpCapabilities": { "http": true }, "mcp_capabilities": { "http": true },
            "auth": { "logout": {} },
            "_meta": { "provider": {
                "tier": true, "systemPrompt": { "append": true },
                "autoReview": true, "turnUsage": true,
            }}
        },
        "agentInfo": { "name": "raktar-fake-agent", "version": env!("CARGO_PKG_VERSION") },
        "authMethods": auth_methods_json(),
    })
}

fn session_capabilities_json() -> Value {
    json!({
        "resume": {}, "close": {}, "load": {},
        "list": {}, "additionalDirectories": {}, "fork": {},
    })
}

fn auth_methods_json() -> Value {
    json!([
        { "id": "oauth-browser", "name": "Continue with browser", "description": "Sign in with a browser account" },
        { "id": "api-key", "name": "API key", "description": "Use an API key" },
        { "id": "enterprise", "name": "Enterprise access", "description": "Use enterprise credentials" },
    ])
}

fn new_session_response() -> Value {
    json!({
        "sessionId": current_session_id(),
        "models": models_json(),
        "modes": modes_json(),
        "configOptions": config_options_json(),
        "_meta": tier_meta_json(),
    })
}

fn session_state_response() -> Value {
    json!({
        "modes": modes_json(),
        "configOptions": config_options_json(),
        "_meta": tier_meta_json(),
    })
}

fn models_json() -> Value {
    let available: Vec<Value> = AVAILABLE_MODELS
        .iter()
        .map(|(id, name)| json!({ "modelId": id, "name": name }))
        .collect();
    json!({ "currentModelId": "model-a-high", "availableModels": available })
}

fn modes_json() -> Value {
    let available: Vec<Value> = AVAILABLE_MODES
        .iter()
        .map(|(id, name, desc)| json!({ "id": id, "name": name, "description": desc }))
        .collect();
    json!({ "currentModeId": "default", "availableModes": available })
}

fn select_option(id: &str, name: &str, current: &str, options: Vec<Value>) -> Value {
    json!({
        "id": id, "name": name, "category": id,
        "type": "select", "currentValue": current, "options": options,
    })
}

fn config_options_json() -> Value {
    let models = MODEL_FAMILIES
        .iter()
        .map(|(value, name)| json!({ "value": value, "name": name }))
        .collect();
    let levels = THOUGHT_LEVELS
        .iter()
        .map(|(value, name)| json!({ "value": value, "name": name }))
        .collect();
    let modes = AVAILABLE_MODES
        .iter()
        .map(|(value, name, desc)| json!({ "value": value, "name": name, "description": desc }))
        .collect();
    json!([
        select_option("model", "Model", "model-a", models),
        select_option("thought_level", "Thinking Level", "high", levels),
        select_option("mode", "Mode", "default", modes),
    ])
}

fn tier_meta_json() -> Value {
    json!({ "provider": { "tier": { "name": "Tier A", "id": "tier-a", "upgradeUri": "" } } })
}

fn usage_json() -> Value {
    json!({
        "inputTokens": INPUT_TOKENS, "outputTokens": OUTPUT_TOKENS,
        "cachedReadTokens": CACHED_READ_TOKENS, "cachedWriteTokens": CACHED_WRITE_TOKENS,
        "thoughtTokens": THOUGHT_TOKENS, "totalTokens": TOTAL_TOKENS,
    })
}

async fn run_prompt_turn(
    cx: ConnectionTo<Client>,
    session_id: String,
    responder: Responder<Value>,
) -> Result<()> {
    send_start_updates(&cx, &session_id)?;
    send_thought_chunks(&cx, &session_id).await?;
    send_tool_preamble(&cx, &session_id).await?;
    let approved = request_permission(&cx, &session_id).await?;
    send_update(&cx, &session_id, tool_status_update("in_progress"))?;
    tokio::time::sleep(CHUNK_DELAY).await;
    if approved {
        send_approved_outcome(&cx, &session_id).await?;
    } else {
        let update = tool_result_update("failed", TOOL_DENIED_OUTPUT);
        send_update(&cx, &session_id, update)?;
    }
    send_update(
        &cx,
        &session_id,
        json!({
            "sessionUpdate": "usage_update", "used": TOTAL_TOKENS, "size": CONTEXT_WINDOW_TOKENS,
            "_meta": { "provider": { "turnUsage": usage_json() } },
        }),
    )?;
    responder.respond(json!({ "stopReason": "end_turn", "usage": usage_json() }))
}

fn send_start_updates(cx: &ConnectionTo<Client>, session_id: &str) -> Result<()> {
    send_update(cx, session_id, command_catalog_update())?;
    let usage = json!({
        "sessionUpdate": "usage_update",
        "used": INITIAL_USED_TOKENS,
        "size": CONTEXT_WINDOW_TOKENS,
    });
    send_update(cx, session_id, usage)?;
    let info = json!({ "sessionUpdate": "session_info_update", "title": SESSION_TITLE });
    send_update(cx, session_id, info)
}

async fn send_thought_chunks(cx: &ConnectionTo<Client>, session_id: &str) -> Result<()> {
    for chunk in THOUGHT_CHUNKS {
        let update = json!({
            "sessionUpdate": "agent_thought_chunk",
            "messageId": THOUGHT_MESSAGE_ID,
            "content": { "type": "text", "text": chunk },
        });
        send_update(cx, session_id, update)?;
        tokio::time::sleep(CHUNK_DELAY).await;
    }
    Ok(())
}

async fn send_tool_preamble(cx: &ConnectionTo<Client>, session_id: &str) -> Result<()> {
    let call = json!({
        "sessionUpdate": "tool_call", "toolCallId": TOOL_CALL_ID, "title": TOOL_TITLE,
        "kind": "execute", "status": "in_progress", "rawInput": { "command": TOOL_COMMAND },
    });
    send_update(cx, session_id, call)?;
    tokio::time::sleep(CHUNK_DELAY).await;
    send_update(cx, session_id, tool_status_update("pending"))?;
    tokio::time::sleep(CHUNK_DELAY).await;
    Ok(())
}

fn command_catalog_update() -> Value {
    let commands: Vec<Value> = (1..=COMMAND_COUNT)
        .map(|index| {
            json!({
                "name": format!("cmd-{index:03}"),
                "description": format!(
                    "Neutral command {index:03} for {COMMAND_MARKER}. {COMMAND_FILL}{COMMAND_FILL}{COMMAND_FILL}{COMMAND_TAIL}"
                ),
            })
        })
        .collect();
    json!({ "sessionUpdate": "available_commands_update", "availableCommands": commands })
}

async fn request_permission(cx: &ConnectionTo<Client>, session_id: &str) -> Result<bool> {
    let params = json!({
        "sessionId": session_id,
        "toolCall": {
            "toolCallId": TOOL_CALL_ID, "title": TOOL_TITLE,
            "kind": "execute", "status": "pending", "rawInput": { "command": TOOL_COMMAND },
        },
        "options": [
            { "optionId": ALLOW_OPTION_ID, "name": "Allow once", "kind": "allow_once" },
            { "optionId": REJECT_OPTION_ID, "name": "Reject once", "kind": "reject_once" },
        ],
    });
    let request = UntypedMessage::new("session/request_permission", params)?;
    let response = cx.clone().send_request(request).block_task().await?;
    let parsed: RequestPermissionResponse = serde_json::from_value(response)
        .map_err(|_| Error::invalid_params().data("invalid permission response"))?;
    Ok(matches!(
        parsed.outcome,
        RequestPermissionOutcome::Selected(selected)
            if selected.option_id.to_string() == ALLOW_OPTION_ID
    ))
}

async fn send_approved_outcome(cx: &ConnectionTo<Client>, session_id: &str) -> Result<()> {
    send_update(
        cx,
        session_id,
        tool_result_update("completed", TOOL_OK_OUTPUT),
    )?;
    tokio::time::sleep(CHUNK_DELAY).await;
    for (idx, (text, message_id)) in MESSAGE_CHUNKS.iter().enumerate() {
        let update = json!({
            "sessionUpdate": "agent_message_chunk",
            "messageId": message_id,
            "content": { "type": "text", "text": text },
        });
        send_update(cx, session_id, update)?;
        if idx + 1 < MESSAGE_CHUNKS.len() {
            tokio::time::sleep(CHUNK_DELAY).await;
        }
    }
    Ok(())
}

fn send_update(cx: &ConnectionTo<Client>, session_id: &str, update: Value) -> Result<()> {
    let params = json!({ "sessionId": session_id, "update": update });
    cx.send_notification(UntypedMessage::new("session/update", params)?)
}

fn tool_status_update(status: &str) -> Value {
    json!({
        "sessionUpdate": "tool_call_update",
        "toolCallId": TOOL_CALL_ID,
        "status": status,
    })
}

fn tool_result_update(status: &str, text: &str) -> Value {
    json!({
        "sessionUpdate": "tool_call_update",
        "toolCallId": TOOL_CALL_ID,
        "status": status,
        "content": [{ "type": "content", "content": { "type": "text", "text": text } }],
    })
}
