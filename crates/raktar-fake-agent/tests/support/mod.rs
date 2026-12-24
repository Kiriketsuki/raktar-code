#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use agent_client_protocol::schema::ProtocolVersion;
use agent_client_protocol::v1::schema::{
    CancelNotification, ContentBlock, ContentChunk, InitializeRequest, LoadSessionRequest,
    NewSessionRequest, PermissionOptionKind, PromptRequest, PromptResponse,
    RequestPermissionOutcome, RequestPermissionRequest, RequestPermissionResponse,
    SelectedPermissionOutcome, SessionId, SessionNotification, SessionUpdate, TextContent,
    ToolCall, ToolCallContent, ToolCallUpdate,
};
use agent_client_protocol::v1::{ConnectionTo, Responder};
use agent_client_protocol::{AcpAgent, AcpAgentConfig, Agent, Client, Error};
use futures::channel::oneshot;
use serde_json::Value;
pub const TEST_TIMEOUT: Duration = Duration::from_secs(10);
pub const WAIT_TOOL_ID: &str = "by-hand-wait";
pub const ASK_TOOL_ID: &str = "by-hand-ask";

pub struct TestFolder {
    path: PathBuf,
}

impl TestFolder {
    pub fn new(name: &str) -> Self {
        let pid = std::process::id();
        let path = std::env::temp_dir().join(format!("raktar-fake-agent-by-hand-{pid}-{name}"));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create test folder");
        Self { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn arg(&self) -> String {
        let path = self.path.display();
        format!("--by-hand={path}")
    }
}

impl Drop for TestFolder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[derive(Default, Clone)]
pub struct Log {
    pub initialize_load_session: Option<bool>,
    pub session_id: Option<SessionId>,
    pub new_session_config_options: Option<usize>,
    pub load_error: Option<Error>,
    pub updates: Vec<SessionUpdate>,
    pub permission_requests: Vec<RequestPermissionRequest>,
    pub prompt_results: Vec<Result<PromptResponse, Error>>,
}

#[derive(Clone)]
pub enum Start {
    New,
    Load(SessionId),
}

#[derive(Clone, Copy)]
pub enum Answer {
    Allow,
    Reject,
}

pub fn folder_args(folder: &TestFolder) -> Vec<String> {
    vec![folder.arg()]
}

pub fn fast_args(folder: &TestFolder) -> Vec<String> {
    vec![
        folder.arg(),
        "--by-hand-growth-ms".to_owned(),
        "1".to_owned(),
    ]
}

pub async fn run_scenario(
    args: &[String],
    cwd: &Path,
    start: Start,
    prompts: &[&str],
    answer: Option<Answer>,
) -> Log {
    let log = Arc::new(Mutex::new(Log::default()));
    let notification_log = Arc::clone(&log);
    let permission_log = Arc::clone(&log);
    let step_log = Arc::clone(&log);
    let cwd = cwd.to_path_buf();
    let prompts: Vec<String> = prompts.iter().map(|text| (*text).to_owned()).collect();
    let config =
        AcpAgentConfig::new(env!("CARGO_BIN_EXE_raktar-fake-agent")).args(args.iter().cloned());
    let agent = AcpAgent::new(config);
    Client
        .v1()
        .name("raktar-fake-agent-test")
        .on_receive_notification(
            async move |notification: SessionNotification, _cx| {
                notification_log
                    .lock()
                    .expect("log lock")
                    .updates
                    .push(notification.update);
                Ok(())
            },
            agent_client_protocol::on_receive_notification!(),
        )
        .on_receive_request(
            async move |request: RequestPermissionRequest, responder, _cx| {
                permission_log
                    .lock()
                    .expect("log lock")
                    .permission_requests
                    .push(request.clone());
                respond_permission(&request, responder, answer)
            },
            agent_client_protocol::on_receive_request!(),
        )
        .connect_with(agent, async move |cx| {
            run_steps(cx, &step_log, &cwd, start, &prompts).await
        })
        .await
        .expect("agent run");
    log.lock().expect("log lock").clone()
}

pub async fn run_steps(
    cx: ConnectionTo<Agent>,
    log: &Arc<Mutex<Log>>,
    cwd: &Path,
    start: Start,
    prompts: &[String],
) -> Result<(), Error> {
    let Some(session_id) = open_session(cx.clone(), log, cwd, start).await? else {
        return Ok(());
    };
    for text in prompts {
        prompt_once(&cx, log, &session_id, text).await;
    }
    Ok(())
}

pub async fn open_session(
    cx: ConnectionTo<Agent>,
    log: &Arc<Mutex<Log>>,
    cwd: &Path,
    start: Start,
) -> Result<Option<SessionId>, Error> {
    let initialize = cx
        .send_request(InitializeRequest::new(ProtocolVersion::V1))
        .block_task()
        .await?;
    log.lock().expect("log lock").initialize_load_session =
        Some(initialize.agent_capabilities.load_session);
    let session_id = match start {
        Start::New => {
            let session = cx
                .send_request(NewSessionRequest::new(cwd.to_path_buf()))
                .block_task()
                .await?;
            log.lock().expect("log lock").new_session_config_options =
                Some(session.config_options.as_ref().map_or(0, Vec::len));
            session.session_id
        }
        Start::Load(session_id) => {
            let request = LoadSessionRequest::new(session_id.clone(), cwd.to_path_buf());
            match cx.send_request(request).block_task().await {
                Ok(_) => session_id,
                Err(error) => {
                    log.lock().expect("log lock").load_error = Some(error);
                    return Ok(None);
                }
            }
        }
    };
    log.lock().expect("log lock").session_id = Some(session_id.clone());
    Ok(Some(session_id))
}

pub async fn prompt_once(
    cx: &ConnectionTo<Agent>,
    log: &Arc<Mutex<Log>>,
    session_id: &SessionId,
    text: &str,
) {
    let request = PromptRequest::new(
        session_id.clone(),
        vec![ContentBlock::Text(TextContent::new(text.to_owned()))],
    );
    let result = cx.send_request(request).block_task().await;
    log.lock().expect("log lock").prompt_results.push(result);
}

pub fn respond_permission(
    request: &RequestPermissionRequest,
    responder: Responder<RequestPermissionResponse>,
    answer: Option<Answer>,
) -> Result<(), Error> {
    let wanted = match answer {
        Some(Answer::Allow) => Some(PermissionOptionKind::AllowOnce),
        Some(Answer::Reject) => Some(PermissionOptionKind::RejectOnce),
        None => None,
    };
    let selected = wanted.and_then(|kind| {
        request
            .options
            .iter()
            .find(|option| option.kind == kind)
            .map(|option| option.option_id.clone())
    });
    let outcome = match selected {
        Some(option_id) => {
            RequestPermissionOutcome::Selected(SelectedPermissionOutcome::new(option_id))
        }
        None => RequestPermissionOutcome::Cancelled,
    };
    responder.respond(RequestPermissionResponse::new(outcome))
}

pub fn chunk_text(chunk: &ContentChunk) -> Option<String> {
    match &chunk.content {
        ContentBlock::Text(text) => Some(text.text.clone()),
        _ => None,
    }
}

pub fn agent_chunks(log: &Log) -> Vec<String> {
    log.updates
        .iter()
        .filter_map(|update| match update {
            SessionUpdate::AgentMessageChunk(chunk) => chunk_text(chunk),
            _ => None,
        })
        .collect()
}

pub fn agent_text(log: &Log) -> String {
    agent_chunks(log).concat()
}

pub fn prompt_ok(log: &Log, index: usize) -> &PromptResponse {
    log.prompt_results
        .get(index)
        .expect("prompt result")
        .as_ref()
        .expect("prompt response")
}

pub fn find_tool_call<'a>(log: &'a Log, tool_call_id: &str) -> Option<&'a ToolCall> {
    log.updates.iter().find_map(|update| match update {
        SessionUpdate::ToolCall(call) if call.tool_call_id.to_string() == tool_call_id => {
            Some(call)
        }
        _ => None,
    })
}

pub fn find_tool_update<'a>(log: &'a Log, tool_call_id: &str) -> Option<&'a ToolCallUpdate> {
    log.updates.iter().rev().find_map(|update| match update {
        SessionUpdate::ToolCallUpdate(update)
            if update.tool_call_id.to_string() == tool_call_id =>
        {
            Some(update)
        }
        _ => None,
    })
}

pub fn update_text(update: &ToolCallUpdate) -> Option<String> {
    let content = update.fields.content.as_ref()?;
    let text: String = content
        .iter()
        .filter_map(|item| match item {
            ToolCallContent::Content(content) => match &content.content {
                ContentBlock::Text(text) => Some(text.text.as_str()),
                _ => None,
            },
            _ => None,
        })
        .collect();
    (!text.is_empty()).then_some(text)
}

pub fn permission_diff(request: &RequestPermissionRequest) -> (String, Option<String>, String) {
    let content = request
        .tool_call
        .fields
        .content
        .as_deref()
        .expect("request content");
    content
        .iter()
        .find_map(|item| match item {
            ToolCallContent::Diff(diff) => Some((
                diff.path.to_string_lossy().into_owned(),
                diff.old_text.clone(),
                diff.new_text.clone(),
            )),
            _ => None,
        })
        .expect("diff content")
}

pub fn command_from_input(value: &Value) -> Option<&str> {
    value.get("command").and_then(Value::as_str)
}

pub fn assert_contains_all(text: &str, needles: &[&str]) {
    for needle in needles {
        assert!(text.contains(needle), "missing {needle:?} in {text:?}");
    }
}

pub fn files_in(folder: &Path) -> Vec<PathBuf> {
    fs::read_dir(folder)
        .expect("read test folder")
        .map(|entry| entry.expect("folder entry").path())
        .filter(|path| path.is_file())
        .collect()
}

pub fn handle_wait_update(
    log: &Arc<Mutex<Log>>,
    sender: &Arc<Mutex<Option<oneshot::Sender<()>>>>,
    notification: SessionNotification,
) {
    let is_wait = matches!(
        &notification.update,
        SessionUpdate::ToolCall(call) if call.tool_call_id.to_string() == WAIT_TOOL_ID
    );
    log.lock()
        .expect("log lock")
        .updates
        .push(notification.update);
    if is_wait && let Some(sender) = sender.lock().expect("signal lock").take() {
        let _ = sender.send(());
    }
}

pub async fn run_wait_session(
    cx: ConnectionTo<Agent>,
    log: &Arc<Mutex<Log>>,
    cwd: PathBuf,
    seen_rx: oneshot::Receiver<()>,
) -> Result<(), Error> {
    let _initialize = cx
        .send_request(InitializeRequest::new(ProtocolVersion::V1))
        .block_task()
        .await?;
    let session = cx
        .send_request(NewSessionRequest::new(cwd))
        .block_task()
        .await?;
    let session_id = session.session_id;
    let prompt_cx = cx.clone();
    let cancel_cx = cx.clone();
    let prompt_session = session_id.clone();
    let prompt = async move {
        prompt_cx
            .send_request(PromptRequest::new(
                prompt_session,
                vec![ContentBlock::Text(TextContent::new("wait"))],
            ))
            .block_task()
            .await
    };
    let cancel = async move {
        let _ = seen_rx.await;
        cancel_cx.send_notification(CancelNotification::new(session_id))?;
        Ok::<(), Error>(())
    };
    let (prompt_result, _) = futures::join!(prompt, cancel);
    log.lock()
        .expect("log lock")
        .prompt_results
        .push(prompt_result);
    Ok(())
}

pub async fn run_wait(folder: &TestFolder) -> Log {
    let log = Arc::new(Mutex::new(Log::default()));
    let handler_log = Arc::clone(&log);
    let step_log = Arc::clone(&log);
    let (sender, receiver) = oneshot::channel::<()>();
    let sender = Arc::new(Mutex::new(Some(sender)));
    let config =
        AcpAgentConfig::new(env!("CARGO_BIN_EXE_raktar-fake-agent")).args(folder_args(folder));
    let agent = AcpAgent::new(config);
    let cwd = folder.path().to_path_buf();
    Client
        .v1()
        .name("raktar-fake-agent-test")
        .on_receive_notification(
            async move |notification: SessionNotification, _cx| {
                handle_wait_update(&handler_log, &sender, notification);
                Ok(())
            },
            agent_client_protocol::on_receive_notification!(),
        )
        .connect_with(agent, async move |cx| {
            run_wait_session(cx, &step_log, cwd, receiver).await
        })
        .await
        .expect("agent run");
    log.lock().expect("log lock").clone()
}
