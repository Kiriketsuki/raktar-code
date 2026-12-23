mod options;

use std::time::Duration;

use agent_client_protocol::v1::schema::{
    AgentCapabilities, AuthMethod, AuthMethodAgent, ConfigOptionUpdate, Content, ContentBlock,
    ContentChunk, DeleteSessionRequest, DeleteSessionResponse, Implementation, InitializeRequest,
    InitializeResponse, LoadSessionRequest, LoadSessionResponse, MessageId, NewSessionRequest,
    NewSessionResponse, PermissionOption, PermissionOptionKind, Plan, PlanEntry, PlanEntryPriority,
    PlanEntryStatus, PlanMarkdown, PlanRemoved, PlanUpdate, PlanUpdateContent, PromptRequest,
    PromptResponse, RequestPermissionOutcome, RequestPermissionRequest, SessionCapabilities,
    SessionDeleteCapabilities, SessionNotification, SessionUpdate, SetSessionConfigOptionRequest,
    SetSessionConfigOptionResponse, SetSessionModeRequest, SetSessionModeResponse, StopReason,
    TextContent, ToolCall, ToolCallContent, ToolCallId, ToolCallStatus, ToolCallUpdate,
    ToolCallUpdateFields, ToolKind,
};
use agent_client_protocol::v1::{ConnectionTo, Responder};
use agent_client_protocol::{Agent, Client, ConnectTo, Error, ErrorCode, Result, Stdio};

use options::{ScriptOptions, TurnScript};

const SESSION_ID: &str = "scripted-session";
const TOOL_CALL_ID: &str = "scripted-tool";
const ALLOW_OPTION_ID: &str = "allow-once";
const REJECT_OPTION_ID: &str = "reject-once";
const SIGN_IN_METHOD_ID: &str = "sign-in";
const TOOL_TITLE: &str = "Scripted tool call";
const FIRST_CHUNK: &str = "Running the scripted tool.";
const FINAL_PREFIX: &str = "Permission choice: ";
const FULL_FIRST_CHUNK: &str = "Stream";
const FULL_SECOND_CHUNK: &str = "ing text.";
const FULL_TOOL_TITLE: &str = "Run scripted tool";
const FULL_TOOL_INPUT: &str = "echo hello";
const FULL_TOOL_OUTPUT: &str = "hello";
const FULL_FINAL_CHUNK: &str = "Done.";
const PERMISSION_MESSAGE_ID: &str = "permission-choice";
const FINAL_MESSAGE_ID: &str = "final";
const EXIT_DELAY: Duration = Duration::from_millis(50);
const PROMPT_ERROR_MESSAGE: &str = "The scripted prompt failed.";

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let options = ScriptOptions::from_args(std::env::args().skip(1))
        .map_err(|message| Error::invalid_params().data(message))?;
    if let Some(path) = &options.run_counter {
        append_run_counter(path).map_err(|_| Error::invalid_params().data("run counter failed"))?;
    }
    build_agent(options).connect_to(Stdio::new()).await
}

fn append_run_counter(path: &str) -> Result<(), std::io::Error> {
    use std::io::Write;
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    writeln!(file, "run")
}

macro_rules! on_request {
    ($builder:expr, $request:ty, $handler:ident, $options:expr) => {{
        let handler_options = $options;
        $builder.on_receive_request(
            async move |request: $request, responder, cx| {
                $handler(request, responder, cx, &handler_options).await
            },
            agent_client_protocol::on_receive_request!(),
        )
    }};
}

fn build_agent(options: ScriptOptions) -> impl ConnectTo<Client> {
    let agent = Agent.v1().name("raktar-fake-agent");
    let agent = on_request!(agent, InitializeRequest, handle_initialize, options.clone());
    let agent = on_request!(
        agent,
        NewSessionRequest,
        handle_new_session,
        options.clone()
    );
    let agent = on_request!(
        agent,
        LoadSessionRequest,
        handle_load_session,
        options.clone()
    );
    let agent = on_request!(
        agent,
        DeleteSessionRequest,
        handle_delete_session,
        options.clone()
    );
    let agent = on_request!(
        agent,
        SetSessionConfigOptionRequest,
        handle_set_config,
        options.clone()
    );
    let agent = on_request!(
        agent,
        SetSessionModeRequest,
        handle_set_mode,
        options.clone()
    );
    on_request!(agent, PromptRequest, handle_prompt, options)
}

async fn handle_set_config(
    _request: SetSessionConfigOptionRequest,
    responder: Responder<SetSessionConfigOptionResponse>,
    _cx: ConnectionTo<Client>,
    options: &ScriptOptions,
) -> Result<()> {
    responder.respond(SetSessionConfigOptionResponse::new(
        options.model_config_options().unwrap_or_default(),
    ))
}

async fn handle_set_mode(
    _request: SetSessionModeRequest,
    responder: Responder<SetSessionModeResponse>,
    _cx: ConnectionTo<Client>,
    _options: &ScriptOptions,
) -> Result<()> {
    responder.respond(SetSessionModeResponse::new())
}

async fn handle_initialize(
    initialize: InitializeRequest,
    responder: Responder<InitializeResponse>,
    _cx: ConnectionTo<Client>,
    options: &ScriptOptions,
) -> Result<()> {
    if let Some(delay) = options.slow_handshake {
        tokio::time::sleep(delay).await;
    }
    if options.strict_ready_check && !ready_check_capabilities_ok(&initialize) {
        return responder.respond_with_error(
            Error::invalid_params().data("ready check capabilities are wrong"),
        );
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

async fn handle_new_session(
    request: NewSessionRequest,
    responder: Responder<NewSessionResponse>,
    cx: ConnectionTo<Client>,
    options: &ScriptOptions,
) -> Result<()> {
    if options.sign_in_method.is_some() {
        return responder.respond_with_error(Error::auth_required());
    }
    if options.fail_session {
        return responder.respond_with_error(Error::new(
            ErrorCode::INTERNAL_ERROR,
            "scripted session failure",
        ));
    }
    if options.strict_ready_check && !request.mcp_servers.is_empty() {
        return responder
            .respond_with_error(Error::invalid_params().data("ready check passed a tool server"));
    }
    if options.early_model_update {
        send_model_update(&cx, options)?;
    }
    responder.respond(
        NewSessionResponse::new(SESSION_ID).config_options(options.model_config_options()),
    )?;
    if options.early_model_update {
        return Ok(());
    }
    schedule_model_update(cx, options)
}

fn ready_check_capabilities_ok(initialize: &InitializeRequest) -> bool {
    let capabilities = &initialize.client_capabilities;
    !capabilities.fs.read_text_file && !capabilities.fs.write_text_file && !capabilities.terminal
}

fn schedule_model_update(cx: ConnectionTo<Client>, options: &ScriptOptions) -> Result<()> {
    let Some(config_options) = options.update_model_config_options() else {
        return Ok(());
    };
    let delay = options.model_update_delay.unwrap_or_default();
    let session_id = options
        .update_session_id
        .clone()
        .unwrap_or_else(|| SESSION_ID.to_owned());
    let task_cx = cx.clone();
    cx.spawn(async move {
        tokio::time::sleep(delay).await;
        let update = SessionUpdate::ConfigOptionUpdate(ConfigOptionUpdate::new(config_options));
        task_cx.send_notification(SessionNotification::new(session_id, update))
    })
}

fn send_model_update(cx: &ConnectionTo<Client>, options: &ScriptOptions) -> Result<()> {
    let Some(config_options) = options.update_model_config_options() else {
        return Ok(());
    };
    let session_id = options
        .update_session_id
        .clone()
        .unwrap_or_else(|| SESSION_ID.to_owned());
    let update = SessionUpdate::ConfigOptionUpdate(ConfigOptionUpdate::new(config_options));
    cx.send_notification(SessionNotification::new(session_id, update))
}

async fn handle_load_session(
    _request: LoadSessionRequest,
    responder: Responder<LoadSessionResponse>,
    _cx: ConnectionTo<Client>,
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

async fn handle_delete_session(
    _request: DeleteSessionRequest,
    responder: Responder<DeleteSessionResponse>,
    _cx: ConnectionTo<Client>,
    options: &ScriptOptions,
) -> Result<()> {
    if !options.delete_session {
        return responder.respond_with_error(Error::method_not_found());
    }
    if let Some(path) = &options.delete_marker
        && std::fs::write(path, b"deleted").is_err()
    {
        return responder.respond_with_error(Error::invalid_params().data("delete marker failed"));
    }
    responder.respond(DeleteSessionResponse::new())
}

async fn handle_prompt(
    _request: PromptRequest,
    responder: Responder<PromptResponse>,
    cx: ConnectionTo<Client>,
    options: &ScriptOptions,
) -> Result<()> {
    match options.turn_script {
        TurnScript::Legacy => handle_legacy_prompt(responder, cx),
        TurnScript::Full => handle_full_prompt(responder, cx),
        TurnScript::EndTurn => handle_simple_prompt(
            responder,
            cx,
            &[message_chunk("Done.")],
            StopReason::EndTurn,
        ),
        TurnScript::Reasoning => handle_simple_prompt(
            responder,
            cx,
            &[
                thought_chunk("Thinking "),
                thought_chunk("through the turn."),
                message_chunk("Done."),
            ],
            StopReason::EndTurn,
        ),
        TurnScript::Plan => handle_plan_prompt(responder, cx),
        TurnScript::ToolFailure => handle_tool_failure_prompt(responder, cx),
        TurnScript::ExitDuringTurn => handle_exit_prompt(responder, cx),
        TurnScript::MaxTokens => handle_stop_prompt(responder, cx, StopReason::MaxTokens),
        TurnScript::MaxTurnRequests => {
            handle_stop_prompt(responder, cx, StopReason::MaxTurnRequests)
        }
        TurnScript::Refusal => handle_stop_prompt(responder, cx, StopReason::Refusal),
        TurnScript::Cancelled => handle_stop_prompt(responder, cx, StopReason::Cancelled),
        TurnScript::PromptError => responder
            .respond_with_error(Error::new(ErrorCode::INTERNAL_ERROR, PROMPT_ERROR_MESSAGE)),
    }
}

fn handle_legacy_prompt(
    responder: Responder<PromptResponse>,
    cx: ConnectionTo<Client>,
) -> Result<()> {
    send_updates(
        &cx,
        &[
            message_chunk(FIRST_CHUNK),
            SessionUpdate::ToolCall(ToolCall::new(TOOL_CALL_ID, TOOL_TITLE).kind(ToolKind::Read)),
            tool_status_update(TOOL_CALL_ID, ToolCallStatus::InProgress),
        ],
    )?;
    request_permission_after(cx, legacy_permission_request(), move |task_cx, choice| {
        send_updates(
            &task_cx,
            &[message_chunk(&format!("{FINAL_PREFIX}{choice}"))],
        )?;
        responder.respond(PromptResponse::new(StopReason::EndTurn))
    })
}

fn handle_full_prompt(
    responder: Responder<PromptResponse>,
    cx: ConnectionTo<Client>,
) -> Result<()> {
    let updates = [
        message_chunk(FULL_FIRST_CHUNK),
        message_chunk(FULL_SECOND_CHUNK),
        SessionUpdate::ToolCall(
            ToolCall::new(TOOL_CALL_ID, FULL_TOOL_TITLE)
                .kind(ToolKind::Execute)
                .status(ToolCallStatus::Pending)
                .raw_input(FULL_TOOL_INPUT),
        ),
        tool_status_update(TOOL_CALL_ID, ToolCallStatus::InProgress),
    ];
    send_updates(&cx, &updates)?;
    request_permission_after(cx, full_permission_request(), move |task_cx, choice| {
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
        responder.respond(PromptResponse::new(StopReason::EndTurn))
    })
}

fn request_permission_after(
    cx: ConnectionTo<Client>,
    permission_request: RequestPermissionRequest,
    after: impl FnOnce(ConnectionTo<Client>, String) -> Result<()> + Send + 'static,
) -> Result<()> {
    let task_cx = cx.clone();
    cx.spawn(async move {
        let permission = task_cx
            .clone()
            .send_request(permission_request)
            .block_task()
            .await?;
        let choice = permission_choice(&permission.outcome);
        after(task_cx, choice)
    })
}

fn permission_choice(outcome: &RequestPermissionOutcome) -> String {
    match outcome {
        RequestPermissionOutcome::Selected(selected) => selected.option_id.to_string(),
        RequestPermissionOutcome::Cancelled => "cancelled".to_owned(),
        _ => "unknown".to_owned(),
    }
}

fn legacy_permission_request() -> RequestPermissionRequest {
    permission_request(ToolKind::Read, TOOL_TITLE)
}

fn full_permission_request() -> RequestPermissionRequest {
    permission_request(ToolKind::Execute, FULL_TOOL_TITLE)
}

fn permission_request(kind: ToolKind, title: &str) -> RequestPermissionRequest {
    let tool_call = ToolCallUpdate::new(
        ToolCallId::new(TOOL_CALL_ID),
        ToolCallUpdateFields::new()
            .title(title)
            .kind(kind)
            .status(ToolCallStatus::Pending),
    );
    RequestPermissionRequest::new(
        SESSION_ID,
        tool_call,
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
    )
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

fn handle_exit_prompt(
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

fn send_updates(cx: &ConnectionTo<Client>, updates: &[SessionUpdate]) -> Result<()> {
    for update in updates {
        cx.send_notification(SessionNotification::new(SESSION_ID, update.clone()))?;
    }
    Ok(())
}

fn message_chunk(text: &str) -> SessionUpdate {
    SessionUpdate::AgentMessageChunk(ContentChunk::new(ContentBlock::Text(TextContent::new(
        text,
    ))))
}

fn message_chunk_with_id(text: &str, message_id: &'static str) -> SessionUpdate {
    let id = MessageId::from(message_id);
    SessionUpdate::AgentMessageChunk(
        ContentChunk::new(ContentBlock::Text(TextContent::new(text))).message_id(id),
    )
}

fn thought_chunk(text: &str) -> SessionUpdate {
    SessionUpdate::AgentThoughtChunk(ContentChunk::new(ContentBlock::Text(TextContent::new(
        text,
    ))))
}

fn tool_status_update(tool_call_id: &str, status: ToolCallStatus) -> SessionUpdate {
    SessionUpdate::ToolCallUpdate(ToolCallUpdate::new(
        ToolCallId::new(tool_call_id),
        ToolCallUpdateFields::new().status(status),
    ))
}
