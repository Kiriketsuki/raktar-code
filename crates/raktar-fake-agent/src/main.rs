use agent_client_protocol::v1::schema::{
    AgentCapabilities, ContentBlock, ContentChunk, Implementation, InitializeRequest,
    InitializeResponse, NewSessionRequest, NewSessionResponse, PermissionOption,
    PermissionOptionKind, PromptRequest, PromptResponse, RequestPermissionOutcome,
    RequestPermissionRequest, SessionNotification, SessionUpdate, StopReason, TextContent,
    ToolCall, ToolCallId, ToolCallStatus, ToolCallUpdate, ToolCallUpdateFields, ToolKind,
};
use agent_client_protocol::v1::{ConnectionTo, Responder};
use agent_client_protocol::{Agent, Client, Result, Stdio};

const SESSION_ID: &str = "scripted-session";
const TOOL_CALL_ID: &str = "scripted-tool";
const ALLOW_OPTION_ID: &str = "allow-once";
const REJECT_OPTION_ID: &str = "reject-once";
const TOOL_TITLE: &str = "Scripted tool call";
const FIRST_CHUNK: &str = "Running the scripted tool.";
const FINAL_PREFIX: &str = "Permission choice: ";

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    Agent
        .v1()
        .name("raktar-fake-agent")
        .on_receive_request(
            async move |initialize: InitializeRequest, responder, _cx| {
                responder.respond(
                    InitializeResponse::new(initialize.protocol_version)
                        .agent_capabilities(AgentCapabilities::new())
                        .agent_info(Implementation::new(
                            "raktar-fake-agent",
                            env!("CARGO_PKG_VERSION"),
                        )),
                )
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |_request: NewSessionRequest, responder, _cx| {
                responder.respond(NewSessionResponse::new(SESSION_ID))
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |_prompt: PromptRequest, responder, cx| handle_prompt(responder, cx),
            agent_client_protocol::on_receive_request!(),
        )
        .connect_to(Stdio::new())
        .await
}

fn handle_prompt(responder: Responder<PromptResponse>, cx: ConnectionTo<Client>) -> Result<()> {
    cx.send_notification(SessionNotification::new(
        SESSION_ID,
        SessionUpdate::AgentMessageChunk(ContentChunk::new(ContentBlock::Text(TextContent::new(
            FIRST_CHUNK,
        )))),
    ))?;
    let tool_call_id = ToolCallId::new(TOOL_CALL_ID);
    cx.send_notification(SessionNotification::new(
        SESSION_ID,
        SessionUpdate::ToolCall(
            ToolCall::new(tool_call_id.clone(), TOOL_TITLE).kind(ToolKind::Read),
        ),
    ))?;
    cx.send_notification(SessionNotification::new(
        SESSION_ID,
        SessionUpdate::ToolCallUpdate(ToolCallUpdate::new(
            tool_call_id.clone(),
            ToolCallUpdateFields::new().status(ToolCallStatus::InProgress),
        )),
    ))?;

    let permission_tool_call = ToolCallUpdate::new(
        tool_call_id,
        ToolCallUpdateFields::new()
            .title(TOOL_TITLE)
            .kind(ToolKind::Read)
            .status(ToolCallStatus::Pending),
    );
    let permission_request = RequestPermissionRequest::new(
        SESSION_ID,
        permission_tool_call,
        vec![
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
        ],
    );

    let task_cx = cx.clone();
    cx.spawn(async move {
        let permission = task_cx
            .send_request(permission_request)
            .block_task()
            .await?;
        let choice = match permission.outcome {
            RequestPermissionOutcome::Selected(selected) => selected.option_id.to_string(),
            RequestPermissionOutcome::Cancelled => "cancelled".to_owned(),
            _ => "unknown".to_owned(),
        };
        task_cx.send_notification(SessionNotification::new(
            SESSION_ID,
            SessionUpdate::AgentMessageChunk(ContentChunk::new(ContentBlock::Text(
                TextContent::new(format!("{FINAL_PREFIX}{choice}")),
            ))),
        ))?;
        responder.respond(PromptResponse::new(StopReason::EndTurn))
    })
}
