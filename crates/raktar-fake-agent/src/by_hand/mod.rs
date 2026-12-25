//! By-hand scripted agent mode (issue 509).

mod answer;
mod file;
mod notification;
mod session;

use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::Duration;

use agent_client_protocol::v1::schema::{
    ContentBlock, ContentChunk, Diff, LoadSessionRequest, LoadSessionResponse, NewSessionRequest,
    NewSessionResponse, PromptRequest, PromptResponse, RequestPermissionRequest, SessionUpdate,
    StopReason, TextContent, ToolCall, ToolCallContent, ToolCallId, ToolCallLocation,
    ToolCallStatus, ToolCallUpdate, ToolCallUpdateFields, ToolKind,
};
use agent_client_protocol::v1::{ConnectionTo, Responder};
use agent_client_protocol::{Client, Error, ErrorCode, Result};
use serde_json::json;

use notification::{
    is_allowed, permission_options, send_message, send_tool_result, send_tool_status, send_update,
};

use crate::CANCEL_RECEIVED;
use crate::options::ScriptOptions;

const SESSION_LOAD_ERROR_MESSAGE: &str = "by-hand session file not found.";
const SESSION_SAVE_ERROR_MESSAGE: &str = "by-hand session file could not be saved.";
const FILE_READ_ERROR_MESSAGE: &str = "Could not read notes.md.";
const FILE_WRITE_ERROR_MESSAGE: &str = "Could not write notes.md.";
const FILE_CHANGE_MESSAGE: &str = "Added one line to notes.md.";
const FILE_NO_CHANGE_MESSAGE: &str = "No change to notes.md.";
const ASK_COMMAND: &str = "echo hello";
const ASK_TOOL_ID: &str = "by-hand-ask";
const ASK_TOOL_TITLE: &str = "Run echo hello";
const ASK_YES_REPLY: &str = "You said yes.";
const ASK_NO_REPLY: &str = "You said no.";
const FILE_TOOL_ID: &str = "by-hand-file";
const WAIT_TOOL_ID: &str = "by-hand-wait";
const WAIT_TOOL_TITLE: &str = "Wait for stop";
const WAIT_CHUNK: &str = "Waiting for the stop.";
const WAIT_POLL: Duration = Duration::from_millis(5);
const UNKNOWN_REPLY: &str = "Hello from the scripted agent.\n\nUse one of these words: answer, long, ask, file, wait, remember.";
const REMEMBER_NONE_REPLY: &str = "I know no earlier message.";
const REMEMBER_PREFIX: &str = "I know this conversation. The first message was: ";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ByHandWord {
    Answer,
    Long,
    Ask,
    File,
    Wait,
    Remember,
    Other,
}

impl ByHandWord {
    fn parse(text: &str) -> Self {
        let trimmed = text.trim();
        if trimmed.eq_ignore_ascii_case("answer") {
            Self::Answer
        } else if trimmed.eq_ignore_ascii_case("long") {
            Self::Long
        } else if trimmed.eq_ignore_ascii_case("ask") {
            Self::Ask
        } else if trimmed.eq_ignore_ascii_case("file") {
            Self::File
        } else if trimmed.eq_ignore_ascii_case("wait") {
            Self::Wait
        } else if trimmed.eq_ignore_ascii_case("remember") {
            Self::Remember
        } else {
            Self::Other
        }
    }
}

struct TurnContext {
    cx: ConnectionTo<Client>,
    session_id: String,
    user_text: String,
    folder: String,
    responder: Responder<PromptResponse>,
}

struct PromptContext {
    word: ByHandWord,
    turn: TurnContext,
    growth: Option<Duration>,
}

pub fn handle_new_session(
    request: &NewSessionRequest,
    responder: Responder<NewSessionResponse>,
    folder: &str,
) -> Result<()> {
    let session_id = match session::create(folder, &request.cwd) {
        Ok(session_id) => session_id,
        Err(_) => {
            return responder.respond_with_error(Error::new(
                ErrorCode::INTERNAL_ERROR,
                SESSION_SAVE_ERROR_MESSAGE,
            ));
        }
    };
    responder.respond(NewSessionResponse::new(session_id))
}

pub fn handle_load_session(
    request: LoadSessionRequest,
    responder: Responder<LoadSessionResponse>,
    cx: ConnectionTo<Client>,
    folder: &str,
) -> Result<()> {
    let session_id = request.session_id.to_string();
    let state = match session::load(folder, &session_id) {
        Ok(state) => state,
        Err(_) => {
            return responder.respond_with_error(Error::new(
                ErrorCode::INTERNAL_ERROR,
                SESSION_LOAD_ERROR_MESSAGE,
            ));
        }
    };
    if replay_messages(&cx, &session_id, &state.messages).is_err() {
        return responder.respond_with_error(Error::new(
            ErrorCode::INTERNAL_ERROR,
            SESSION_LOAD_ERROR_MESSAGE,
        ));
    }
    responder.respond(LoadSessionResponse::new())
}

pub fn handle_prompt(
    request: PromptRequest,
    responder: Responder<PromptResponse>,
    cx: ConnectionTo<Client>,
    options: &ScriptOptions,
    folder: &str,
) -> Result<()> {
    let user_text = prompt_text(&request);
    let word = ByHandWord::parse(&user_text);
    let context = PromptContext {
        word,
        turn: TurnContext {
            cx,
            session_id: request.session_id.to_string(),
            user_text: user_text.trim().to_owned(),
            folder: folder.to_owned(),
            responder,
        },
        growth: options.by_hand_growth,
    };
    match word {
        ByHandWord::Answer | ByHandWord::Long => spawn_stream(context),
        ByHandWord::Ask => spawn_ask(context),
        ByHandWord::File => spawn_file(context),
        ByHandWord::Wait => spawn_wait(context),
        ByHandWord::Remember | ByHandWord::Other => handle_plain(context),
    }
}

fn prompt_text(request: &PromptRequest) -> String {
    let mut text = String::new();
    for block in &request.prompt {
        if let ContentBlock::Text(part) = block {
            text.push_str(&part.text);
        }
    }
    text
}

fn replay_messages(
    cx: &ConnectionTo<Client>,
    session_id: &str,
    messages: &[session::StoredMessage],
) -> Result<()> {
    for message in messages {
        let chunk = ContentChunk::new(ContentBlock::Text(TextContent::new(message.text.clone())));
        let update = match message.role {
            session::MessageRole::User => SessionUpdate::UserMessageChunk(chunk),
            session::MessageRole::Agent => SessionUpdate::AgentMessageChunk(chunk),
        };
        send_update(cx, session_id, update)?;
    }
    Ok(())
}

fn handle_plain(context: PromptContext) -> Result<()> {
    let PromptContext { word, turn, .. } = context;
    let TurnContext {
        session_id,
        user_text,
        folder,
        responder,
        cx,
    } = turn;
    let mut state = match session::load(&folder, &session_id) {
        Ok(state) => state,
        Err(_) => {
            return responder.respond_with_error(Error::new(
                ErrorCode::INTERNAL_ERROR,
                SESSION_LOAD_ERROR_MESSAGE,
            ));
        }
    };
    let reply = match word {
        ByHandWord::Remember => remember_reply(&state),
        _ => UNKNOWN_REPLY.to_owned(),
    };
    state.push_user(&user_text);
    state.push_agent(&reply);
    if session::save(&folder, &state).is_err() {
        return responder.respond_with_error(Error::new(
            ErrorCode::INTERNAL_ERROR,
            SESSION_SAVE_ERROR_MESSAGE,
        ));
    }
    send_message(&cx, &session_id, &reply)?;
    responder.respond(PromptResponse::new(StopReason::EndTurn))
}

fn remember_reply(state: &session::SessionState) -> String {
    match state.first_user_message() {
        Some(first) => format!("{REMEMBER_PREFIX}{first}"),
        None => REMEMBER_NONE_REPLY.to_owned(),
    }
}

struct StreamOutcome {
    text: String,
    stop_reason: StopReason,
}

fn spawn_stream(context: PromptContext) -> Result<()> {
    let PromptContext { word, turn, growth } = context;
    let (text, default_growth, chunk_count) = match word {
        ByHandWord::Answer => (
            answer::answer_text(),
            answer::ANSWER_GROWTH,
            answer::ANSWER_CHUNK_COUNT,
        ),
        _ => (
            answer::long_text(),
            answer::LONG_GROWTH,
            answer::LONG_CHUNK_COUNT,
        ),
    };
    let chunks = answer::split_chunks(&text, chunk_count);
    let growth = growth.unwrap_or(default_growth);
    let spawn_cx = turn.cx.clone();
    spawn_cx.spawn(run_stream(turn, chunks, growth))
}

async fn run_stream(turn: TurnContext, chunks: Vec<String>, growth: Duration) -> Result<()> {
    let TurnContext {
        cx,
        session_id,
        user_text,
        folder,
        responder,
    } = turn;
    let outcome = stream_chunks(&cx, &session_id, &chunks, growth).await?;
    if outcome.text.is_empty() && outcome.stop_reason == StopReason::Cancelled {
        return responder.respond(PromptResponse::new(StopReason::Cancelled));
    }
    complete_turn(
        responder,
        &folder,
        &session_id,
        &user_text,
        &outcome.text,
        outcome.stop_reason,
    )
}

async fn stream_chunks(
    cx: &ConnectionTo<Client>,
    session_id: &str,
    chunks: &[String],
    growth: Duration,
) -> Result<StreamOutcome> {
    let count = u32::try_from(chunks.len()).unwrap_or(u32::MAX).max(1);
    let step = growth / count;
    let mut sent = String::new();
    for chunk in chunks {
        if CANCEL_RECEIVED.swap(false, Ordering::SeqCst) {
            return Ok(StreamOutcome {
                text: sent,
                stop_reason: StopReason::Cancelled,
            });
        }
        send_message(cx, session_id, chunk)?;
        sent.push_str(chunk);
        if sleep_or_cancel(step).await {
            return Ok(StreamOutcome {
                text: sent,
                stop_reason: StopReason::Cancelled,
            });
        }
    }
    let stop_reason = if CANCEL_RECEIVED.swap(false, Ordering::SeqCst) {
        StopReason::Cancelled
    } else {
        StopReason::EndTurn
    };
    Ok(StreamOutcome {
        text: sent,
        stop_reason,
    })
}

async fn sleep_or_cancel(step: Duration) -> bool {
    let deadline = tokio::time::Instant::now() + step;
    loop {
        if CANCEL_RECEIVED.swap(false, Ordering::SeqCst) {
            return true;
        }
        let now = tokio::time::Instant::now();
        if now >= deadline {
            return false;
        }
        let wait = (deadline - now).min(WAIT_POLL);
        tokio::time::sleep(wait).await;
    }
}

fn spawn_ask(context: PromptContext) -> Result<()> {
    let PromptContext { turn, .. } = context;
    let tool_call = ToolCall::new(ASK_TOOL_ID, ASK_TOOL_TITLE)
        .kind(ToolKind::Execute)
        .status(ToolCallStatus::Pending)
        .raw_input(ask_input());
    send_update(
        &turn.cx,
        &turn.session_id,
        SessionUpdate::ToolCall(tool_call),
    )?;
    send_tool_status(
        &turn.cx,
        &turn.session_id,
        ASK_TOOL_ID,
        ToolCallStatus::InProgress,
    )?;
    let request = ask_permission_request(&turn.session_id);
    let spawn_cx = turn.cx.clone();
    spawn_cx.spawn(run_ask(turn, request))
}

fn ask_input() -> serde_json::Value {
    json!({ "command": ASK_COMMAND })
}

fn ask_permission_request(session_id: &str) -> RequestPermissionRequest {
    let fields = ToolCallUpdateFields::new()
        .title(ASK_TOOL_TITLE)
        .kind(ToolKind::Execute)
        .status(ToolCallStatus::Pending)
        .raw_input(ask_input());
    RequestPermissionRequest::new(
        session_id.to_owned(),
        ToolCallUpdate::new(ToolCallId::new(ASK_TOOL_ID), fields),
        permission_options(),
    )
}

async fn run_ask(turn: TurnContext, request: RequestPermissionRequest) -> Result<()> {
    let TurnContext {
        cx,
        session_id,
        user_text,
        folder,
        responder,
    } = turn;
    let permission = cx.send_request(request).block_task().await?;
    let cancelled = CANCEL_RECEIVED.swap(false, Ordering::SeqCst);
    let allowed = is_allowed(&permission.outcome);
    let reply = if allowed { ASK_YES_REPLY } else { ASK_NO_REPLY };
    finish_ask_tool(&cx, &session_id, allowed)?;
    send_message(&cx, &session_id, reply)?;
    let reason = if cancelled {
        StopReason::Cancelled
    } else {
        StopReason::EndTurn
    };
    complete_turn(responder, &folder, &session_id, &user_text, reply, reason)
}

fn finish_ask_tool(cx: &ConnectionTo<Client>, session_id: &str, allowed: bool) -> Result<()> {
    if !allowed {
        return send_tool_result(cx, session_id, ASK_TOOL_ID, ToolCallStatus::Failed, None);
    }
    match run_ask_command() {
        Ok(output) => send_tool_result(
            cx,
            session_id,
            ASK_TOOL_ID,
            ToolCallStatus::Completed,
            Some(&output),
        ),
        Err(_) => send_tool_result(cx, session_id, ASK_TOOL_ID, ToolCallStatus::Failed, None),
    }
}

fn run_ask_command() -> std::io::Result<String> {
    let output = ask_command().output()?;
    if !output.status.success() {
        return Err(std::io::Error::other("ask command failed"));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn ask_command() -> std::process::Command {
    if cfg!(windows) {
        let mut command = std::process::Command::new("cmd");
        command.args(["/c", ASK_COMMAND]);
        command
    } else {
        let mut command = std::process::Command::new("sh");
        command.args(["-c", ASK_COMMAND]);
        command
    }
}

fn spawn_file(context: PromptContext) -> Result<()> {
    let PromptContext { turn, .. } = context;
    let state = match session::load(&turn.folder, &turn.session_id) {
        Ok(state) => state,
        Err(_) => {
            return turn.responder.respond_with_error(Error::new(
                ErrorCode::INTERNAL_ERROR,
                SESSION_LOAD_ERROR_MESSAGE,
            ));
        }
    };
    let notes_path = PathBuf::from(state.cwd.clone()).join(file::NOTES_FILE);
    let old_text = match file::read_optional(&notes_path) {
        Ok(text) => text,
        Err(_) => {
            return turn.responder.respond_with_error(Error::new(
                ErrorCode::INTERNAL_ERROR,
                FILE_READ_ERROR_MESSAGE,
            ));
        }
    };
    let new_text = file::new_content(old_text.as_deref());
    let diff = file::change_diff(old_text.as_deref(), &new_text);
    let tool_call = ToolCall::new(FILE_TOOL_ID, file::TOOL_TITLE)
        .kind(ToolKind::Edit)
        .status(ToolCallStatus::Pending)
        .locations(vec![ToolCallLocation::new(file::NOTES_FILE)])
        .content(vec![ToolCallContent::Diff(diff.clone())]);
    send_update(
        &turn.cx,
        &turn.session_id,
        SessionUpdate::ToolCall(tool_call),
    )?;
    send_tool_status(
        &turn.cx,
        &turn.session_id,
        FILE_TOOL_ID,
        ToolCallStatus::InProgress,
    )?;
    let request = file_permission_request(&turn.session_id, diff);
    let spawn_cx = turn.cx.clone();
    spawn_cx.spawn(run_file(turn, notes_path, new_text, request))
}

fn file_permission_request(session_id: &str, diff: Diff) -> RequestPermissionRequest {
    let fields = ToolCallUpdateFields::new()
        .title(file::TOOL_TITLE)
        .kind(ToolKind::Edit)
        .status(ToolCallStatus::Pending)
        .locations(vec![ToolCallLocation::new(file::NOTES_FILE)])
        .content(vec![ToolCallContent::Diff(diff)]);
    RequestPermissionRequest::new(
        session_id.to_owned(),
        ToolCallUpdate::new(ToolCallId::new(FILE_TOOL_ID), fields),
        permission_options(),
    )
}

async fn run_file(
    turn: TurnContext,
    notes_path: PathBuf,
    new_text: String,
    request: RequestPermissionRequest,
) -> Result<()> {
    let TurnContext {
        cx,
        session_id,
        user_text,
        folder,
        responder,
    } = turn;
    let permission = cx.send_request(request).block_task().await?;
    let cancelled = CANCEL_RECEIVED.swap(false, Ordering::SeqCst);
    let allowed = is_allowed(&permission.outcome);
    let (reply, status) = if allowed {
        match std::fs::write(&notes_path, new_text.as_bytes()) {
            Ok(()) => (FILE_CHANGE_MESSAGE.to_owned(), ToolCallStatus::Completed),
            Err(_) => (FILE_WRITE_ERROR_MESSAGE.to_owned(), ToolCallStatus::Failed),
        }
    } else {
        (FILE_NO_CHANGE_MESSAGE.to_owned(), ToolCallStatus::Failed)
    };
    send_tool_result(&cx, &session_id, FILE_TOOL_ID, status, Some(&reply))?;
    send_message(&cx, &session_id, &reply)?;
    let reason = if cancelled {
        StopReason::Cancelled
    } else {
        StopReason::EndTurn
    };
    complete_turn(responder, &folder, &session_id, &user_text, &reply, reason)
}

fn spawn_wait(context: PromptContext) -> Result<()> {
    let PromptContext { turn, .. } = context;
    send_message(&turn.cx, &turn.session_id, WAIT_CHUNK)?;
    let tool_call = ToolCall::new(WAIT_TOOL_ID, WAIT_TOOL_TITLE)
        .kind(ToolKind::Execute)
        .status(ToolCallStatus::InProgress);
    send_update(
        &turn.cx,
        &turn.session_id,
        SessionUpdate::ToolCall(tool_call),
    )?;
    let spawn_cx = turn.cx.clone();
    spawn_cx.spawn(run_wait(turn))
}

async fn run_wait(turn: TurnContext) -> Result<()> {
    while !CANCEL_RECEIVED.swap(false, Ordering::SeqCst) {
        tokio::time::sleep(WAIT_POLL).await;
    }
    let TurnContext {
        session_id,
        user_text,
        folder,
        responder,
        ..
    } = turn;
    complete_turn(
        responder,
        &folder,
        &session_id,
        &user_text,
        WAIT_CHUNK,
        StopReason::Cancelled,
    )
}

fn save_turn(
    folder: &str,
    session_id: &str,
    user_text: &str,
    agent_text: &str,
) -> std::io::Result<()> {
    let mut state = session::load(folder, session_id)?;
    state.push_user(user_text);
    state.push_agent(agent_text);
    session::save(folder, &state)
}

fn complete_turn(
    responder: Responder<PromptResponse>,
    folder: &str,
    session_id: &str,
    user_text: &str,
    agent_text: &str,
    stop_reason: StopReason,
) -> Result<()> {
    if save_turn(folder, session_id, user_text, agent_text).is_err() {
        return responder.respond_with_error(Error::new(
            ErrorCode::INTERNAL_ERROR,
            SESSION_SAVE_ERROR_MESSAGE,
        ));
    }
    responder.respond(PromptResponse::new(stop_reason))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn sleep_or_cancel_returns_true_and_clears_the_mark() {
        CANCEL_RECEIVED.store(true, Ordering::SeqCst);
        let cancelled = sleep_or_cancel(Duration::from_secs(1)).await;
        assert!(cancelled);
        assert!(!CANCEL_RECEIVED.load(Ordering::SeqCst));
    }
}
