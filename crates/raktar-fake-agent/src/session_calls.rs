use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use agent_client_protocol::v1::schema::{
    CloseSessionRequest, CloseSessionResponse, Content, ContentBlock, DeleteSessionRequest,
    DeleteSessionResponse, LoadSessionRequest, LoadSessionResponse, PlanEntry, PlanEntryPriority,
    PlanEntryStatus, PlanUpdate, PlanUpdateContent, PromptResponse, ResumeSessionRequest,
    ResumeSessionResponse, SessionUpdate, SetSessionConfigOptionRequest,
    SetSessionConfigOptionResponse, SetSessionModeRequest, SetSessionModeResponse, TextContent,
    ToolCall, ToolCallContent, ToolCallId, ToolCallStatus, ToolCallUpdate, ToolCallUpdateFields,
    ToolKind,
};
use agent_client_protocol::v1::{ConnectionTo, Responder};
use agent_client_protocol::{Client, Error, ErrorCode, Result};

use crate::options::ScriptOptions;
use crate::{log_request, message_chunk, send_updates};

const LOAD_ERROR_MESSAGE: &str = "scripted load failure";
const MODEL_REFUSED_MESSAGE: &str = "model refused";
const MODE_REFUSED_MESSAGE: &str = "mode refused";
const HANG_FIRST_SET_CONFIG_DELAY: Duration = Duration::from_millis(800);
const CLOSE_MARKER_POLL: Duration = Duration::from_millis(2);
const OPEN_ITEMS_TEXT: &str = "Growing text.\n\n";
const OPEN_ITEMS_TOOL_ID: &str = "open-tool";
const OPEN_ITEMS_TOOL_TITLE: &str = "Open tool call";
const OPEN_ITEMS_TOOL_INPUT: &str = "echo open";
const OPEN_ITEMS_TOOL_OUTPUT: &str = "partial output";
const OPEN_ITEMS_PLAN_ID: &str = "open-plan";
const OPEN_ITEMS_PENDING_TOOL_ID: &str = "pending-tool";
const OPEN_ITEMS_PENDING_TOOL_TITLE: &str = "Pending tool call";
const OPEN_ITEMS_PENDING_TOOL_INPUT: &str = "read open";
const OPEN_ITEMS_PENDING_PLAN_ID: &str = "pending-plan";
const OPEN_ITEMS_PENDING_PLAN_STEP_ONE: &str = "Pending plan step one";
const OPEN_ITEMS_PENDING_PLAN_STEP_TWO: &str = "Pending plan step two";

static SET_CONFIG_COUNT: AtomicUsize = AtomicUsize::new(0);
static SET_MODE_COUNT: AtomicUsize = AtomicUsize::new(0);

fn run_counter_count(options: &ScriptOptions) -> usize {
    let Some(path) = &options.run_counter else {
        return 1;
    };
    std::fs::read_to_string(path)
        .map(|text| text.lines().count().max(1))
        .unwrap_or(1)
}

pub(crate) async fn handle_set_config(
    _request: SetSessionConfigOptionRequest,
    responder: Responder<SetSessionConfigOptionResponse>,
    cx: ConnectionTo<Client>,
    options: &ScriptOptions,
) -> Result<()> {
    log_request(options, "session/set_config_option");
    let count = SET_CONFIG_COUNT.fetch_add(1, Ordering::SeqCst) + 1;
    if let Some(path) = options.set_config_wait_for.clone()
        && count == 1
    {
        let opts = options.clone();
        return cx.spawn(async move {
            wait_for_path(&path).await?;
            finish_set_config(responder, &opts, count).await
        });
    }
    finish_set_config(responder, options, count).await
}

async fn finish_set_config(
    responder: Responder<SetSessionConfigOptionResponse>,
    options: &ScriptOptions,
    count: usize,
) -> Result<()> {
    let run = run_counter_count(options);
    if options.fail_set_config
        || options.fail_set_config_on == Some(count)
        || options
            .fail_set_config_runs
            .is_some_and(|limit| run <= limit)
    {
        return responder.respond_with_error(Error::invalid_params().data(MODEL_REFUSED_MESSAGE));
    }
    if options.exit_on_set_config == Some(count)
        || options
            .exit_on_set_config_runs
            .is_some_and(|limit| run <= limit)
    {
        std::process::exit(0);
    }
    if options.hang_first_set_config && count == 1 {
        tokio::time::sleep(HANG_FIRST_SET_CONFIG_DELAY).await;
    }
    responder.respond(SetSessionConfigOptionResponse::new(
        options.model_config_options().unwrap_or_default(),
    ))
}

pub(crate) async fn handle_set_mode(
    _request: SetSessionModeRequest,
    responder: Responder<SetSessionModeResponse>,
    cx: ConnectionTo<Client>,
    options: &ScriptOptions,
) -> Result<()> {
    log_request(options, "session/set_mode");
    let count = SET_MODE_COUNT.fetch_add(1, Ordering::SeqCst) + 1;
    if let Some(path) = options.set_mode_wait_for.clone()
        && count == 1
    {
        let opts = options.clone();
        return cx.spawn(async move {
            wait_for_path(&path).await?;
            finish_set_mode(responder, &opts, count)
        });
    }
    finish_set_mode(responder, options, count)
}

fn finish_set_mode(
    responder: Responder<SetSessionModeResponse>,
    options: &ScriptOptions,
    count: usize,
) -> Result<()> {
    let run = run_counter_count(options);
    if options.fail_set_mode
        || options.fail_set_mode_on == Some(count)
        || options.fail_set_mode_runs.is_some_and(|limit| run <= limit)
    {
        return responder.respond_with_error(Error::invalid_params().data(MODE_REFUSED_MESSAGE));
    }
    if options.exit_on_set_mode == Some(count)
        || options
            .exit_on_set_mode_runs
            .is_some_and(|limit| run <= limit)
    {
        std::process::exit(0);
    }
    responder.respond(SetSessionModeResponse::new())
}

pub(crate) async fn handle_load_session(
    request: LoadSessionRequest,
    responder: Responder<LoadSessionResponse>,
    cx: ConnectionTo<Client>,
    options: &ScriptOptions,
) -> Result<()> {
    log_request(options, "session/load");
    log_request(options, &format!("session/load id={}", request.session_id));
    if options.exit_on_load {
        std::process::exit(0);
    }
    if !options.load_session && options.by_hand.is_none() {
        return responder.respond_with_error(Error::method_not_found());
    }
    if options.fail_load {
        let message = options
            .load_error_message
            .as_deref()
            .unwrap_or(LOAD_ERROR_MESSAGE);
        return responder.respond_with_error(Error::new(ErrorCode::INTERNAL_ERROR, message));
    }
    if options.sign_in_method.is_some() {
        return responder.respond_with_error(Error::auth_required());
    }
    if let Some(folder) = &options.by_hand {
        return crate::by_hand::handle_load_session(request, responder, cx, folder);
    }
    responder.respond(
        LoadSessionResponse::new()
            .config_options(options.model_config_options())
            .modes(options.session_modes()),
    )
}

pub(crate) async fn handle_resume_session(
    request: ResumeSessionRequest,
    responder: Responder<ResumeSessionResponse>,
    _cx: ConnectionTo<Client>,
    options: &ScriptOptions,
) -> Result<()> {
    log_request(options, "session/resume");
    log_request(
        options,
        &format!("session/resume id={}", request.session_id),
    );
    if options.exit_on_load {
        std::process::exit(0);
    }
    if !options.resume_session {
        return responder.respond_with_error(Error::method_not_found());
    }
    if options.fail_load {
        let message = options
            .load_error_message
            .as_deref()
            .unwrap_or(LOAD_ERROR_MESSAGE);
        return responder.respond_with_error(Error::new(ErrorCode::INTERNAL_ERROR, message));
    }
    if options.sign_in_method.is_some() {
        return responder.respond_with_error(Error::auth_required());
    }
    responder.respond(
        ResumeSessionResponse::new()
            .config_options(options.model_config_options())
            .modes(options.session_modes()),
    )
}

pub(crate) async fn handle_close_session(
    _request: CloseSessionRequest,
    responder: Responder<CloseSessionResponse>,
    _cx: ConnectionTo<Client>,
    options: &ScriptOptions,
) -> Result<()> {
    log_request(options, "session/close");
    if !options.close_session {
        return responder.respond_with_error(Error::method_not_found());
    }
    write_close_marker(options.close_arrived_file.as_deref())?;
    if let Some(path) = &options.close_wait_for {
        wait_for_path(path).await?;
    }
    write_close_marker(options.close_replied_file.as_deref())?;
    options.sleep_before_close_session().await;
    responder.respond(CloseSessionResponse::new())
}

pub(crate) async fn handle_delete_session(
    _request: DeleteSessionRequest,
    responder: Responder<DeleteSessionResponse>,
    _cx: ConnectionTo<Client>,
    options: &ScriptOptions,
) -> Result<()> {
    log_request(options, "session/delete");
    if !options.delete_session {
        return responder.respond_with_error(Error::method_not_found());
    }
    if let Some(delay) = options.delete_delay {
        tokio::time::sleep(delay).await;
    }
    if let Some(path) = &options.delete_marker
        && std::fs::write(path, b"deleted").is_err()
    {
        return responder.respond_with_error(Error::invalid_params().data("delete marker failed"));
    }
    responder.respond(DeleteSessionResponse::new())
}

fn write_close_marker(path: Option<&str>) -> Result<()> {
    let Some(path) = path else {
        return Ok(());
    };
    std::fs::write(path, b"close")
        .map_err(|_| Error::invalid_params().data("close marker write failed"))
}

pub(crate) async fn wait_for_handshake(options: &ScriptOptions) -> Result<()> {
    if let Some(path) = &options.handshake_wait_for {
        wait_for_path(path).await?;
    }
    if let Some(delay) = options.slow_handshake {
        tokio::time::sleep(delay).await;
    }
    Ok(())
}

pub(crate) async fn wait_for_prompt(options: &ScriptOptions) -> Result<()> {
    if let Some(path) = &options.prompt_wait_for {
        wait_for_path(path).await?;
    }
    if let Some(delay) = options.prompt_delay {
        tokio::time::sleep(delay).await;
    }
    Ok(())
}

async fn wait_for_path(path: &str) -> Result<()> {
    while !Path::new(path).is_file() {
        tokio::time::sleep(CLOSE_MARKER_POLL).await;
    }
    Ok(())
}

pub(crate) fn handle_open_items_prompt(
    responder: Responder<PromptResponse>,
    cx: ConnectionTo<Client>,
) -> Result<()> {
    let updates = [
        SessionUpdate::ToolCall(
            ToolCall::new(OPEN_ITEMS_TOOL_ID, OPEN_ITEMS_TOOL_TITLE)
                .kind(ToolKind::Execute)
                .status(ToolCallStatus::InProgress)
                .raw_input(OPEN_ITEMS_TOOL_INPUT),
        ),
        SessionUpdate::ToolCallUpdate(ToolCallUpdate::new(
            ToolCallId::new(OPEN_ITEMS_TOOL_ID),
            ToolCallUpdateFields::new().content(vec![ToolCallContent::Content(Content::new(
                ContentBlock::Text(TextContent::new(OPEN_ITEMS_TOOL_OUTPUT)),
            ))]),
        )),
        SessionUpdate::ToolCall(
            ToolCall::new(OPEN_ITEMS_PENDING_TOOL_ID, OPEN_ITEMS_PENDING_TOOL_TITLE)
                .kind(ToolKind::Read)
                .status(ToolCallStatus::Pending)
                .raw_input(OPEN_ITEMS_PENDING_TOOL_INPUT),
        ),
        SessionUpdate::PlanUpdate(PlanUpdate::new(PlanUpdateContent::items(
            OPEN_ITEMS_PLAN_ID,
            vec![
                PlanEntry::new(
                    "Pending step",
                    PlanEntryPriority::High,
                    PlanEntryStatus::Pending,
                ),
                PlanEntry::new(
                    "Running step",
                    PlanEntryPriority::Medium,
                    PlanEntryStatus::InProgress,
                ),
                PlanEntry::new(
                    "Done step",
                    PlanEntryPriority::Low,
                    PlanEntryStatus::Completed,
                ),
            ],
        ))),
        SessionUpdate::PlanUpdate(PlanUpdate::new(PlanUpdateContent::items(
            OPEN_ITEMS_PENDING_PLAN_ID,
            vec![
                PlanEntry::new(
                    OPEN_ITEMS_PENDING_PLAN_STEP_ONE,
                    PlanEntryPriority::High,
                    PlanEntryStatus::Pending,
                ),
                PlanEntry::new(
                    OPEN_ITEMS_PENDING_PLAN_STEP_TWO,
                    PlanEntryPriority::Low,
                    PlanEntryStatus::Pending,
                ),
            ],
        ))),
        message_chunk(OPEN_ITEMS_TEXT),
    ];
    send_updates(&cx, &updates)?;
    cx.spawn(async move {
        let _pending = responder;
        std::future::pending::<()>().await;
        Ok(())
    })
}
