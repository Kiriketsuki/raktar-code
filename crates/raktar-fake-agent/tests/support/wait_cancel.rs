use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use agent_client_protocol::schema::ProtocolVersion;
use agent_client_protocol::v1::ConnectionTo;
use agent_client_protocol::v1::schema::{
    CancelNotification, ContentBlock, InitializeRequest, NewSessionRequest, PromptRequest,
    PromptResponse, SessionId, SessionNotification, SessionUpdate, SetSessionModeRequest,
    TextContent,
};
use agent_client_protocol::{AcpAgent, AcpAgentConfig, Agent, Client, Error};
use futures::channel::oneshot;

use super::{Log, Start, TestFolder, agent_text, folder_args, open_session};

pub const WAIT_TOOL_ID: &str = "by-hand-wait";
const LONG_STOP_GROWTH_MS: &str = "10000";
const PROBE_MODE_ID: &str = "probe-mode";

#[derive(Default, Clone)]
pub struct LongThenWaitOutcome {
    pub log: Log,
    pub long_text: String,
    pub wait_stayed_open: bool,
}

fn handle_wait_update(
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
        // The receiver is dropped if the prompt ended before this update arrived.
        let _ = sender.send(());
    }
}

async fn run_wait_session(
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
    log.lock().expect("log lock").session_id = Some(session_id.clone());
    let prompt_result = cancel_prompt_after(cx, session_id, "wait", seen_rx).await?;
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

fn handle_long_then_wait_update(
    log: &Arc<Mutex<Log>>,
    long_sender: &Arc<Mutex<Option<oneshot::Sender<()>>>>,
    wait_sender: &Arc<Mutex<Option<oneshot::Sender<()>>>>,
    notification: SessionNotification,
) {
    let is_chunk = matches!(&notification.update, SessionUpdate::AgentMessageChunk(_));
    let is_wait = matches!(
        &notification.update,
        SessionUpdate::ToolCall(call) if call.tool_call_id.to_string() == WAIT_TOOL_ID
    );
    log.lock()
        .expect("log lock")
        .updates
        .push(notification.update);
    if is_chunk && let Some(sender) = long_sender.lock().expect("signal lock").take() {
        // The receiver is dropped if the prompt ended before the first chunk arrived.
        let _ = sender.send(());
    }
    if is_wait && let Some(sender) = wait_sender.lock().expect("signal lock").take() {
        // The receiver is dropped if the wait prompt ended before the wait tool arrived.
        let _ = sender.send(());
    }
}

async fn run_long_stop_then_wait_session(
    cx: ConnectionTo<Agent>,
    log: &Arc<Mutex<Log>>,
    cwd: PathBuf,
    long_seen_rx: oneshot::Receiver<()>,
    wait_seen_rx: oneshot::Receiver<()>,
) -> Result<(String, bool), Error> {
    let Some(session_id) = open_session(cx.clone(), log, &cwd, Start::New).await? else {
        return Ok((String::new(), false));
    };
    let long_result =
        cancel_prompt_after(cx.clone(), session_id.clone(), "long", long_seen_rx).await?;
    let long_text = {
        let mut guard = log.lock().expect("log lock");
        guard.prompt_results.push(long_result);
        agent_text(&guard)
    };
    let wait_stayed_open = run_wait_and_verify_hold(cx, log, session_id, wait_seen_rx).await?;
    Ok((long_text, wait_stayed_open))
}

async fn cancel_prompt_after(
    cx: ConnectionTo<Agent>,
    session_id: SessionId,
    text: &str,
    seen_rx: oneshot::Receiver<()>,
) -> Result<Result<PromptResponse, Error>, Error> {
    let prompt_cx = cx.clone();
    let prompt_session = session_id.clone();
    let text = text.to_owned();
    let prompt = async move {
        prompt_cx
            .send_request(PromptRequest::new(
                prompt_session,
                vec![ContentBlock::Text(TextContent::new(text))],
            ))
            .block_task()
            .await
    };
    tokio::pin!(prompt);
    let signal = tokio::select! {
        result = &mut prompt => return Ok(result),
        signal = seen_rx => signal,
    };
    if signal.is_err() {
        return Ok(prompt.await);
    }
    cx.send_notification(CancelNotification::new(session_id))?;
    Ok(prompt.await)
}

async fn run_wait_and_verify_hold(
    cx: ConnectionTo<Agent>,
    log: &Arc<Mutex<Log>>,
    session_id: SessionId,
    wait_seen_rx: oneshot::Receiver<()>,
) -> Result<bool, Error> {
    let prompt_cx = cx.clone();
    let prompt_session = session_id.clone();
    let wait_prompt = async move {
        prompt_cx
            .send_request(PromptRequest::new(
                prompt_session,
                vec![ContentBlock::Text(TextContent::new("wait"))],
            ))
            .block_task()
            .await
    };
    tokio::pin!(wait_prompt);
    let saw_tool = tokio::select! {
        result = &mut wait_prompt => {
            log.lock().expect("log lock").prompt_results.push(result);
            false
        }
        signal = wait_seen_rx => signal.is_ok(),
    };
    if !saw_tool {
        return Ok(false);
    }
    if !probe_wait_stays_open(&cx, log, &session_id, &mut wait_prompt).await? {
        return Ok(false);
    }
    cx.send_notification(CancelNotification::new(session_id))?;
    let wait_result = wait_prompt.await;
    log.lock()
        .expect("log lock")
        .prompt_results
        .push(wait_result);
    Ok(true)
}

async fn probe_wait_stays_open<F>(
    cx: &ConnectionTo<Agent>,
    log: &Arc<Mutex<Log>>,
    session_id: &SessionId,
    wait_prompt: &mut std::pin::Pin<&mut F>,
) -> Result<bool, Error>
where
    F: std::future::Future<Output = Result<PromptResponse, Error>>,
{
    let probe = cx
        .send_request(SetSessionModeRequest::new(
            session_id.clone(),
            PROBE_MODE_ID,
        ))
        .block_task();
    tokio::select! {
        biased;
        result = wait_prompt => {
            log.lock().expect("log lock").prompt_results.push(result);
            Ok(false)
        }
        probe_result = probe => {
            probe_result?;
            Ok(true)
        }
    }
}

pub async fn run_long_stop_then_wait(folder: &TestFolder) -> LongThenWaitOutcome {
    let log = Arc::new(Mutex::new(Log::default()));
    let handler_log = Arc::clone(&log);
    let step_log = Arc::clone(&log);
    let (long_tx, long_rx) = oneshot::channel::<()>();
    let (wait_tx, wait_rx) = oneshot::channel::<()>();
    let long_sender = Arc::new(Mutex::new(Some(long_tx)));
    let wait_sender = Arc::new(Mutex::new(Some(wait_tx)));
    let args = vec![
        folder.arg(),
        "--by-hand-growth-ms".to_owned(),
        LONG_STOP_GROWTH_MS.to_owned(),
    ];
    let config = AcpAgentConfig::new(env!("CARGO_BIN_EXE_raktar-fake-agent")).args(args);
    let agent = AcpAgent::new(config);
    let cwd = folder.path().to_path_buf();
    let (long_text, wait_stayed_open) = Client
        .v1()
        .name("raktar-fake-agent-test")
        .on_receive_notification(
            async move |notification: SessionNotification, _cx| {
                handle_long_then_wait_update(
                    &handler_log,
                    &long_sender,
                    &wait_sender,
                    notification,
                );
                Ok(())
            },
            agent_client_protocol::on_receive_notification!(),
        )
        .connect_with(agent, async move |cx| {
            run_long_stop_then_wait_session(cx, &step_log, cwd, long_rx, wait_rx).await
        })
        .await
        .expect("agent run");
    LongThenWaitOutcome {
        log: log.lock().expect("log lock").clone(),
        long_text,
        wait_stayed_open,
    }
}
