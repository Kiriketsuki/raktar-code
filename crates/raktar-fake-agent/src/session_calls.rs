use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use agent_client_protocol::v1::schema::{
    CloseSessionRequest, CloseSessionResponse, ConfigOptionUpdate, Content, ContentBlock,
    DeleteSessionRequest, DeleteSessionResponse, LoadSessionRequest, LoadSessionResponse,
    PlanEntry, PlanEntryPriority, PlanEntryStatus, PlanUpdate, PlanUpdateContent, PromptResponse,
    ResumeSessionRequest, ResumeSessionResponse, SessionNotification, SessionUpdate,
    SetSessionConfigOptionRequest, SetSessionConfigOptionResponse, SetSessionModeRequest,
    SetSessionModeResponse, StopReason, TextContent, ToolCall, ToolCallContent, ToolCallId,
    ToolCallLocation, ToolCallStatus, ToolCallUpdate, ToolCallUpdateFields, ToolKind,
};
use agent_client_protocol::v1::{ConnectionTo, Responder};
use agent_client_protocol::{Client, Error, ErrorCode, Result};

use crate::options::ScriptOptions;
use crate::{log_request, message_chunk, send_updates};

const LOAD_ERROR_MESSAGE: &str = "scripted load failure";
const LOAD_COUNTER_LINE: &str = "load\n";
const LOAD_COUNTER_ERROR: &str = "load counter failed";
const MODE_REFUSED_MESSAGE: &str = "mode refused";
const CLOSE_MARKER_POLL: Duration = Duration::from_millis(2);
const CLOSE_MARKER_CONTENT: &[u8] = b"close";
const CLOSE_MARKER_LINE: &str = "close\n";
const CLOSE_MARKER_ERROR: &str = "close marker write failed";
const SET_CONFIG_ARRIVED_CONTENT: &[u8] = b"arrived";
const SET_CONFIG_MARKER_ERROR: &str = "set config marker write failed";
const SET_CONFIG_REFUSED_MESSAGE: &str = "model refused";
const HANG_FIRST_SET_CONFIG_DELAY: Duration = Duration::from_millis(800);
const PROMPT_PID_LOG_ERROR: &str = "prompt pid log failed";
const ENV_LOG_ERROR: &str = "env log failed";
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
const FILE_CHANGE_TOOL_ID: &str = "file-change-1";
const FILE_CHANGE_DEFAULT_TITLE: &str = "Update file";
const FILE_CHANGE_MESSAGE: &str = "Updated the report file.";
const STREAM_TWO_FIRST_BLOCK: &str = "First block.\n\n";
const STREAM_TWO_SECOND_BLOCK: &str = "Second block.\n\nTail";

static SET_CONFIG_COUNT: AtomicUsize = AtomicUsize::new(0);
static LOAD_COUNT: AtomicUsize = AtomicUsize::new(0);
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
    write_marker(
        options.set_config_arrived.as_deref(),
        SET_CONFIG_ARRIVED_CONTENT,
        SET_CONFIG_MARKER_ERROR,
    )?;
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
        return responder
            .respond_with_error(Error::invalid_params().data(SET_CONFIG_REFUSED_MESSAGE));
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
    write_marker(
        options.set_mode_arrived.as_deref(),
        SET_CONFIG_ARRIVED_CONTENT,
        "set mode marker write failed",
    )?;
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
    wait_for_session_call(options).await?;
    let count = next_load_count(options)?;
    crate::stderr_script::maybe_exit_with_stderr_file(
        options,
        options.stderr_on_load_file.as_deref(),
    )?;
    if options.exit_on_load || options.exit_on_load_count == Some(count) {
        std::process::exit(0);
    }
    if !options.load_session && options.by_hand.is_none() {
        return responder.respond_with_error(Error::method_not_found());
    }
    if options.fail_load
        || options
            .fail_load_runs
            .is_some_and(|limit| run_counter_count(options) <= limit)
    {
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
    send_load_model_update(&cx, &request.session_id.to_string(), options)?;
    responder.respond(
        LoadSessionResponse::new()
            .config_options(options.model_config_options())
            .modes(options.session_modes()),
    )
}

fn next_load_count(options: &ScriptOptions) -> Result<usize> {
    let Some(path) = &options.load_counter else {
        return Ok(LOAD_COUNT.fetch_add(1, Ordering::SeqCst) + 1);
    };
    append_line(path, LOAD_COUNTER_LINE)
        .map_err(|_| Error::invalid_params().data(LOAD_COUNTER_ERROR))?;
    let text = std::fs::read_to_string(path)
        .map_err(|_| Error::invalid_params().data(LOAD_COUNTER_ERROR))?;
    Ok(text.lines().count().max(1))
}

fn send_load_model_update(
    cx: &ConnectionTo<Client>,
    session_id: &str,
    options: &ScriptOptions,
) -> Result<()> {
    if !options.early_model_update {
        return Ok(());
    }
    let Some(config_options) = options.update_model_config_options() else {
        return Ok(());
    };
    let target_session_id = options
        .update_session_id
        .clone()
        .unwrap_or_else(|| session_id.to_owned());
    let update = SessionUpdate::ConfigOptionUpdate(ConfigOptionUpdate::new(config_options));
    cx.send_notification(SessionNotification::new(target_session_id, update))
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
    wait_for_session_call(options).await?;
    crate::stderr_script::maybe_exit_with_stderr_file(
        options,
        options.stderr_on_load_file.as_deref(),
    )?;
    if options.exit_on_load {
        std::process::exit(0);
    }
    if !options.resume_session {
        return responder.respond_with_error(Error::method_not_found());
    }
    if options.fail_load
        || options
            .fail_load_runs
            .is_some_and(|limit| run_counter_count(options) <= limit)
    {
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
    cx: ConnectionTo<Client>,
    options: &ScriptOptions,
) -> Result<()> {
    log_request(options, "session/close");
    if !options.close_session {
        return responder.respond_with_error(Error::method_not_found());
    }
    if let Some(count) = options.close_wait_count {
        append_optional_line(
            options.close_arrived_file.as_deref(),
            CLOSE_MARKER_LINE,
            CLOSE_MARKER_ERROR,
        )?;
        if let Some(path) = &options.close_wait_for {
            wait_for_line_count(path, count).await?;
        }
        append_optional_line(
            options.close_replied_file.as_deref(),
            CLOSE_MARKER_LINE,
            CLOSE_MARKER_ERROR,
        )?;
    } else {
        write_marker(
            options.close_arrived_file.as_deref(),
            CLOSE_MARKER_CONTENT,
            CLOSE_MARKER_ERROR,
        )?;
        if let Some(path) = &options.close_wait_for {
            wait_for_path(path).await?;
        }
        write_marker(
            options.close_replied_file.as_deref(),
            CLOSE_MARKER_CONTENT,
            CLOSE_MARKER_ERROR,
        )?;
    }
    options.sleep_before_close_session().await;
    if options.ask_permission_on_close {
        return spawn_close_permission(cx, responder, options);
    }
    responder.respond(CloseSessionResponse::new())
}

fn spawn_close_permission(
    cx: ConnectionTo<Client>,
    responder: Responder<CloseSessionResponse>,
    options: &ScriptOptions,
) -> Result<()> {
    let task_cx = cx.clone();
    let permission = crate::permissions::permission_request_for(
        options,
        ToolKind::Execute,
        "Ask during worker close",
    );
    let outcome_file = options.permission_outcome_file.clone();
    cx.spawn(async move {
        let reply = task_cx.send_request(permission).block_task().await?;
        let choice = crate::permissions::permission_choice(&reply.outcome);
        crate::permissions::record_permission_outcome(outcome_file.as_deref(), &choice);
        responder.respond(CloseSessionResponse::new())
    })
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

fn write_marker(path: Option<&str>, content: &[u8], error_message: &str) -> Result<()> {
    let Some(path) = path else {
        return Ok(());
    };
    std::fs::write(path, content).map_err(|_| Error::invalid_params().data(error_message))
}

fn append_optional_line(path: Option<&str>, line: &str, error_message: &str) -> Result<()> {
    let Some(path) = path else {
        return Ok(());
    };
    append_line(path, line).map_err(|_| Error::invalid_params().data(error_message))
}

pub(crate) fn append_line(path: &str, line: &str) -> std::io::Result<()> {
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    file.write_all(line.as_bytes())
}

pub(crate) fn record_prompt_markers(options: &ScriptOptions) -> Result<()> {
    if let Some(path) = &options.prompt_pid_log {
        append_line(path, &format!("{}\n", std::process::id()))
            .map_err(|_| Error::invalid_params().data(PROMPT_PID_LOG_ERROR))?;
    }
    if let (Some(name), Some(path)) = (&options.log_env_name, &options.log_env_file) {
        let value = std::env::var(name).unwrap_or_default();
        append_line(path, &format!("{name}={value}\n"))
            .map_err(|_| Error::invalid_params().data(ENV_LOG_ERROR))?;
    }
    Ok(())
}

pub(crate) async fn wait_for_handshake(options: &ScriptOptions) -> Result<()> {
    write_marker(
        options.handshake_arrived.as_deref(),
        SET_CONFIG_ARRIVED_CONTENT,
        "handshake marker write failed",
    )?;
    if let Some(path) = &options.handshake_wait_for {
        wait_for_path(path).await?;
    }
    if let Some(delay) = options.slow_handshake {
        tokio::time::sleep(delay).await;
    }
    Ok(())
}

pub(crate) async fn wait_for_session_call(options: &ScriptOptions) -> Result<()> {
    write_marker(
        options.session_call_arrived.as_deref(),
        SET_CONFIG_ARRIVED_CONTENT,
        "session call marker write failed",
    )?;
    if let Some(path) = &options.session_call_wait_for {
        wait_for_path(path).await?;
    }
    Ok(())
}

pub(crate) async fn wait_for_prompt(options: &ScriptOptions) -> Result<()> {
    write_marker(
        options.prompt_arrived.as_deref(),
        SET_CONFIG_ARRIVED_CONTENT,
        "prompt marker write failed",
    )?;
    if let Some(path) = &options.prompt_wait_for {
        wait_for_path(path).await?;
    }
    if let Some(delay) = options.prompt_delay {
        tokio::time::sleep(delay).await;
    }
    Ok(())
}

pub(crate) async fn wait_for_path(path: &str) -> Result<()> {
    while !Path::new(path).is_file() {
        tokio::time::sleep(CLOSE_MARKER_POLL).await;
    }
    Ok(())
}

async fn wait_for_line_count(path: &str, expected: usize) -> Result<()> {
    while std::fs::read_to_string(path)
        .map(|text| text.lines().count())
        .unwrap_or(0)
        < expected
    {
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

pub(crate) fn handle_file_change_prompt(
    responder: Responder<PromptResponse>,
    cx: ConnectionTo<Client>,
    options: &ScriptOptions,
) -> Result<()> {
    let title = options
        .tool_call_title
        .clone()
        .unwrap_or_else(|| FILE_CHANGE_DEFAULT_TITLE.to_owned());
    let locations: Vec<ToolCallLocation> = options
        .tool_call_locations
        .iter()
        .map(|path| ToolCallLocation::new(path.as_str()))
        .collect();
    let updates = [
        SessionUpdate::ToolCall(
            ToolCall::new(FILE_CHANGE_TOOL_ID, title)
                .kind(ToolKind::Edit)
                .status(ToolCallStatus::InProgress)
                .locations(locations),
        ),
        SessionUpdate::ToolCallUpdate(ToolCallUpdate::new(
            ToolCallId::new(FILE_CHANGE_TOOL_ID),
            ToolCallUpdateFields::new().status(ToolCallStatus::Completed),
        )),
        message_chunk(FILE_CHANGE_MESSAGE),
    ];
    send_updates(&cx, &updates)?;
    responder.respond(PromptResponse::new(StopReason::EndTurn))
}

pub(crate) fn handle_stream_two_blocks(
    responder: Responder<PromptResponse>,
    cx: ConnectionTo<Client>,
    options: &ScriptOptions,
) -> Result<()> {
    send_updates(&cx, &[message_chunk(STREAM_TWO_FIRST_BLOCK)])?;
    let second_wait = options.stream_second_wait_for.clone();
    let end_wait = options.stream_end_wait_for.clone();
    let task_cx = cx.clone();
    cx.spawn(async move {
        if let Some(path) = second_wait {
            wait_for_path(&path).await?;
        }
        send_updates(&task_cx, &[message_chunk(STREAM_TWO_SECOND_BLOCK)])?;
        if let Some(path) = end_wait {
            wait_for_path(&path).await?;
        }
        responder.respond(PromptResponse::new(StopReason::EndTurn))
    })
}
