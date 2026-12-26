//! Extra turn scripts and version 2 handshake helper for tests.

use std::time::Duration;

use agent_client_protocol::v1::schema::{
    Content, ContentBlock, PlanEntry, PlanEntryPriority, PlanEntryStatus, PlanMarkdown, PlanUpdate,
    PlanUpdateContent, PromptResponse, SessionUpdate, StopReason, TextContent, ToolCall,
    ToolCallContent, ToolCallId, ToolCallStatus, ToolCallUpdate, ToolCallUpdateFields, ToolKind,
};
use agent_client_protocol::v1::{ConnectionTo, Dispatch, Responder};
use agent_client_protocol::{Client, Handled, Result, UntypedMessage};
use serde_json::json;

use crate::log_request;
use crate::options::ScriptOptions;
use crate::session_calls::wait_for_path;
use crate::updates::{message_chunk, send_updates, thought_chunk};

const VERSION_TWO_NUMBER: u64 = 2;
const INITIALIZE_METHOD: &str = "initialize";
const AGENT_NAME: &str = "raktar-fake-agent";
const HELD_FIRST_BLOCK: &str = "First block.\n\n";
const HELD_PARTIAL_TAIL: &str = "Partial text without block end";
const HELD_PLAN_ID: &str = "held-plan";
const HELD_PLAN_STEP: &str = "Step while text is held";
const HELD_PROPOSED_PLAN_ID: &str = "held-proposed-plan";
const HELD_PROPOSED_PLAN_TEXT: &str = "Proposed plan text without block end";
const HELD_TOOL_ID: &str = "held-tool";
const HELD_TOOL_TITLE: &str = "Tool while text is held";
const HELD_TOOL_OUTPUT: &str = "Tool output while text is held.";
const THOUGHT_FIRST_BLOCK: &str = "First thought.\n\n";
const THOUGHT_SECOND_BLOCK: &str = "Second thought.\n\nTail thought";
const CANCELLED_EXIT_DELAY: Duration = Duration::from_millis(200);

pub(crate) async fn maybe_handle_version_2_initialize(
    dispatch: Dispatch<UntypedMessage, UntypedMessage>,
    options: &ScriptOptions,
) -> Result<Handled<Dispatch<UntypedMessage, UntypedMessage>>> {
    if !options.initialize_version_2 {
        return Ok(Handled::No {
            message: dispatch,
            retry: false,
        });
    }
    match dispatch {
        Dispatch::Request(request, responder) if request.method == INITIALIZE_METHOD => {
            log_request(options, INITIALIZE_METHOD);
            let reply = json!({
                "protocolVersion": VERSION_TWO_NUMBER,
                "info": {
                    "name": AGENT_NAME,
                    "version": env!("CARGO_PKG_VERSION"),
                },
            });
            responder.respond(reply)?;
            Ok(Handled::Yes)
        }
        other => Ok(Handled::No {
            message: other,
            retry: false,
        }),
    }
}

pub(crate) fn handle_hold_text_with_plan_and_tool(
    responder: Responder<PromptResponse>,
    cx: ConnectionTo<Client>,
    options: &ScriptOptions,
) -> Result<()> {
    let updates = [
        SessionUpdate::PlanUpdate(PlanUpdate::new(PlanUpdateContent::items(
            HELD_PLAN_ID,
            vec![PlanEntry::new(
                HELD_PLAN_STEP,
                PlanEntryPriority::High,
                PlanEntryStatus::InProgress,
            )],
        ))),
        SessionUpdate::PlanUpdate(PlanUpdate::new(PlanUpdateContent::Markdown(
            PlanMarkdown::new(HELD_PROPOSED_PLAN_ID, HELD_PROPOSED_PLAN_TEXT),
        ))),
        SessionUpdate::ToolCall(
            ToolCall::new(HELD_TOOL_ID, HELD_TOOL_TITLE)
                .kind(ToolKind::Execute)
                .status(ToolCallStatus::InProgress),
        ),
        SessionUpdate::ToolCallUpdate(ToolCallUpdate::new(
            ToolCallId::new(HELD_TOOL_ID),
            ToolCallUpdateFields::new().content(vec![ToolCallContent::Content(Content::new(
                ContentBlock::Text(TextContent::new(HELD_TOOL_OUTPUT)),
            ))]),
        )),
        message_chunk(HELD_FIRST_BLOCK),
        message_chunk(HELD_PARTIAL_TAIL),
    ];
    send_updates(&cx, &updates)?;
    let end_wait = options.stream_end_wait_for.clone();
    cx.spawn(async move {
        if let Some(path) = end_wait {
            wait_for_path(&path).await?;
        }
        responder.respond(PromptResponse::new(StopReason::EndTurn))
    })
}

pub(crate) fn handle_stream_two_thought_blocks(
    responder: Responder<PromptResponse>,
    cx: ConnectionTo<Client>,
    options: &ScriptOptions,
) -> Result<()> {
    send_updates(&cx, &[thought_chunk(THOUGHT_FIRST_BLOCK)])?;
    let second_wait = options.stream_second_wait_for.clone();
    let end_wait = options.stream_end_wait_for.clone();
    let task_cx = cx.clone();
    cx.spawn(async move {
        if let Some(path) = second_wait {
            wait_for_path(&path).await?;
        }
        send_updates(&task_cx, &[thought_chunk(THOUGHT_SECOND_BLOCK)])?;
        if let Some(path) = end_wait {
            wait_for_path(&path).await?;
        }
        responder.respond(PromptResponse::new(StopReason::EndTurn))
    })
}

pub(crate) fn handle_cancelled_then_exit(
    responder: Responder<PromptResponse>,
    cx: ConnectionTo<Client>,
) -> Result<()> {
    responder.respond(PromptResponse::new(StopReason::Cancelled))?;
    cx.spawn(async move {
        tokio::time::sleep(CANCELLED_EXIT_DELAY).await;
        std::process::exit(0);
    })
}
