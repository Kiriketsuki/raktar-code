//! Turn script dispatch and handlers for the scripted fake agent.

use std::sync::atomic::Ordering;
use std::time::Duration;

use agent_client_protocol::v1::schema::{
    Content, ContentBlock, Diff, Plan, PlanEntry, PlanEntryPriority, PlanEntryStatus, PlanMarkdown,
    PlanRemoved, PlanUpdate, PlanUpdateContent, PromptResponse, RequestPermissionOutcome,
    RequestPermissionRequest, SessionNotification, SessionUpdate, StopReason, Terminal,
    TextContent, ToolCall, ToolCallContent, ToolCallId, ToolCallLocation, ToolCallStatus,
    ToolCallUpdate, ToolCallUpdateFields, ToolKind,
};
use agent_client_protocol::v1::{ConnectionTo, Responder};
use agent_client_protocol::{Client, Error, Result, UntypedMessage};
use serde_json::{Value, from_str, json};

use crate::options::{ScriptOptions, TurnScript};
use crate::permissions::{
    permission_request_for, request_permission_after, request_raw_permission_after,
};
use crate::session_calls::{
    handle_file_change_prompt, handle_open_items_prompt, handle_stream_two_blocks,
};
use crate::updates::{
    message_chunk, message_chunk_with_id, send_updates, thought_chunk, tool_status_update,
};
use crate::{
    CANCEL_RECEIVED, TOOL_CALL_ID, current_session_id, plan_scripts, prompt_error, real_shape,
};

const TOOL_TITLE: &str = "Scripted tool call";
const FIRST_CHUNK: &str = "Running the scripted tool.";
const FINAL_PREFIX: &str = "Permission choice: ";
const FULL_FIRST_CHUNK: &str = "Stream";
const FULL_SECOND_CHUNK: &str = "ing text.";
const FULL_TOOL_TITLE: &str = "Run scripted tool";
const FULL_TOOL_COMMAND: &str = "echo hello";
const FULL_TOOL_OUTPUT: &str = "hello";
const FULL_FINAL_CHUNK: &str = "Done.";
const PERMISSION_MESSAGE_ID: &str = "permission-choice";
const FINAL_MESSAGE_ID: &str = "final";
const EXIT_DELAY: Duration = Duration::from_millis(50);
const WAIT_CANCEL_CHUNK: &str = "Working.";
const WAIT_CANCEL_POLL: Duration = Duration::from_millis(5);
const EXIT_PERMISSION_CHUNK: &str = "Working before exit.";
const ASK_THEN_END_CHUNK: &str = "Asking before the end.";
const ASK_THEN_END_DELAY: Duration = Duration::from_millis(200);
const ANSWER_THEN_EXIT_CHUNK: &str = "Done before exit.";
const STREAM_FIRST_BLOCK: &str = "Start.\n\n";

pub(crate) fn dispatch_turn_script(
    responder: Responder<PromptResponse>,
    cx: ConnectionTo<Client>,
    options: &ScriptOptions,
) -> Result<()> {
    match options.turn_script {
        TurnScript::Legacy => handle_legacy_prompt(responder, cx, options),
        TurnScript::Full => handle_full_prompt(responder, cx, options),
        TurnScript::EndTurn | TurnScript::ExitPermission => handle_end_turn(responder, cx),
        TurnScript::Reasoning => handle_reasoning_prompt(responder, cx),
        TurnScript::Plan => handle_plan_prompt(responder, cx),
        TurnScript::ToolFailure => handle_tool_failure_prompt(responder, cx),
        TurnScript::ExitDuringTurn => handle_exit_prompt(responder, cx),
        TurnScript::AnswerThenExit => handle_answer_then_exit(responder, cx, options),
        TurnScript::AskThenEnd => handle_ask_then_end(responder, cx, options),
        TurnScript::WaitCancel => handle_wait_cancel(responder, cx, options),
        TurnScript::MaxTokens => handle_stop_prompt(responder, cx, StopReason::MaxTokens),
        TurnScript::MaxTurnRequests => {
            handle_stop_prompt(responder, cx, StopReason::MaxTurnRequests)
        }
        TurnScript::Refusal => handle_stop_prompt(responder, cx, StopReason::Refusal),
        TurnScript::Cancelled => handle_stop_prompt(responder, cx, StopReason::Cancelled),
        TurnScript::PromptError => prompt_error::respond_prompt_error(responder, options),
        TurnScript::StreamText => handle_stream_text_prompt(responder, cx, options),
        TurnScript::StreamTwoBlocks => handle_stream_two_blocks(responder, cx, options),
        TurnScript::OpenItems => handle_open_items_prompt(responder, cx),
        TurnScript::FileChange => handle_file_change_prompt(responder, cx, options),
        TurnScript::RealShape => real_shape::unexpected_prompt(responder),
        TurnScript::BreakTransport => {
            crate::transport_faults::handle_break_transport(responder, cx)
        }
        TurnScript::OverlongLine => crate::transport_faults::handle_overlong_line(responder, cx),
        TurnScript::TwoApprovals => handle_end_turn(responder, cx),
        other => dispatch_extra_script(other, responder, cx, options),
    }
}

fn dispatch_extra_script(
    script: TurnScript,
    responder: Responder<PromptResponse>,
    cx: ConnectionTo<Client>,
    options: &ScriptOptions,
) -> Result<()> {
    match script {
        TurnScript::HoldTextWithPlanAndTool => {
            crate::stream_scripts::handle_hold_text_with_plan_and_tool(responder, cx, options)
        }
        TurnScript::StreamTwoThoughtBlocks => {
            crate::stream_scripts::handle_stream_two_thought_blocks(responder, cx, options)
        }
        TurnScript::CancelledThenExit => {
            crate::stream_scripts::handle_cancelled_then_exit(responder, cx)
        }
        TurnScript::CancelledSilent => {
            responder.respond(PromptResponse::new(StopReason::Cancelled))
        }
        plan_script => dispatch_plan_script(plan_script, responder, cx, options),
    }
}

fn dispatch_plan_script(
    script: TurnScript,
    responder: Responder<PromptResponse>,
    cx: ConnectionTo<Client>,
    options: &ScriptOptions,
) -> Result<()> {
    match script {
        TurnScript::PlanA84 => plan_scripts::handle_plan_a84_prompt(responder, cx, options),
        TurnScript::PlanEmpty => plan_scripts::handle_plan_empty_prompt(responder, cx),
        TurnScript::PlanRemoved => plan_scripts::handle_plan_removed_prompt(responder, cx),
        TurnScript::PlanFourRemoved => {
            plan_scripts::handle_plan_four_removed_prompt(responder, cx, options)
        }
        TurnScript::PlanFourThenEmpty => {
            plan_scripts::handle_plan_four_then_empty_prompt(responder, cx, options)
        }
        TurnScript::PlanFourThenCancelled => {
            plan_scripts::handle_plan_four_then_cancelled_prompt(responder, cx, options)
        }
        TurnScript::PlanFirstCancelled => {
            plan_scripts::handle_plan_first_cancelled_prompt(responder, cx)
        }
        TurnScript::PlanCompletedThenEmpty => {
            plan_scripts::handle_plan_completed_then_empty_prompt(responder, cx, options)
        }
        _ => Err(Error::invalid_params().data("unexpected turn script")),
    }
}

pub(crate) fn handle_exit_prompt(
    responder: Responder<PromptResponse>,
    cx: ConnectionTo<Client>,
) -> Result<()> {
    send_updates(&cx, &[message_chunk("Working before exit.")])?;
    cx.clone().spawn(async move {
        let _pending = responder;
        tokio::time::sleep(EXIT_DELAY).await;
        std::process::exit(0);
    })
}

pub(crate) fn handle_exit_permission_prompt(
    responder: Responder<PromptResponse>,
    cx: ConnectionTo<Client>,
    options: &ScriptOptions,
) -> Result<()> {
    send_updates(&cx, &[message_chunk(EXIT_PERMISSION_CHUNK)])?;
    let exit_cx = cx.clone();
    exit_cx.spawn(async move {
        tokio::time::sleep(EXIT_DELAY).await;
        std::process::exit(0);
    })?;
    let request = permission_request_for(options, ToolKind::Execute, FULL_TOOL_TITLE);
    let task_cx = cx.clone();
    cx.spawn(async move {
        let _result = request_permission_result(request, task_cx).await;
        let _pending = responder;
        Ok(())
    })
}

fn handle_end_turn(responder: Responder<PromptResponse>, cx: ConnectionTo<Client>) -> Result<()> {
    handle_simple_prompt(
        responder,
        cx,
        &[message_chunk("Done.")],
        StopReason::EndTurn,
    )
}

fn handle_reasoning_prompt(
    responder: Responder<PromptResponse>,
    cx: ConnectionTo<Client>,
) -> Result<()> {
    let updates = [
        thought_chunk("Thinking "),
        thought_chunk("through the turn."),
        message_chunk("Done."),
    ];
    handle_simple_prompt(responder, cx, &updates, StopReason::EndTurn)
}

fn handle_legacy_prompt(
    responder: Responder<PromptResponse>,
    cx: ConnectionTo<Client>,
    options: &ScriptOptions,
) -> Result<()> {
    send_updates(
        &cx,
        &[
            message_chunk(FIRST_CHUNK),
            SessionUpdate::ToolCall(ToolCall::new(TOOL_CALL_ID, TOOL_TITLE).kind(ToolKind::Read)),
            tool_status_update(TOOL_CALL_ID, ToolCallStatus::InProgress),
        ],
    )?;
    request_permission_after(
        cx,
        permission_request_for(options, ToolKind::Read, TOOL_TITLE),
        responder,
        options,
        move |task_cx, responder, choice, cancelled| {
            send_updates(
                &task_cx,
                &[message_chunk(&format!("{FINAL_PREFIX}{choice}"))],
            )?;
            let reason = if cancelled {
                StopReason::Cancelled
            } else {
                StopReason::EndTurn
            };
            responder.respond(PromptResponse::new(reason))
        },
    )
}

fn handle_full_prompt(
    responder: Responder<PromptResponse>,
    cx: ConnectionTo<Client>,
    options: &ScriptOptions,
) -> Result<()> {
    let updates = build_full_early_updates(options);
    send_updates(&cx, &updates)?;
    send_raw_early_updates(&cx, options)?;
    if let Some(raw) = raw_permission_text(options)? {
        let tool_call = from_str::<Value>(&raw)
            .map_err(|_| Error::invalid_params().data("bad raw permission json"))?;
        request_raw_permission_after(cx, tool_call, responder, options, finish_full_prompt)
    } else {
        request_permission_after(
            cx,
            permission_request_for(options, ToolKind::Execute, FULL_TOOL_TITLE),
            responder,
            options,
            finish_full_prompt,
        )
    }
}

fn raw_permission_text(options: &ScriptOptions) -> Result<Option<String>> {
    if let Some(raw) = &options.raw_permission_tool_call {
        return Ok(Some(raw.clone()));
    }
    let Some(path) = &options.raw_permission_tool_call_file else {
        return Ok(None);
    };
    std::fs::read_to_string(path)
        .map(Some)
        .map_err(|_| Error::invalid_params().data("raw permission file read failed"))
}

fn build_full_tool_call(options: &ScriptOptions) -> ToolCall {
    let title = options
        .tool_call_title
        .clone()
        .unwrap_or_else(|| FULL_TOOL_TITLE.to_owned());
    let mut tool_call = ToolCall::new(TOOL_CALL_ID, title)
        .status(ToolCallStatus::Pending)
        .raw_input(json!({
            "command": FULL_TOOL_COMMAND,
        }));
    if !options.tool_call_no_kind {
        tool_call = tool_call.kind(options.tool_call_kind.unwrap_or(ToolKind::Execute));
    }
    if !options.tool_call_locations.is_empty() {
        let locations: Vec<ToolCallLocation> = options
            .tool_call_locations
            .iter()
            .map(|path| ToolCallLocation::new(path.as_str()))
            .collect();
        tool_call = tool_call.locations(locations);
    }
    tool_call
}

fn build_full_early_updates(options: &ScriptOptions) -> Vec<SessionUpdate> {
    let mut updates = vec![
        message_chunk(FULL_FIRST_CHUNK),
        message_chunk(FULL_SECOND_CHUNK),
        SessionUpdate::ToolCall(build_full_tool_call(options)),
        tool_status_update(TOOL_CALL_ID, ToolCallStatus::InProgress),
    ];
    if !options.permission_earlier_paths.is_empty() {
        let content: Vec<ToolCallContent> = options
            .permission_earlier_paths
            .iter()
            .map(|path| ToolCallContent::Diff(Diff::new(path.as_str(), "scripted diff")))
            .collect();
        updates.push(SessionUpdate::ToolCallUpdate(ToolCallUpdate::new(
            ToolCallId::new(TOOL_CALL_ID),
            ToolCallUpdateFields::new().content(content),
        )));
    }
    if options.earlier_unknown_content {
        updates.push(SessionUpdate::ToolCallUpdate(ToolCallUpdate::new(
            ToolCallId::new(TOOL_CALL_ID),
            ToolCallUpdateFields::new().content(vec![ToolCallContent::Terminal(Terminal::new(
                "scripted-terminal",
            ))]),
        )));
    }
    updates
}

fn send_raw_early_updates(cx: &ConnectionTo<Client>, options: &ScriptOptions) -> Result<()> {
    for raw in &options.raw_early_updates {
        let value = from_str::<Value>(raw)
            .map_err(|_| Error::invalid_params().data("bad raw update json"))?;
        cx.send_notification(UntypedMessage::new("session/update", value)?)?;
    }
    Ok(())
}

fn finish_full_prompt(
    task_cx: ConnectionTo<Client>,
    responder: Responder<PromptResponse>,
    choice: String,
    cancelled: bool,
) -> Result<()> {
    send_updates(
        &task_cx,
        &[
            SessionUpdate::ToolCallUpdate(ToolCallUpdate::new(
                ToolCallId::new(TOOL_CALL_ID),
                ToolCallUpdateFields::new()
                    .status(ToolCallStatus::Completed)
                    .content(vec![ToolCallContent::Content(Content::new(
                        ContentBlock::Text(TextContent::new(FULL_TOOL_OUTPUT)),
                    ))]),
            )),
            message_chunk_with_id(&format!("{FINAL_PREFIX}{choice}"), PERMISSION_MESSAGE_ID),
            message_chunk_with_id(FULL_FINAL_CHUNK, FINAL_MESSAGE_ID),
        ],
    )?;
    let reason = if cancelled {
        StopReason::Cancelled
    } else {
        StopReason::EndTurn
    };
    responder.respond(PromptResponse::new(reason))
}

fn handle_simple_prompt(
    responder: Responder<PromptResponse>,
    cx: ConnectionTo<Client>,
    updates: &[SessionUpdate],
    stop_reason: StopReason,
) -> Result<()> {
    send_updates(&cx, updates)?;
    responder.respond(PromptResponse::new(stop_reason))
}

fn handle_stream_text_prompt(
    responder: Responder<PromptResponse>,
    cx: ConnectionTo<Client>,
    options: &ScriptOptions,
) -> Result<()> {
    if options.stream_first_block {
        send_updates(&cx, &[message_chunk(STREAM_FIRST_BLOCK)])?;
    }
    let part = "a".repeat(options.stream_part_bytes);
    for _ in 0..options.stream_parts {
        cx.send_notification(SessionNotification::new(
            current_session_id(),
            message_chunk(&part),
        ))?;
    }
    responder.respond(PromptResponse::new(StopReason::EndTurn))
}

fn handle_stop_prompt(
    responder: Responder<PromptResponse>,
    cx: ConnectionTo<Client>,
    stop_reason: StopReason,
) -> Result<()> {
    handle_simple_prompt(responder, cx, &[message_chunk("Stopping.")], stop_reason)
}

fn handle_plan_prompt(
    responder: Responder<PromptResponse>,
    cx: ConnectionTo<Client>,
) -> Result<()> {
    let updates = [
        SessionUpdate::Plan(Plan::new(vec![
            PlanEntry::new(
                "First step",
                PlanEntryPriority::High,
                PlanEntryStatus::Pending,
            ),
            PlanEntry::new(
                "Second step",
                PlanEntryPriority::Medium,
                PlanEntryStatus::Completed,
            ),
        ])),
        SessionUpdate::PlanUpdate(PlanUpdate::new(PlanUpdateContent::items(
            "scripted-plan",
            vec![PlanEntry::new(
                "Running step",
                PlanEntryPriority::High,
                PlanEntryStatus::InProgress,
            )],
        ))),
        SessionUpdate::PlanUpdate(PlanUpdate::new(PlanUpdateContent::Markdown(
            PlanMarkdown::new("proposed-plan", "# Scripted plan"),
        ))),
        SessionUpdate::PlanRemoved(PlanRemoved::new("proposed-plan")),
    ];
    handle_simple_prompt(responder, cx, &updates, StopReason::EndTurn)
}

fn handle_tool_failure_prompt(
    responder: Responder<PromptResponse>,
    cx: ConnectionTo<Client>,
) -> Result<()> {
    let updates = [
        SessionUpdate::ToolCall(
            ToolCall::new(TOOL_CALL_ID, FULL_TOOL_TITLE)
                .kind(ToolKind::Execute)
                .status(ToolCallStatus::InProgress),
        ),
        SessionUpdate::ToolCallUpdate(ToolCallUpdate::new(
            ToolCallId::new(TOOL_CALL_ID),
            ToolCallUpdateFields::new()
                .status(ToolCallStatus::Failed)
                .content(vec![ToolCallContent::Content(Content::new(
                    ContentBlock::Text(TextContent::new("tool failed")),
                ))]),
        )),
    ];
    handle_simple_prompt(responder, cx, &updates, StopReason::EndTurn)
}

async fn request_permission_result(
    request: RequestPermissionRequest,
    cx: ConnectionTo<Client>,
) -> Result<RequestPermissionOutcome> {
    let response = cx.send_request(request).block_task().await?;
    Ok(response.outcome)
}

fn handle_answer_then_exit(
    responder: Responder<PromptResponse>,
    cx: ConnectionTo<Client>,
    options: &ScriptOptions,
) -> Result<()> {
    if options.exit_on_prompt.is_none() {
        send_updates(&cx, &[message_chunk(ANSWER_THEN_EXIT_CHUNK)])?;
        responder.respond(PromptResponse::new(StopReason::EndTurn))?;
        return cx.spawn(async move {
            tokio::time::sleep(EXIT_DELAY).await;
            std::process::exit(0);
        });
    }
    handle_simple_prompt(
        responder,
        cx,
        &[message_chunk(ANSWER_THEN_EXIT_CHUNK)],
        StopReason::EndTurn,
    )
}

fn handle_ask_then_end(
    responder: Responder<PromptResponse>,
    cx: ConnectionTo<Client>,
    options: &ScriptOptions,
) -> Result<()> {
    send_updates(&cx, &[message_chunk(ASK_THEN_END_CHUNK)])?;
    let request = permission_request_for(options, ToolKind::Execute, FULL_TOOL_TITLE);
    let request_cx = cx.clone();
    cx.clone().spawn(async move {
        let _result = request_permission_result(request, request_cx).await;
        Ok(())
    })?;
    cx.spawn(async move {
        tokio::time::sleep(ASK_THEN_END_DELAY).await;
        responder.respond(PromptResponse::new(StopReason::EndTurn))
    })
}

fn handle_wait_cancel(
    responder: Responder<PromptResponse>,
    cx: ConnectionTo<Client>,
    options: &ScriptOptions,
) -> Result<()> {
    send_updates(&cx, &[message_chunk(WAIT_CANCEL_CHUNK)])?;
    let ignore = options.ignore_cancel;
    cx.spawn(async move {
        if ignore {
            let _pending = responder;
            std::future::pending::<()>().await;
            return Ok(());
        }
        while !CANCEL_RECEIVED.load(Ordering::SeqCst) {
            tokio::time::sleep(WAIT_CANCEL_POLL).await;
        }
        responder.respond(PromptResponse::new(StopReason::Cancelled))
    })
}
