mod options;

use agent_client_protocol::v1::schema::{
    AgentCapabilities, AuthMethod, AuthMethodAgent, ContentBlock, ContentChunk,
    DeleteSessionRequest, DeleteSessionResponse, Implementation, InitializeRequest,
    InitializeResponse, LoadSessionRequest, LoadSessionResponse, NewSessionRequest,
    NewSessionResponse, PermissionOption, PermissionOptionKind, PromptRequest, PromptResponse,
    RequestPermissionOutcome, RequestPermissionRequest, SessionCapabilities,
    SessionDeleteCapabilities, SessionNotification, SessionUpdate, StopReason, TextContent,
    ToolCall, ToolCallId, ToolCallStatus, ToolCallUpdate, ToolCallUpdateFields, ToolKind,
};
use agent_client_protocol::v1::{ConnectionTo, Responder};
use agent_client_protocol::{Agent, Client, Error, Result, Stdio};

use options::ScriptOptions;

const SESSION_ID: &str = "scripted-session";
const TOOL_CALL_ID: &str = "scripted-tool";
const ALLOW_OPTION_ID: &str = "allow-once";
const REJECT_OPTION_ID: &str = "reject-once";
const SIGN_IN_METHOD_ID: &str = "sign-in";
const TOOL_TITLE: &str = "Scripted tool call";
const FIRST_CHUNK: &str = "Running the scripted tool.";
const FINAL_PREFIX: &str = "Permission choice: ";

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let options = ScriptOptions::from_args(std::env::args().skip(1))
        .map_err(|message| Error::invalid_params().data(message))?;
    let initialize_options = options.clone();
    let new_session_options = options.clone();
    let load_options = options.clone();
    let delete_options = options;
    Agent
        .v1()
        .name("raktar-fake-agent")
        .on_receive_request(
            async move |initialize: InitializeRequest, responder, _cx| {
                handle_initialize(initialize, responder, &initialize_options).await
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |request: NewSessionRequest, responder, _cx| {
                handle_new_session(request, responder, &new_session_options)
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |request: LoadSessionRequest, responder, _cx| {
                handle_load_session(request, responder, &load_options)
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |request: DeleteSessionRequest, responder, _cx| {
                handle_delete_session(request, responder, &delete_options)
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

async fn handle_initialize(
    initialize: InitializeRequest,
    responder: Responder<InitializeResponse>,
    options: &ScriptOptions,
) -> Result<()> {
    if let Some(delay) = options.slow_handshake {
        tokio::time::sleep(delay).await;
    }
    let mut session = SessionCapabilities::new();
    if options.delete_session {
        session = session.delete(SessionDeleteCapabilities::new());
    }
    let capabilities = AgentCapabilities::new()
        .load_session(options.load_session)
        .session_capabilities(session);
    let auth_methods = match &options.sign_in_method {
        Some(name) => vec![AuthMethod::Agent(AuthMethodAgent::new(
            SIGN_IN_METHOD_ID,
            name.clone(),
        ))],
        None => Vec::new(),
    };
    responder.respond(
        InitializeResponse::new(initialize.protocol_version)
            .agent_capabilities(capabilities)
            .auth_methods(auth_methods)
            .agent_info(Implementation::new(
                "raktar-fake-agent",
                env!("CARGO_PKG_VERSION"),
            )),
    )
}

fn handle_new_session(
    _request: NewSessionRequest,
    responder: Responder<NewSessionResponse>,
    options: &ScriptOptions,
) -> Result<()> {
    if options.sign_in_method.is_some() {
        return responder.respond_with_error(Error::auth_required());
    }
    responder
        .respond(NewSessionResponse::new(SESSION_ID).config_options(options.model_config_options()))
}

fn handle_load_session(
    _request: LoadSessionRequest,
    responder: Responder<LoadSessionResponse>,
    options: &ScriptOptions,
) -> Result<()> {
    if !options.load_session {
        return responder.respond_with_error(Error::method_not_found());
    }
    if options.sign_in_method.is_some() {
        return responder.respond_with_error(Error::auth_required());
    }
    responder.respond(LoadSessionResponse::new().config_options(options.model_config_options()))
}

fn handle_delete_session(
    _request: DeleteSessionRequest,
    responder: Responder<DeleteSessionResponse>,
    options: &ScriptOptions,
) -> Result<()> {
    if !options.delete_session {
        return responder.respond_with_error(Error::method_not_found());
    }
    responder.respond(DeleteSessionResponse::new())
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
