#![allow(dead_code)]

use std::io;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};

use agent_client_protocol::v1::Responder;
use agent_client_protocol::v1::schema::{
    AgentCapabilities, AuthMethod, DeleteSessionRequest, DeleteSessionResponse, Implementation,
    InitializeRequest, InitializeResponse, LoadSessionRequest, LoadSessionResponse,
    NewSessionRequest, NewSessionResponse, ResumeSessionRequest, ResumeSessionResponse,
    SessionCapabilities, SessionConfigOption, SessionDeleteCapabilities, SessionForkCapabilities,
    SessionResumeCapabilities,
};
use agent_client_protocol::{Agent, ByteStreams, Error, Result};
use futures::StreamExt as _;
use futures::channel::mpsc;
use futures::io::{AsyncRead, AsyncWrite};

pub fn block_on<F: std::future::Future>(future: F) -> F::Output {
    futures::executor::block_on(future)
}

pub struct PipeEnd {
    pub reader: MemoryReader,
    pub writer: MemoryWriter,
}

pub fn memory_pipe() -> (PipeEnd, PipeEnd) {
    let (client_tx, agent_rx) = mpsc::unbounded();
    let (agent_tx, client_rx) = mpsc::unbounded();
    let client = PipeEnd {
        reader: MemoryReader::new(client_rx),
        writer: MemoryWriter::new(client_tx),
    };
    let agent = PipeEnd {
        reader: MemoryReader::new(agent_rx),
        writer: MemoryWriter::new(agent_tx),
    };
    (client, agent)
}

pub struct MemoryReader {
    receiver: mpsc::UnboundedReceiver<String>,
    pending: Vec<u8>,
}

impl MemoryReader {
    fn new(receiver: mpsc::UnboundedReceiver<String>) -> Self {
        Self {
            receiver,
            pending: Vec::new(),
        }
    }

    pub async fn next_line(&mut self) -> Option<String> {
        self.receiver.next().await
    }
}

impl AsyncRead for MemoryReader {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut [u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        if this.pending.is_empty() {
            match this.receiver.poll_next_unpin(cx) {
                Poll::Ready(Some(line)) => {
                    let mut bytes = line.into_bytes();
                    bytes.push(b'\n');
                    this.pending = bytes;
                }
                Poll::Ready(None) => return Poll::Ready(Ok(0)),
                Poll::Pending => return Poll::Pending,
            }
        }
        let count = this.pending.len().min(buf.len());
        buf[..count].copy_from_slice(&this.pending[..count]);
        this.pending.drain(..count);
        Poll::Ready(Ok(count))
    }
}

pub struct MemoryWriter {
    sender: Option<mpsc::UnboundedSender<String>>,
    buffer: Vec<u8>,
}

impl MemoryWriter {
    fn new(sender: mpsc::UnboundedSender<String>) -> Self {
        Self {
            sender: Some(sender),
            buffer: Vec::new(),
        }
    }

    pub fn close(&mut self) {
        self.sender = None;
    }
}

impl AsyncWrite for MemoryWriter {
    fn poll_write(
        self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        this.buffer.extend_from_slice(buf);
        while let Some(index) = this.buffer.iter().position(|byte| *byte == b'\n') {
            let line: Vec<u8> = this.buffer.drain(..=index).collect();
            let text = String::from_utf8_lossy(&line[..line.len() - 1])
                .trim_end_matches('\r')
                .to_owned();
            let Some(sender) = this.sender.as_ref() else {
                return Poll::Ready(Err(io::Error::new(
                    io::ErrorKind::BrokenPipe,
                    "memory pipe closed",
                )));
            };
            if sender.unbounded_send(text).is_err() {
                return Poll::Ready(Err(io::Error::new(
                    io::ErrorKind::BrokenPipe,
                    "memory pipe closed",
                )));
            }
        }
        Poll::Ready(Ok(buf.len()))
    }

    fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_close(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.get_mut().close();
        Poll::Ready(Ok(()))
    }
}

pub async fn write_line(writer: &mut MemoryWriter, line: &str) -> io::Result<()> {
    use futures::AsyncWriteExt as _;
    writer.write_all(line.as_bytes()).await?;
    writer.write_all(b"\n").await?;
    writer.flush().await
}

fn extract_id(line: &str) -> Option<&str> {
    let start = line.find("\"id\":\"")? + "\"id\":\"".len();
    let rest = &line[start..];
    let end = rest.find('"')?;
    Some(&rest[..end])
}

fn extract_method(line: &str) -> Option<&str> {
    let start = line.find("\"method\":\"")? + "\"method\":\"".len();
    let rest = &line[start..];
    let end = rest.find('"')?;
    Some(&rest[..end])
}

pub async fn raw_malformed_response(mut peer: PipeEnd) {
    let Some(request) = peer.reader.next_line().await else {
        return;
    };
    let Some(id) = extract_id(&request) else {
        return;
    };
    let line = format!("{{\"jsonrpc\":\"2.0\",\"id\":\"{id}\",\"result\":17}}");
    write_line(&mut peer.writer, &line)
        .await
        .expect("write malformed response");
    while peer.reader.next_line().await.is_some() {}
}

pub async fn raw_close_after_first_request(mut peer: PipeEnd) {
    let _ = peer.reader.next_line().await;
    peer.writer.close();
    while peer.reader.next_line().await.is_some() {}
}

pub async fn raw_silent_peer(mut peer: PipeEnd) {
    while peer.reader.next_line().await.is_some() {}
}

pub async fn raw_delete_timeout_peer(mut peer: PipeEnd) {
    const INITIALIZE: &str = r#"{"jsonrpc":"2.0","id":"__ID__","result":{"protocolVersion":1,"agentCapabilities":{"sessionCapabilities":{"delete":{}}},"agentInfo":{"name":"raw-agent","version":"1.0.0"}}}"#;
    const NEW_SESSION: &str =
        r#"{"jsonrpc":"2.0","id":"__ID__","result":{"sessionId":"native-12"}}"#;
    while let Some(line) = peer.reader.next_line().await {
        let Some(method) = extract_method(&line) else {
            continue;
        };
        let Some(id) = extract_id(&line) else {
            continue;
        };
        let response = match method {
            "initialize" => INITIALIZE.replace("__ID__", id),
            "session/new" => NEW_SESSION.replace("__ID__", id),
            _ => continue,
        };
        write_line(&mut peer.writer, &response)
            .await
            .expect("write raw response");
    }
}

#[derive(Clone)]
pub struct ScriptOptions {
    pub agent_name: String,
    pub agent_version: String,
    pub load_session: bool,
    pub resume: bool,
    pub fork: bool,
    pub delete: bool,
    pub auth_methods: Vec<AuthMethod>,
    pub require_sign_in: bool,
    pub new_session_id: String,
    pub config_options: Option<Vec<SessionConfigOption>>,
}

impl Default for ScriptOptions {
    fn default() -> Self {
        Self {
            agent_name: "scripted-agent".to_owned(),
            agent_version: "1.0.0".to_owned(),
            load_session: false,
            resume: false,
            fork: false,
            delete: false,
            auth_methods: Vec::new(),
            require_sign_in: false,
            new_session_id: "scripted-session".to_owned(),
            config_options: None,
        }
    }
}

#[derive(Default)]
pub struct ScriptLog {
    pub initialize_requests: Vec<InitializeRequest>,
    pub new_session_requests: Vec<NewSessionRequest>,
    pub load_requests: Vec<LoadSessionRequest>,
    pub resume_requests: Vec<ResumeSessionRequest>,
    pub delete_requests: Vec<DeleteSessionRequest>,
}

pub type SharedLog = Arc<Mutex<ScriptLog>>;

pub async fn run_scripted_agent(
    peer: PipeEnd,
    options: ScriptOptions,
    log: SharedLog,
) -> Result<()> {
    let init_options = options.clone();
    let init_log = Arc::clone(&log);
    let new_options = options.clone();
    let new_log = Arc::clone(&log);
    let load_options = options.clone();
    let load_log = Arc::clone(&log);
    let resume_options = options.clone();
    let resume_log = Arc::clone(&log);
    let delete_options = options;
    let delete_log = log;

    Agent
        .v1()
        .name("raktar-scripted-agent")
        .on_receive_request(
            async move |request: InitializeRequest, responder, _cx| {
                script_initialize(request, responder, &init_options, &init_log)
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |request: NewSessionRequest, responder, _cx| {
                script_new_session(request, responder, &new_options, &new_log)
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |request: LoadSessionRequest, responder, _cx| {
                script_load(request, responder, &load_options, &load_log)
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |request: ResumeSessionRequest, responder, _cx| {
                script_resume(request, responder, &resume_options, &resume_log)
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_request(
            async move |request: DeleteSessionRequest, responder, _cx| {
                script_delete(request, responder, &delete_options, &delete_log)
            },
            agent_client_protocol::on_receive_request!(),
        )
        .connect_to(ByteStreams::new(peer.writer, peer.reader))
        .await
}

fn script_initialize(
    request: InitializeRequest,
    responder: Responder<InitializeResponse>,
    options: &ScriptOptions,
    log: &SharedLog,
) -> Result<()> {
    log.lock()
        .expect("script log lock")
        .initialize_requests
        .push(request.clone());
    let mut session = SessionCapabilities::new();
    if options.delete {
        session = session.delete(SessionDeleteCapabilities::new());
    }
    if options.resume {
        session = session.resume(SessionResumeCapabilities::new());
    }
    if options.fork {
        session = session.fork(SessionForkCapabilities::new());
    }
    let capabilities = AgentCapabilities::new()
        .load_session(options.load_session)
        .session_capabilities(session);
    responder.respond(
        InitializeResponse::new(request.protocol_version)
            .agent_capabilities(capabilities)
            .auth_methods(options.auth_methods.clone())
            .agent_info(Implementation::new(
                options.agent_name.clone(),
                options.agent_version.clone(),
            )),
    )
}

fn script_new_session(
    request: NewSessionRequest,
    responder: Responder<NewSessionResponse>,
    options: &ScriptOptions,
    log: &SharedLog,
) -> Result<()> {
    log.lock()
        .expect("script log lock")
        .new_session_requests
        .push(request);
    if options.require_sign_in {
        return responder.respond_with_error(Error::auth_required());
    }
    responder.respond(
        NewSessionResponse::new(options.new_session_id.clone())
            .config_options(options.config_options.clone()),
    )
}

fn script_load(
    request: LoadSessionRequest,
    responder: Responder<LoadSessionResponse>,
    options: &ScriptOptions,
    log: &SharedLog,
) -> Result<()> {
    if !options.load_session {
        return responder.respond_with_error(Error::method_not_found());
    }
    log.lock()
        .expect("script log lock")
        .load_requests
        .push(request);
    if options.require_sign_in {
        return responder.respond_with_error(Error::auth_required());
    }
    responder.respond(LoadSessionResponse::new().config_options(options.config_options.clone()))
}

fn script_resume(
    request: ResumeSessionRequest,
    responder: Responder<ResumeSessionResponse>,
    options: &ScriptOptions,
    log: &SharedLog,
) -> Result<()> {
    if !options.resume {
        return responder.respond_with_error(Error::method_not_found());
    }
    log.lock()
        .expect("script log lock")
        .resume_requests
        .push(request);
    if options.require_sign_in {
        return responder.respond_with_error(Error::auth_required());
    }
    responder.respond(ResumeSessionResponse::new().config_options(options.config_options.clone()))
}

fn script_delete(
    request: DeleteSessionRequest,
    responder: Responder<DeleteSessionResponse>,
    options: &ScriptOptions,
    log: &SharedLog,
) -> Result<()> {
    if !options.delete {
        return responder.respond_with_error(Error::method_not_found());
    }
    log.lock()
        .expect("script log lock")
        .delete_requests
        .push(request);
    responder.respond(DeleteSessionResponse::new())
}

pub fn flat_model_options(
    current: &str,
    models: &[(&str, &str)],
) -> Option<Vec<SessionConfigOption>> {
    use agent_client_protocol::v1::schema::{
        SessionConfigOptionCategory, SessionConfigSelectOption, SessionConfigSelectOptions,
    };
    let options = models
        .iter()
        .map(|(id, name)| SessionConfigSelectOption::new((*id).to_owned(), *name))
        .collect::<Vec<_>>();
    Some(vec![
        SessionConfigOption::select(
            "model",
            "Model",
            current.to_owned(),
            SessionConfigSelectOptions::Ungrouped(options),
        )
        .category(SessionConfigOptionCategory::Model),
    ])
}

pub type ModelChoice<'a> = (&'a str, &'a str);
pub type ModelGroup<'a> = (&'a str, &'a str, &'a [ModelChoice<'a>]);

pub fn grouped_model_options(
    current: &str,
    groups: &[ModelGroup<'_>],
) -> Option<Vec<SessionConfigOption>> {
    use agent_client_protocol::v1::schema::{
        SessionConfigOptionCategory, SessionConfigSelectGroup, SessionConfigSelectOption,
        SessionConfigSelectOptions,
    };
    let groups = groups
        .iter()
        .map(|(group_id, group_name, models)| {
            let options = models
                .iter()
                .map(|(id, name)| SessionConfigSelectOption::new((*id).to_owned(), *name))
                .collect::<Vec<_>>();
            SessionConfigSelectGroup::new((*group_id).to_owned(), *group_name, options)
        })
        .collect::<Vec<_>>();
    Some(vec![
        SessionConfigOption::select(
            "model",
            "Model",
            current.to_owned(),
            SessionConfigSelectOptions::Grouped(groups),
        )
        .category(SessionConfigOptionCategory::Model),
    ])
}

pub fn run_scripted_scenario<F, T>(
    options: ScriptOptions,
    acp_options: raktar_provider_acp::AcpOptions,
    body: F,
) -> (T, SharedLog)
where
    F: AsyncFnOnce(Result<raktar_provider_acp::AcpConnection, raktar_provider_acp::AcpError>) -> T,
{
    let (client_pipe, agent_pipe) = memory_pipe();
    let log: SharedLog = Arc::new(Mutex::new(ScriptLog::default()));
    let agent_log = Arc::clone(&log);
    let agent_future = run_scripted_agent(agent_pipe, options, agent_log);
    let body_future = async move {
        let connection = raktar_provider_acp::AcpConnection::open(
            client_pipe.writer,
            client_pipe.reader,
            acp_options,
        )
        .await;
        body(connection).await
    };
    let (agent_result, body_result) = block_on(futures::future::join(agent_future, body_future));
    agent_result.expect("scripted agent connection");
    (body_result, log)
}

pub fn run_raw_scenario<PF, P, F, T>(
    peer_builder: PF,
    acp_options: raktar_provider_acp::AcpOptions,
    body: F,
) -> T
where
    PF: FnOnce(PipeEnd) -> P,
    P: std::future::Future<Output = ()>,
    F: AsyncFnOnce(Result<raktar_provider_acp::AcpConnection, raktar_provider_acp::AcpError>) -> T,
{
    let (client_pipe, agent_pipe) = memory_pipe();
    let peer_future = peer_builder(agent_pipe);
    let body_future = async move {
        let connection = raktar_provider_acp::AcpConnection::open(
            client_pipe.writer,
            client_pipe.reader,
            acp_options,
        )
        .await;
        body(connection).await
    };
    let ((), result) = block_on(futures::future::join(peer_future, body_future));
    result
}
