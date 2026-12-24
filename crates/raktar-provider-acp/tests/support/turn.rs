use std::time::Duration;

use agent_client_protocol::v1::schema::{
    ContentBlock, ContentChunk, Diff, PermissionOption, PermissionOptionKind, PromptRequest,
    PromptResponse, RequestPermissionOutcome, RequestPermissionRequest, SessionConfigKind,
    SessionConfigOptionCategory, SessionId, SessionModeId, SessionNotification, SessionUpdate,
    SetSessionConfigOptionRequest, SetSessionConfigOptionResponse, SetSessionModeRequest,
    SetSessionModeResponse, StopReason, TextContent, ToolCallContent, ToolCallId, ToolCallLocation,
    ToolCallUpdate, ToolCallUpdateFields, ToolKind,
};
use agent_client_protocol::v1::{ConnectionTo, Responder};
use agent_client_protocol::{Client, Error, ErrorCode, Result};
use futures::channel::oneshot;
use raktar_provider_acp::{AcpConnection, AcpError, TurnEnd, TurnEvent, TurnRequest};

use super::scripted::{ScriptLog, ScriptOptions, SharedLog, run_scripted_scenario_with_limit};
use super::timeout::{TEST_TIMEOUT, TestTimeout};
use super::transport::{PipeEnd, extract_id, extract_method, write_line};

const PERMISSION_TOOL_CALL_ID: &str = "scripted-tool";

#[derive(Clone)]
pub struct PermissionScript {
    pub title: String,
    pub kind: ToolKind,
    pub locations: Vec<String>,
    pub diff_paths: Vec<String>,
    pub raw_input: Option<serde_json::Value>,
    pub options: Vec<PermissionOption>,
}

#[derive(Clone)]
pub enum TurnScript {
    Updates {
        updates: Vec<SessionUpdate>,
        stop_reason: StopReason,
    },
    PromptError(String),
    Permission {
        before: Vec<SessionUpdate>,
        permission: PermissionScript,
        after: Vec<SessionUpdate>,
        stop_reason: StopReason,
    },
    WaitCancel {
        before: Vec<SessionUpdate>,
        after: Vec<SessionUpdate>,
        delay: Option<Duration>,
        stop_reason: StopReason,
        ignore_cancel: bool,
    },
}

impl Default for TurnScript {
    fn default() -> Self {
        Self::Updates {
            updates: Vec::new(),
            stop_reason: StopReason::EndTurn,
        }
    }
}

pub(super) fn script_prompt(
    request: PromptRequest,
    responder: Responder<PromptResponse>,
    cx: ConnectionTo<Client>,
    options: &ScriptOptions,
    log: &SharedLog,
) -> Result<()> {
    let session_id = request.session_id.clone();
    {
        let mut log = log.lock().expect("script log lock");
        log.prompt_requests.push(request);
        log.request_order.push("prompt");
    }
    match &options.turn {
        TurnScript::Updates {
            updates,
            stop_reason,
        } => {
            send_updates(&cx, &session_id, updates)?;
            responder.respond(PromptResponse::new(*stop_reason))
        }
        TurnScript::PromptError(message) => {
            responder.respond_with_error(Error::new(ErrorCode::INTERNAL_ERROR, message.clone()))
        }
        TurnScript::Permission {
            before,
            permission,
            after,
            stop_reason,
        } => run_permission(
            &cx,
            log,
            PermissionRun {
                responder,
                session_id,
                before: before.clone(),
                permission: permission.clone(),
                after: after.clone(),
                stop_reason: *stop_reason,
            },
        ),
        TurnScript::WaitCancel {
            before,
            after,
            delay,
            stop_reason,
            ignore_cancel,
        } => run_wait_cancel(
            &cx,
            responder,
            WaitCancelRun {
                session_id,
                before: before.clone(),
                after: after.clone(),
                delay: *delay,
                stop_reason: *stop_reason,
                ignore_cancel: *ignore_cancel,
            },
            log,
        ),
    }
}

struct PermissionRun {
    responder: Responder<PromptResponse>,
    session_id: SessionId,
    before: Vec<SessionUpdate>,
    permission: PermissionScript,
    after: Vec<SessionUpdate>,
    stop_reason: StopReason,
}

fn run_permission(cx: &ConnectionTo<Client>, log: &SharedLog, run: PermissionRun) -> Result<()> {
    let PermissionRun {
        responder,
        session_id,
        before,
        permission,
        after,
        stop_reason,
    } = run;
    send_updates(cx, &session_id, &before)?;
    let fields = ToolCallUpdateFields::new()
        .title(permission.title.clone())
        .kind(permission.kind);
    let mut fields = match &permission.raw_input {
        Some(value) => fields.raw_input(value.clone()),
        None => fields,
    };
    if !permission.locations.is_empty() {
        let locations: Vec<ToolCallLocation> = permission
            .locations
            .iter()
            .map(|path| ToolCallLocation::new(path.as_str()))
            .collect();
        fields = fields.locations(locations);
    }
    if !permission.diff_paths.is_empty() {
        let content: Vec<ToolCallContent> = permission
            .diff_paths
            .iter()
            .map(|path| ToolCallContent::Diff(Diff::new(path.as_str(), "scripted diff")))
            .collect();
        fields = fields.content(content);
    }
    let tool_call = ToolCallUpdate::new(ToolCallId::new(PERMISSION_TOOL_CALL_ID), fields);
    let request = RequestPermissionRequest::new(session_id.clone(), tool_call, permission.options);
    log.lock()
        .expect("script log lock")
        .permission_requests
        .push(request.clone());
    let task_cx = cx.clone();
    let task_log = std::sync::Arc::clone(log);
    cx.spawn(async move {
        let response = task_cx.send_request(request).block_task().await?;
        task_log
            .lock()
            .expect("script log lock")
            .permission_outcomes
            .push(response.outcome);
        send_updates(&task_cx, &session_id, &after)?;
        responder.respond(PromptResponse::new(stop_reason))
    })
}

pub(super) fn script_set_config(
    request: SetSessionConfigOptionRequest,
    responder: Responder<SetSessionConfigOptionResponse>,
    cx: ConnectionTo<Client>,
    options: &ScriptOptions,
    log: &SharedLog,
) -> Result<()> {
    let config_options = {
        let mut log = log.lock().expect("script log lock");
        log.request_order.push("set_config");
        log.set_config_requests.push(request.clone());
        update_script_config(&mut log, &request);
        options
            .config_reply_options
            .clone()
            .unwrap_or_else(|| log.agent_config_options.clone().unwrap_or_default())
    };
    send_script_events(&cx, &options.pre_set_config_events)?;
    responder.respond(SetSessionConfigOptionResponse::new(config_options))?;
    send_script_events(&cx, &options.post_set_config_events)
}

fn update_script_config(log: &mut ScriptLog, request: &SetSessionConfigOptionRequest) {
    let Some(value) = request.value.as_value_id() else {
        return;
    };
    let Some(options) = log.agent_config_options.as_mut() else {
        return;
    };
    let Some(option) = options
        .iter_mut()
        .find(|option| option.id == request.config_id)
    else {
        return;
    };
    if let SessionConfigKind::Select(select) = &mut option.kind {
        select.current_value = value.clone();
    }
    let is_mode = option.category.as_ref() == Some(&SessionConfigOptionCategory::Mode);
    if is_mode && let Some(modes) = log.agent_modes.as_mut() {
        modes.current_mode_id = SessionModeId::new(value.to_string());
    }
}

pub(super) fn script_set_mode(
    request: SetSessionModeRequest,
    responder: Responder<SetSessionModeResponse>,
    cx: ConnectionTo<Client>,
    options: &ScriptOptions,
    log: &SharedLog,
) -> Result<()> {
    send_script_events(&cx, &options.pre_set_mode_events)?;
    if options.fail_set_mode {
        return responder.respond_with_error(Error::invalid_params().data("scripted mode failure"));
    }
    let mut log = log.lock().expect("script log lock");
    log.request_order.push("set_mode");
    log.set_mode_requests.push(request.clone());
    if let Some(modes) = log.agent_modes.as_mut() {
        modes.current_mode_id = request.mode_id;
    }
    responder.respond(SetSessionModeResponse::new())
}

fn send_script_events(cx: &ConnectionTo<Client>, events: &[(String, SessionUpdate)]) -> Result<()> {
    for (session_id, update) in events {
        cx.send_notification(SessionNotification::new(session_id.clone(), update.clone()))?;
    }
    Ok(())
}

fn send_updates(
    cx: &ConnectionTo<Client>,
    session_id: &SessionId,
    updates: &[SessionUpdate],
) -> Result<()> {
    for update in updates {
        cx.send_notification(SessionNotification::new(session_id.clone(), update.clone()))?;
    }
    Ok(())
}

struct WaitCancelRun {
    session_id: SessionId,
    before: Vec<SessionUpdate>,
    after: Vec<SessionUpdate>,
    delay: Option<Duration>,
    stop_reason: StopReason,
    ignore_cancel: bool,
}

fn run_wait_cancel(
    cx: &ConnectionTo<Client>,
    responder: Responder<PromptResponse>,
    run: WaitCancelRun,
    log: &SharedLog,
) -> Result<()> {
    let WaitCancelRun {
        session_id,
        before,
        after,
        delay,
        stop_reason,
        ignore_cancel,
    } = run;
    send_updates(cx, &session_id, &before)?;
    let (sender, receiver) = oneshot::channel();
    {
        let mut log = log.lock().expect("script log lock");
        log.cancel_sender = Some(sender);
        log.ignore_cancel = ignore_cancel;
    }
    let task_cx = cx.clone();
    cx.spawn(async move {
        if receiver.await.is_err() {
            return Ok(());
        }
        if let Some(delay) = delay {
            wait_delay(delay).await?;
        }
        send_updates(&task_cx, &session_id, &after)?;
        responder.respond(PromptResponse::new(stop_reason))
    })
}

pub(super) async fn wait_delay(delay: Duration) -> Result<()> {
    let (sender, receiver) = oneshot::channel();
    std::thread::Builder::new()
        .name("scripted-agent-delay".to_owned())
        .spawn(move || {
            std::thread::sleep(delay);
            // The waiting task may have dropped its receiver.
            let _ = sender.send(());
        })
        .map_err(Error::into_internal_error)?;
    receiver.await.map_err(Error::into_internal_error)
}

pub fn text_chunk(text: &str) -> SessionUpdate {
    SessionUpdate::AgentMessageChunk(ContentChunk::new(ContentBlock::Text(TextContent::new(
        text,
    ))))
}

pub fn thought_chunk(text: &str) -> SessionUpdate {
    SessionUpdate::AgentThoughtChunk(ContentChunk::new(ContentBlock::Text(TextContent::new(
        text,
    ))))
}

pub fn permission_option(id: &str, kind: PermissionOptionKind) -> PermissionOption {
    PermissionOption::new(id.to_owned(), id.to_owned(), kind)
}

pub fn selected_option(outcome: &RequestPermissionOutcome) -> Option<String> {
    match outcome {
        RequestPermissionOutcome::Selected(selected) => Some(selected.option_id.to_string()),
        _ => None,
    }
}

pub fn run_turn_scenario<F, T>(
    options: ScriptOptions,
    acp_options: raktar_provider_acp::AcpOptions,
    body: F,
) -> (T, SharedLog)
where
    F: AsyncFnOnce(&mut raktar_provider_acp::AcpConnection, raktar_provider_acp::SessionStart) -> T,
{
    match run_turn_scenario_with_limit(options, acp_options, TEST_TIMEOUT, body) {
        Ok(result) => result,
        Err(TestTimeout) => panic!("test timed out after {TEST_TIMEOUT:?}"),
    }
}

pub async fn run_one_turn(connection: &mut AcpConnection, request: TurnRequest) -> TurnEnd {
    try_run_turn(connection, request).await.expect("start turn")
}

pub async fn try_run_turn(
    connection: &mut AcpConnection,
    request: TurnRequest,
) -> Result<TurnEnd, AcpError> {
    connection.start_turn(request).await?;
    loop {
        let event = connection.next_turn_event().await.expect("turn event");
        if let TurnEvent::End(end) = event {
            return Ok(end);
        }
    }
}

pub fn run_turn_scenario_with_limit<F, T>(
    options: ScriptOptions,
    acp_options: raktar_provider_acp::AcpOptions,
    limit: Duration,
    body: F,
) -> Result<(T, SharedLog), TestTimeout>
where
    F: AsyncFnOnce(&mut raktar_provider_acp::AcpConnection, raktar_provider_acp::SessionStart) -> T,
{
    let body = async move |connection| {
        let connection: Result<raktar_provider_acp::AcpConnection, raktar_provider_acp::AcpError> =
            connection;
        let mut connection = connection.expect("connection");
        let _initialize = connection.initialize().await.expect("initialize");
        let session = connection
            .open_session(std::path::Path::new(env!("CARGO_MANIFEST_DIR")))
            .await
            .expect("open session");
        let result = body(&mut connection, session).await;
        connection.close().expect("close");
        result
    };
    run_scripted_scenario_with_limit(options, acp_options, limit, false, body)
}

async fn raw_timeout_peer(mut peer: PipeEnd, capabilities: &'static str) {
    while let Some(line) = peer.reader.next_line().await {
        let (Some("initialize"), Some(id)) = (extract_method(&line), extract_id(&line)) else {
            continue;
        };
        let response = format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":\"{id}\",\"result\":{{\"protocolVersion\":1,\"agentCapabilities\":{capabilities},\"agentInfo\":{{\"name\":\"raw-agent\",\"version\":\"1.0.0\"}}}}}}"
        );
        write_line(&mut peer.writer, &response)
            .await
            .expect("write raw response");
    }
}

pub async fn raw_session_new_timeout_peer(peer: PipeEnd) {
    raw_timeout_peer(peer, "{}").await;
}

pub async fn raw_session_load_timeout_peer(peer: PipeEnd) {
    raw_timeout_peer(peer, "{\"loadSession\":true}").await;
}

pub async fn raw_session_resume_timeout_peer(peer: PipeEnd) {
    raw_timeout_peer(peer, "{\"sessionCapabilities\":{\"resume\":{}}}").await;
}

pub async fn raw_rejected_initialize_peer(mut peer: PipeEnd) {
    while let Some(line) = peer.reader.next_line().await {
        let (Some("initialize"), Some(id)) = (extract_method(&line), extract_id(&line)) else {
            continue;
        };
        let response = format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":\"{id}\",\"error\":{{\"code\":-32602,\"message\":\"bad initialize params\"}}}}"
        );
        write_line(&mut peer.writer, &response)
            .await
            .expect("write raw response");
    }
}

struct RawTurn {
    session_id: &'static str,
    updates: &'static [&'static str],
    stop_reason: Option<&'static str>,
    close_after: bool,
}

async fn raw_turn_peer(mut peer: PipeEnd, script: RawTurn) {
    let initialize = r#"{"jsonrpc":"2.0","id":"__ID__","result":{"protocolVersion":1,"agentCapabilities":{},"agentInfo":{"name":"raw-agent","version":"1.0.0"}}}"#;
    while let Some(line) = peer.reader.next_line().await {
        let (Some(method), Some(id)) = (extract_method(&line), extract_id(&line)) else {
            continue;
        };
        match method {
            "initialize" => {
                let response = initialize.replace("__ID__", id);
                write_line(&mut peer.writer, &response)
                    .await
                    .expect("write raw response");
            }
            "session/new" => {
                let response = format!(
                    "{{\"jsonrpc\":\"2.0\",\"id\":\"{id}\",\"result\":{{\"sessionId\":\"{}\"}}}}",
                    script.session_id
                );
                write_line(&mut peer.writer, &response)
                    .await
                    .expect("write raw response");
            }
            "session/prompt" => {
                for update in script.updates {
                    write_line(&mut peer.writer, update)
                        .await
                        .expect("write update");
                }
                if let Some(stop_reason) = script.stop_reason {
                    let response = format!(
                        "{{\"jsonrpc\":\"2.0\",\"id\":\"{id}\",\"result\":{{\"stopReason\":\"{stop_reason}\"}}}}"
                    );
                    write_line(&mut peer.writer, &response)
                        .await
                        .expect("write prompt response");
                }
                if script.close_after {
                    peer.writer.close();
                    while peer.reader.next_line().await.is_some() {}
                    return;
                }
            }
            _ => {}
        }
    }
}

const BAD_UPDATE: &str = r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"native-bad","update":{"sessionUpdate":"unknown_update_kind","value":1}}}"#;
const GOOD_UPDATE: &str = r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"native-bad","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"continued"}}}}"#;
const PLAN_UPDATE: &str = r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"native-plan","update":{"sessionUpdate":"plan","entries":[{"content":"first step","priority":"high","status":"pending"},{"content":"cancelled step","priority":"medium","status":"cancelled"},{"content":"last step","priority":"low","status":"completed"}]}}}"#;

pub async fn raw_bad_update_peer(peer: PipeEnd) {
    let script = RawTurn {
        session_id: "native-bad",
        updates: &[BAD_UPDATE, GOOD_UPDATE],
        stop_reason: Some("end_turn"),
        close_after: false,
    };
    raw_turn_peer(peer, script).await;
}

pub async fn raw_cancelled_plan_peer(peer: PipeEnd) {
    let script = RawTurn {
        session_id: "native-plan",
        updates: &[PLAN_UPDATE],
        stop_reason: Some("end_turn"),
        close_after: false,
    };
    raw_turn_peer(peer, script).await;
}

pub async fn raw_cancelled_exit_peer(peer: PipeEnd) {
    let script = RawTurn {
        session_id: "native-exit",
        updates: &[],
        stop_reason: Some("cancelled"),
        close_after: true,
    };
    raw_turn_peer(peer, script).await;
}

pub async fn raw_exit_during_turn_peer(peer: PipeEnd) {
    let script = RawTurn {
        session_id: "native-exit-turn",
        updates: &[],
        stop_reason: None,
        close_after: true,
    };
    raw_turn_peer(peer, script).await;
}

pub async fn raw_permission_failure_peer(mut peer: PipeEnd, close_rx: oneshot::Receiver<()>) {
    let initialize = r#"{"jsonrpc":"2.0","id":"__ID__","result":{"protocolVersion":1,"agentCapabilities":{},"agentInfo":{"name":"raw-agent","version":"1.0.0"}}}"#;
    let permission = r#"{"jsonrpc":"2.0","id":"perm-1","method":"session/request_permission","params":{"sessionId":"native-perm","toolCall":{"toolCallId":"tool-1","title":"Run tool","kind":"execute","status":"pending"},"options":[{"optionId":"allow-1","name":"Allow","kind":"allow_once"},{"optionId":"reject-1","name":"Reject","kind":"reject_once"}]}}"#;
    while let Some(line) = peer.reader.next_line().await {
        let (Some(method), Some(id)) = (extract_method(&line), extract_id(&line)) else {
            continue;
        };
        match method {
            "initialize" => {
                write_line(&mut peer.writer, &initialize.replace("__ID__", id))
                    .await
                    .expect("write initialize response");
            }
            "session/new" => {
                let response = format!(
                    "{{\"jsonrpc\":\"2.0\",\"id\":\"{id}\",\"result\":{{\"sessionId\":\"native-perm\"}}}}"
                );
                write_line(&mut peer.writer, &response)
                    .await
                    .expect("write session response");
            }
            "session/prompt" => {
                write_line(&mut peer.writer, permission)
                    .await
                    .expect("write permission request");
                let _ = close_rx.await;
                peer.writer.close();
                while peer.reader.next_line().await.is_some() {}
                return;
            }
            _ => {}
        }
    }
}
