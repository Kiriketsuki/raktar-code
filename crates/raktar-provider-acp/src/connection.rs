//! ACP connection over caller-supplied byte streams and session start calls.

use std::path::Path;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use agent_client_protocol::schema::ProtocolVersion;
use agent_client_protocol::v1::ConnectionTo;
use agent_client_protocol::v1::schema::{
    ClientCapabilities, DeleteSessionRequest, FileSystemCapabilities, Implementation,
    InitializeRequest, InitializeResponse, LoadSessionRequest, NewSessionRequest,
    ResumeSessionRequest, SessionId,
};
use agent_client_protocol::{
    Agent, ByteStreams, Client, Error as SdkError, ErrorCode, JsonRpcRequest, v1,
};
use futures::channel::oneshot;
use futures::io::{AsyncRead, AsyncWrite};

use crate::capabilities::{AgentSupport, CapabilityReport};
use crate::error::{AcpError, from_protocol_error};
use crate::models::{ModelList, read_models};
use crate::timeout::{WaitError, run_with_timeout};
use crate::{INITIALIZE_TIMEOUT, SESSION_DELETE_TIMEOUT};

const CLIENT_NAME: &str = "raktar-code";
const CLIENT_VERSION: &str = env!("CARGO_PKG_VERSION");
const CONNECTION_THREAD_NAME: &str = "raktar-acp-connection";

/// Timeouts and limits of one driver connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AcpOptions {
    pub initialize_timeout: Duration,
    pub delete_timeout: Duration,
}

impl Default for AcpOptions {
    fn default() -> Self {
        Self {
            initialize_timeout: INITIALIZE_TIMEOUT,
            delete_timeout: SESSION_DELETE_TIMEOUT,
        }
    }
}

/// Agent name and version from the initialize reply.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AgentIdentity {
    pub name: Option<String>,
    pub version: Option<String>,
}

/// Values returned by the initialize handshake.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InitializeOutcome {
    pub agent: AgentIdentity,
    pub auth_methods: Vec<String>,
    pub capabilities: CapabilityReport,
}

/// Values returned when a session opens or reactivates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionStart {
    pub native_conversation_id: String,
    pub models: ModelList,
    pub capabilities: CapabilityReport,
}

/// One ACP connection driven on a background thread.
pub struct AcpConnection {
    cx: ConnectionTo<Agent>,
    options: AcpOptions,
    support: Option<AgentSupport>,
    auth_methods: Vec<String>,
    shutdown: Option<oneshot::Sender<()>>,
    thread: Option<JoinHandle<Result<(), SdkError>>>,
}

impl AcpConnection {
    /// Connect the driver to a pair of async byte streams.
    pub async fn open<W, R>(outgoing: W, incoming: R, options: AcpOptions) -> Result<Self, AcpError>
    where
        W: AsyncWrite + Send + 'static,
        R: AsyncRead + Send + 'static,
    {
        let (ready_tx, ready_rx) = oneshot::channel();
        let (shutdown_tx, shutdown_rx) = oneshot::channel();
        let thread = thread::Builder::new()
            .name(CONNECTION_THREAD_NAME.to_owned())
            .spawn(move || {
                futures::executor::block_on(run_connection(
                    outgoing,
                    incoming,
                    ready_tx,
                    shutdown_rx,
                ))
            })
            .map_err(|_| AcpError::Internal)?;
        match ready_rx.await {
            Ok(cx) => Ok(Self {
                cx,
                options,
                support: None,
                auth_methods: Vec::new(),
                shutdown: Some(shutdown_tx),
                thread: Some(thread),
            }),
            Err(_) => match thread.join() {
                Ok(Ok(())) => Err(AcpError::TransportClosed),
                Ok(Err(error)) => Err(from_protocol_error(&error, &[])),
                Err(_) => Err(AcpError::Internal),
            },
        }
    }

    /// Send ACP initialize and record the agent identity and capabilities.
    pub async fn initialize(&mut self) -> Result<InitializeOutcome, AcpError> {
        let capabilities = ClientCapabilities::new()
            .fs(FileSystemCapabilities::new()
                .read_text_file(false)
                .write_text_file(false))
            .terminal(false);
        let request = InitializeRequest::new(ProtocolVersion::V1)
            .client_capabilities(capabilities)
            .client_info(Implementation::new(CLIENT_NAME, CLIENT_VERSION));
        let response = self
            .request_with_timeout(
                request,
                self.options.initialize_timeout,
                AcpError::InitializeTimeout,
            )
            .await?;
        let support = self.record_initialize(&response);
        Ok(InitializeOutcome {
            agent: identity_from(&response),
            auth_methods: self.auth_methods.clone(),
            capabilities: CapabilityReport::base().with_agent(support),
        })
    }

    /// Open a new conversation with ACP session/new.
    pub async fn open_session(&mut self, folder: &Path) -> Result<SessionStart, AcpError> {
        let support = self.support.ok_or(AcpError::NotInitialized)?;
        validate_folder(folder)?;
        let request = NewSessionRequest::new(folder);
        let response = self.request(request).await?;
        let native_id = validated_session_id(&response.session_id)?;
        let models = read_models(response.config_options.as_deref());
        let capabilities = CapabilityReport::base()
            .with_agent(support)
            .with_session(models.offers_model_choice);
        Ok(SessionStart {
            native_conversation_id: native_id,
            models: models.models,
            capabilities,
        })
    }

    /// Reactivate a conversation with session/load or session/resume.
    pub async fn reactivate_session(
        &mut self,
        native_id: &str,
        folder: &Path,
    ) -> Result<SessionStart, AcpError> {
        let support = self.support.ok_or(AcpError::NotInitialized)?;
        validate_folder(folder)?;
        validate_native_id(native_id)?;
        let config_options = if support.load_session {
            let request = LoadSessionRequest::new(native_id.to_owned(), folder);
            self.request(request).await?.config_options
        } else if support.resume {
            let request = ResumeSessionRequest::new(native_id.to_owned(), folder);
            self.request(request).await?.config_options
        } else {
            return Err(AcpError::ReactivationUnsupported);
        };
        let models = read_models(config_options.as_deref());
        let capabilities = CapabilityReport::base()
            .with_agent(support)
            .with_session(models.offers_model_choice);
        Ok(SessionStart {
            native_conversation_id: native_id.to_owned(),
            models: models.models,
            capabilities,
        })
    }

    /// Delete a session with session/delete when the agent advertises it.
    pub async fn delete_session(&self, native_id: &str) -> Result<(), AcpError> {
        let support = self.support.ok_or(AcpError::NotInitialized)?;
        validate_native_id(native_id)?;
        if !support.delete {
            return Ok(());
        }
        let request = DeleteSessionRequest::new(native_id.to_owned());
        let future = self.cx.send_request(request).block_task();
        match run_with_timeout(self.options.delete_timeout, future).await {
            Ok(Ok(_)) => Ok(()),
            Ok(Err(error)) if error.code == ErrorCode::RESOURCE_NOT_FOUND => Ok(()),
            Ok(Err(error)) => Err(from_protocol_error(&error, &self.auth_methods)),
            Err(WaitError::Elapsed) => Err(AcpError::DeleteTimeout),
            Err(WaitError::TimerSpawnFailed) => Err(AcpError::Internal),
        }
    }

    /// Close the connection and wait for its driver thread to end.
    pub fn close(mut self) -> Result<(), AcpError> {
        self.signal_shutdown();
        let Some(thread) = self.thread.take() else {
            return Ok(());
        };
        match thread.join() {
            Ok(Ok(())) => Ok(()),
            Ok(Err(error)) => Err(from_protocol_error(&error, &[])),
            Err(_) => Err(AcpError::Internal),
        }
    }

    fn record_initialize(&mut self, response: &InitializeResponse) -> AgentSupport {
        self.auth_methods = response
            .auth_methods
            .iter()
            .map(|method| method.name().to_owned())
            .collect();
        let session = &response.agent_capabilities.session_capabilities;
        let support = AgentSupport {
            load_session: response.agent_capabilities.load_session,
            resume: session.resume.is_some(),
            fork: session.fork.is_some(),
            delete: session.delete.is_some(),
        };
        self.support = Some(support);
        support
    }

    async fn request<Req>(&self, request: Req) -> Result<Req::Response, AcpError>
    where
        Req: JsonRpcRequest,
    {
        self.cx
            .send_request(request)
            .block_task()
            .await
            .map_err(|error| from_protocol_error(&error, &self.auth_methods))
    }

    async fn request_with_timeout<Req>(
        &self,
        request: Req,
        limit: Duration,
        timeout: AcpError,
    ) -> Result<Req::Response, AcpError>
    where
        Req: JsonRpcRequest,
    {
        let future = self.cx.send_request(request).block_task();
        match run_with_timeout(limit, future).await {
            Ok(result) => result.map_err(|error| from_protocol_error(&error, &self.auth_methods)),
            Err(WaitError::Elapsed) => Err(timeout),
            Err(WaitError::TimerSpawnFailed) => Err(AcpError::Internal),
        }
    }

    fn signal_shutdown(&mut self) {
        if let Some(shutdown) = self.shutdown.take()
            && shutdown.send(()).is_err()
        {
            // The connection thread has already finished.
        }
    }
}

impl Drop for AcpConnection {
    fn drop(&mut self) {
        self.signal_shutdown();
    }
}

async fn run_connection<W, R>(
    outgoing: W,
    incoming: R,
    ready: oneshot::Sender<ConnectionTo<Agent>>,
    shutdown: oneshot::Receiver<()>,
) -> Result<(), SdkError>
where
    W: AsyncWrite + Send + 'static,
    R: AsyncRead + Send + 'static,
{
    Client
        .v1()
        .name(CLIENT_NAME)
        .connect_with(
            ByteStreams::new(outgoing, incoming),
            async move |cx: v1::ConnectionTo<Agent>| {
                if ready.send(cx.clone()).is_err() {
                    return Ok(());
                }
                let closed = std::pin::pin!(cx.incoming_closed());
                let shutdown = std::pin::pin!(shutdown);
                let _ = futures::future::select(closed, shutdown).await;
                Ok(())
            },
        )
        .await
}

fn identity_from(response: &InitializeResponse) -> AgentIdentity {
    match &response.agent_info {
        Some(info) => AgentIdentity {
            name: Some(info.name.clone()),
            version: Some(info.version.clone()),
        },
        None => AgentIdentity::default(),
    }
}

fn validate_folder(folder: &Path) -> Result<(), AcpError> {
    if folder.is_absolute() {
        Ok(())
    } else {
        Err(AcpError::InvalidFolder)
    }
}

fn validate_native_id(native_id: &str) -> Result<(), AcpError> {
    if native_id.is_empty() {
        Err(AcpError::InvalidSessionId)
    } else {
        Ok(())
    }
}

fn validated_session_id(session_id: &SessionId) -> Result<String, AcpError> {
    let id = session_id.to_string();
    if id.is_empty() {
        Err(AcpError::MalformedFrame)
    } else {
        Ok(id)
    }
}
