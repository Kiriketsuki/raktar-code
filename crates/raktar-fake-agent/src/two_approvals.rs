//! Two concurrent permission requests with a gate before the second request.

use std::path::Path;
use std::sync::atomic::Ordering;
use std::time::Duration;

use agent_client_protocol::v1::schema::{
    ContentBlock, PermissionOption, PermissionOptionKind, PromptRequest, PromptResponse,
    RequestPermissionRequest, SessionUpdate, StopReason, ToolCall, ToolCallId, ToolCallStatus,
    ToolCallUpdate, ToolCallUpdateFields, ToolKind,
};
use agent_client_protocol::v1::{ConnectionTo, Responder};
use agent_client_protocol::{Client, Result};
use serde_json::json;

use crate::options::ScriptOptions;
use crate::permissions::permission_choice;
use crate::updates::{log_request, message_chunk, send_updates};
use crate::{ALLOW_OPTION_ID, CANCEL_RECEIVED, REJECT_OPTION_ID, current_session_id};

const FIRST_TOOL_ID: &str = "tool-1";
const SECOND_TOOL_ID: &str = "tool-2";
const FIRST_TOOL_TITLE: &str = "Run first command";
const SECOND_TOOL_TITLE: &str = "Run second command";
const FIRST_TOOL_COMMAND: &str = "echo first";
const SECOND_TOOL_COMMAND: &str = "echo second";
const FIRST_LOG_ID: &str = "1001";
const SECOND_LOG_ID: &str = "1002";
const LATER_TURN_DONE_TEXT: &str = "Handled new direction.";
const POLL_STEP: Duration = Duration::from_millis(5);

pub(crate) fn handle_two_approvals_prompt(
    request: &PromptRequest,
    count: usize,
    responder: Responder<PromptResponse>,
    cx: ConnectionTo<Client>,
    options: &ScriptOptions,
) -> Result<()> {
    let text = extract_prompt_text(request);
    log_request(options, &format!("prompt:{text}"));
    if count > 1 {
        send_updates(&cx, &[message_chunk(LATER_TURN_DONE_TEXT)])?;
        return responder.respond(PromptResponse::new(StopReason::EndTurn));
    }
    start_first_prompt(responder, cx, options)
}

fn start_first_prompt(
    responder: Responder<PromptResponse>,
    cx: ConnectionTo<Client>,
    options: &ScriptOptions,
) -> Result<()> {
    send_tool_call(&cx, FIRST_TOOL_ID, FIRST_TOOL_TITLE, FIRST_TOOL_COMMAND)?;
    spawn_permission_ask(
        cx.clone(),
        options.clone(),
        FIRST_LOG_ID,
        FIRST_TOOL_ID,
        FIRST_TOOL_TITLE,
        FIRST_TOOL_COMMAND,
    )?;
    let gate = options.second_wait_for.clone();
    let second_cx = cx.clone();
    let second_options = options.clone();
    cx.spawn(async move {
        if let Some(path) = gate {
            wait_for_path(&path).await;
        }
        send_tool_call(
            &second_cx,
            SECOND_TOOL_ID,
            SECOND_TOOL_TITLE,
            SECOND_TOOL_COMMAND,
        )?;
        // Wait for the second permission outcome before replying Cancelled so
        // the test proves stop_turn cancels pending requests before turn end.
        ask_permission_and_log(
            second_cx,
            second_options,
            SECOND_LOG_ID,
            SECOND_TOOL_ID,
            SECOND_TOOL_TITLE,
            SECOND_TOOL_COMMAND,
        )
        .await?;
        wait_until_cancelled().await;
        responder.respond(PromptResponse::new(StopReason::Cancelled))
    })
}

fn spawn_permission_ask(
    cx: ConnectionTo<Client>,
    options: ScriptOptions,
    log_id: &'static str,
    tool_id: &'static str,
    title: &'static str,
    command: &'static str,
) -> Result<()> {
    let task_cx = cx.clone();
    cx.spawn(async move {
        ask_permission_and_log(task_cx, options, log_id, tool_id, title, command).await
    })
}

async fn ask_permission_and_log(
    cx: ConnectionTo<Client>,
    options: ScriptOptions,
    log_id: &'static str,
    tool_id: &'static str,
    title: &'static str,
    command: &'static str,
) -> Result<()> {
    let permission = build_permission_request(tool_id, title, command);
    let reply = cx.send_request(permission).block_task().await?;
    let choice = permission_choice(&reply.outcome);
    log_request(&options, &format!("answer:{log_id}:{choice}"));
    Ok(())
}

fn build_permission_request(
    tool_id: &'static str,
    title: &'static str,
    command: &'static str,
) -> RequestPermissionRequest {
    let fields = ToolCallUpdateFields::new()
        .title(title)
        .kind(ToolKind::Execute)
        .status(ToolCallStatus::Pending)
        .raw_input(json!({ "command": command }));
    let tool_call = ToolCallUpdate::new(ToolCallId::new(tool_id), fields);
    let options = vec![
        PermissionOption::new(
            ALLOW_OPTION_ID,
            "Allow once",
            PermissionOptionKind::AllowOnce,
        ),
        PermissionOption::new(
            REJECT_OPTION_ID,
            "Reject once",
            PermissionOptionKind::RejectOnce,
        ),
    ];
    RequestPermissionRequest::new(current_session_id(), tool_call, options)
}

fn send_tool_call(
    cx: &ConnectionTo<Client>,
    tool_id: &'static str,
    title: &'static str,
    command: &'static str,
) -> Result<()> {
    let tool_call = ToolCall::new(tool_id, title)
        .kind(ToolKind::Execute)
        .status(ToolCallStatus::Pending)
        .raw_input(json!({ "command": command }));
    send_updates(cx, &[SessionUpdate::ToolCall(tool_call)])
}

fn extract_prompt_text(request: &PromptRequest) -> String {
    let mut text = String::new();
    for block in &request.prompt {
        if let ContentBlock::Text(part) = block {
            text.push_str(&part.text);
        }
    }
    text
}

async fn wait_for_path(path: &str) {
    while !Path::new(path).exists() {
        tokio::time::sleep(POLL_STEP).await;
    }
}

async fn wait_until_cancelled() {
    while !CANCEL_RECEIVED.load(Ordering::SeqCst) {
        tokio::time::sleep(POLL_STEP).await;
    }
}
