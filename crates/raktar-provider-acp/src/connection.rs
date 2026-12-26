//! ACP connection over caller-supplied byte streams and session start calls.

use std::path::Path;
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use agent_client_protocol::schema::ProtocolVersion;
use agent_client_protocol::v1::ConnectionTo;
use agent_client_protocol::v1::schema::{
    ClientCapabilities, CloseSessionRequest, DeleteSessionRequest, FileSystemCapabilities,
    Implementation, InitializeRequest, InitializeResponse, LoadSessionRequest, NewSessionRequest,
    RequestPermissionRequest, ResumeSessionRequest, SessionId, SessionNotification,
};
use agent_client_protocol::{
    Agent, ByteStreams, Client, ConnectTo, Dispatch, Error as SdkError, ErrorCode, Handled,
    JsonRpcRequest, UntypedMessage,
};
use futures::channel::oneshot;
use futures::future::Either;
use futures::io::{AsyncRead, AsyncWrite};

use crate::capabilities::{AgentSupport, CapabilityReport};
use crate::error::{AcpError, AcpErrorDetail, from_protocol_error};
use crate::read_path::{ReadFailure, ReadPath};
use crate::session::ReactivateResponse;
use crate::state::{ReactivationKind, SessionCallId, SharedState};
use crate::timeout::{WaitError, run_with_timeout};
use crate::{
    CANCELLED_STOP_WAIT, INITIALIZE_TIMEOUT, SESSION_CLOSE_TIMEOUT, SESSION_DELETE_TIMEOUT,
    SESSION_LOAD_TIMEOUT, SESSION_NEW_TIMEOUT, SESSION_RESUME_TIMEOUT, STOP_CONFIRMATION_TIMEOUT,
};

const CLIENT_NAME: &str = "raktar-code";
const CLIENT_VERSION: &str = env!("CARGO_PKG_VERSION");
const CONNECTION_THREAD_NAME: &str = "raktar-acp-connection";

/// Timeouts, limits and agent program of one driver connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcpOptions {
    pub initialize_timeout: Duration,
    pub new_session_timeout: Duration,
    pub load_session_timeout: Duration,
    pub resume_session_timeout: Duration,
    pub delete_timeout: Duration,
    pub close_session_timeout: Duration,
    pub stop_confirmation_timeout: Duration,
    pub cancelled_stop_wait: Duration,
    pub agent_program: Option<String>,
}

impl Default for AcpOptions {
    fn default() -> Self {
        Self {
            initialize_timeout: INITIALIZE_TIMEOUT,
            new_session_timeout: SESSION_NEW_TIMEOUT,
            load_session_timeout: SESSION_LOAD_TIMEOUT,
            resume_session_timeout: SESSION_RESUME_TIMEOUT,
            delete_timeout: SESSION_DELETE_TIMEOUT,
            close_session_timeout: SESSION_CLOSE_TIMEOUT,
            stop_confirmation_timeout: STOP_CONFIRMATION_TIMEOUT,
            cancelled_stop_wait: CANCELLED_STOP_WAIT,
            agent_program: None,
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

/// One ACP connection driven on a background thread.
pub struct AcpConnection {
    pub(crate) cx: ConnectionTo<Agent>,
    pub(crate) options: AcpOptions,
    pub(crate) support: Option<AgentSupport>,
    pub(crate) auth_methods: Vec<String>,
    pub(crate) shared: Arc<SharedState>,
    pub(crate) session_id: Option<SessionId>,
    pub(crate) turn: Option<crate::turn::TurnRuntime>,
    pub(crate) turn_setup: crate::turn_setup::TurnSetupState,
    pub(crate) next_item: u64,
    had_conversation: bool,
    read_failure: ReadFailure,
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
        let read_failure = ReadFailure::new();
        let incoming = ReadPath::new(incoming, read_failure.clone());
        Self::connect(ByteStreams::new(outgoing, incoming), options, read_failure).await
    }

    async fn connect<T>(
        transport: T,
        options: AcpOptions,
        read_failure: ReadFailure,
    ) -> Result<Self, AcpError>
    where
        T: ConnectTo<Client> + 'static,
    {
        let shared = SharedState::new();
        let handler_state = Arc::clone(&shared);
        let (ready_tx, ready_rx) = oneshot::channel();
        let (shutdown_tx, shutdown_rx) = oneshot::channel();
        // Name the driver thread so a thread dump names the blocked driver.
        let thread = thread::Builder::new()
            .name(CONNECTION_THREAD_NAME.to_owned())
            .spawn(move || {
                futures::executor::block_on(run_connection(
                    transport,
                    handler_state,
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
                shared,
                session_id: None,
                turn: None,
                turn_setup: crate::turn_setup::TurnSetupState::default(),
                next_item: 1,
                had_conversation: false,
                read_failure,
                shutdown: Some(shutdown_tx),
                thread: Some(thread),
            }),
            Err(_) => match thread.join() {
                Ok(Ok(())) => Err(AcpError::TransportClosed),
                Ok(Err(error)) => Err(read_failure
                    .error()
                    .unwrap_or_else(|| from_protocol_error(&error, &[]))),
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
    pub async fn open_session(&mut self, folder: &Path) -> Result<crate::SessionStart, AcpError> {
        let support = self.support.ok_or(AcpError::NotInitialized)?;
        validate_folder(folder)?;
        let reopen = self.had_conversation;
        let call_id = self.shared.begin_new_session(reopen);
        let _guard = SessionCallGuard::new(Arc::clone(&self.shared), call_id);
        let request = NewSessionRequest::new(folder);
        let native_id = self
            .ordered_session_request(
                request,
                self.options.new_session_timeout,
                AcpError::SessionNewTimeout,
                call_id,
                move |shared, response| {
                    let native_id = validated_session_id(&response.session_id)?;
                    shared.finish_new_session(
                        call_id,
                        response.session_id.to_string(),
                        response.modes.as_ref(),
                        response.config_options.as_deref(),
                    );
                    Ok(native_id)
                },
            )
            .await
            .map_err(|failure| failure.error)?;
        self.session_id = Some(SessionId::new(native_id.clone()));
        self.had_conversation = true;
        self.turn_setup.reset_turn_setup();
        Ok(self.session_start(native_id, support))
    }

    /// Reactivate a conversation with session/load or session/resume.
    /// `opens_new_worker` tells whether this call opens a new worker's conversation (B186).
    pub async fn reactivate_session(
        &mut self,
        native_id: &str,
        folder: &Path,
        opens_new_worker: bool,
    ) -> Result<crate::SessionStart, AcpError> {
        self.reactivate_session_detailed(native_id, folder, opens_new_worker)
            .await
            .map_err(|failure| failure.error)
    }

    /// Reactivate a conversation and keep the raw agent error text on failure.
    pub async fn reactivate_session_detailed(
        &mut self,
        native_id: &str,
        folder: &Path,
        opens_new_worker: bool,
    ) -> Result<crate::SessionStart, AcpErrorDetail> {
        let support = self
            .support
            .ok_or_else(|| AcpErrorDetail::without_text(AcpError::NotInitialized))?;
        validate_folder(folder).map_err(AcpErrorDetail::without_text)?;
        validate_native_id(native_id).map_err(AcpErrorDetail::without_text)?;
        if !support.load_session && !support.resume {
            return Err(AcpErrorDetail::without_text(
                AcpError::ReactivationUnsupported,
            ));
        }
        let kind = if support.load_session {
            ReactivationKind::Load
        } else {
            ReactivationKind::Resume
        };
        self.session_id = None;
        let call_id = self
            .shared
            .begin_reactivating(native_id.to_owned(), kind, opens_new_worker);
        let _guard = SessionCallGuard::new(Arc::clone(&self.shared), call_id);
        match self
            .restore_session(call_id, native_id, folder, support)
            .await
        {
            Ok(()) => {
                self.session_id = Some(SessionId::new(native_id.to_owned()));
                self.had_conversation = true;
                self.turn_setup.reset_turn_setup();
                Ok(self.session_start(native_id.to_owned(), support))
            }
            Err(error) => {
                self.session_id = None;
                Err(error)
            }
        }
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
            Ok(Err(error)) => Err(self.map_error(&error)),
            Err(WaitError::Elapsed) => Err(AcpError::DeleteTimeout),
            Err(WaitError::TimerSpawnFailed) => Err(AcpError::Internal),
        }
    }

    /// Whether the agent advertises ACP session/close (spec 05 B105).
    pub fn supports_close(&self) -> bool {
        self.support.is_some_and(|support| support.close)
    }

    /// Send ACP session/close on an orderly close (spec 05 B105).
    pub async fn close_session(&self) -> Result<(), AcpError> {
        let Some(support) = self.support else {
            return Err(AcpError::NotInitialized);
        };
        if !support.close {
            return Ok(());
        }
        let Some(session_id) = self.session_id.clone() else {
            return Ok(());
        };
        let request = CloseSessionRequest::new(session_id);
        let future = self.cx.send_request(request).block_task();
        match run_with_timeout(self.options.close_session_timeout, future).await {
            Ok(Ok(_)) => Ok(()),
            Ok(Err(error)) => Err(self.map_error(&error)),
            Err(WaitError::Elapsed) => Err(AcpError::SessionCloseTimeout),
            Err(WaitError::TimerSpawnFailed) => Err(AcpError::Internal),
        }
    }

    /// Whether the agent transport has ended (spec 05 B11, B146).
    pub fn is_transport_closed(&self) -> bool {
        self.read_failure.error().is_some() || self.cx.is_incoming_closed()
    }

    /// Spec 06 B15, B45 and B46: wait for a config option update with more than one model.
    /// Returns the current models on timeout as well.
    pub async fn wait_for_model_update(&self, limit: Duration) -> crate::ModelList {
        let Some(receiver) = self.shared.subscribe_model_updates() else {
            return self.shared.ready_models();
        };
        let wait = async {
            match receiver.await {
                Ok(models) => models,
                Err(_) => self.shared.ready_models(),
            }
        };
        match run_with_timeout(limit, wait).await {
            Ok(models) => models,
            Err(_) => self.shared.ready_models(),
        }
    }

    /// Wait briefly for the agent to handle a cancelled approval before closing.
    pub async fn wait_pending_cancel_delivery(&self, limit: Duration) {
        if self.is_transport_closed() {
            return;
        }
        let Some(settled) = self.shared.take_pending_cancel_waiter() else {
            return;
        };
        let terminated = std::pin::pin!(self.cx.terminated());
        let wait = futures::future::select(settled, terminated);
        // A silent agent still stops cleanly when the bound elapses.
        let _ = run_with_timeout(limit, wait).await;
    }

    /// Close the connection and wait for its driver thread to end.
    ///
    /// This joins the driver thread and blocks the caller.
    /// Call it outside async worker threads.
    pub fn close(mut self) -> Result<(), AcpError> {
        let cancel_result = self.shared.cancel_pending();
        self.signal_shutdown();
        let join_result = match self.thread.take() {
            Some(thread) => match thread.join() {
                Ok(Ok(())) => Ok(()),
                Ok(Err(error)) => Err(self.map_error(&error)),
                Err(_) => Err(AcpError::Internal),
            },
            None => Ok(()),
        };
        cancel_result.and(join_result)
    }

    async fn restore_session(
        &self,
        call_id: SessionCallId,
        native_id: &str,
        folder: &Path,
        support: AgentSupport,
    ) -> Result<(), AcpErrorDetail> {
        if support.load_session {
            let request = LoadSessionRequest::new(native_id.to_owned(), folder);
            return self
                .restore_request(
                    request,
                    self.options.load_session_timeout,
                    AcpError::SessionLoadTimeout,
                    call_id,
                    native_id,
                )
                .await;
        }
        if support.resume {
            let request = ResumeSessionRequest::new(native_id.to_owned(), folder);
            return self
                .restore_request(
                    request,
                    self.options.resume_session_timeout,
                    AcpError::SessionResumeTimeout,
                    call_id,
                    native_id,
                )
                .await;
        }
        Err(AcpErrorDetail::without_text(
            AcpError::ReactivationUnsupported,
        ))
    }

    async fn restore_request<Req>(
        &self,
        request: Req,
        limit: Duration,
        timeout: AcpError,
        call_id: SessionCallId,
        native_id: &str,
    ) -> Result<(), AcpErrorDetail>
    where
        Req: JsonRpcRequest,
        Req::Response: ReactivateResponse + Send + 'static,
    {
        let session_id = native_id.to_owned();
        self.ordered_session_request(request, limit, timeout, call_id, move |shared, response| {
            shared.finish_reactivating(
                call_id,
                &session_id,
                response.modes(),
                response.config_options(),
            );
            Ok(())
        })
        .await
    }

    async fn ordered_session_request<Req, T, F>(
        &self,
        request: Req,
        limit: Duration,
        timeout: AcpError,
        call_id: SessionCallId,
        apply: F,
    ) -> Result<T, AcpErrorDetail>
    where
        Req: JsonRpcRequest,
        Req::Response: Send + 'static,
        T: Send + 'static,
        F: FnOnce(&SharedState, &Req::Response) -> Result<T, AcpError> + Send + 'static,
    {
        let (reply_tx, reply_rx) = oneshot::channel();
        let shared = Arc::clone(&self.shared);
        let read_failure = self.read_failure.clone();
        let auth_methods = self.auth_methods.clone();
        let callback_shared = Arc::clone(&shared);
        let prepared = self.cx.prepare_request(request);
        let registered = prepared.on_receiving_result(async move |result| {
            let outcome = match result {
                Ok(response) => {
                    apply(&callback_shared, &response).map_err(AcpErrorDetail::without_text)
                }
                Err(error) => {
                    let read_error = read_failure.error();
                    let mapped = read_error
                        .clone()
                        .unwrap_or_else(|| from_protocol_error(&error, &auth_methods));
                    let agent_text = if read_error.is_some() {
                        None
                    } else {
                        Some(error.message)
                    };
                    Err(AcpErrorDetail {
                        error: mapped,
                        agent_text,
                    })
                }
            };
            if outcome.is_err() {
                callback_shared.clear_session_call(call_id);
            }
            let _ = reply_tx.send(outcome);
            Ok(())
        });
        if let Err(error) = registered {
            return Err(AcpErrorDetail::without_text(self.map_error(&error)));
        }
        match run_with_timeout(limit, reply_rx).await {
            Ok(Ok(outcome)) => outcome,
            Ok(Err(_)) => Err(AcpErrorDetail::without_text(
                self.read_failure
                    .error()
                    .unwrap_or(AcpError::TransportClosed),
            )),
            Err(WaitError::Elapsed) => Err(AcpErrorDetail::without_text(timeout)),
            Err(WaitError::TimerSpawnFailed) => {
                Err(AcpErrorDetail::without_text(AcpError::Internal))
            }
        }
    }

    fn session_start(&self, native_id: String, support: AgentSupport) -> crate::SessionStart {
        let setup = self.shared.setup();
        let capabilities = CapabilityReport::base()
            .with_agent(support)
            .with_session(setup.model_config_id.is_some());
        crate::SessionStart {
            native_conversation_id: native_id,
            models: setup.models,
            modes: setup.modes,
            config_options: setup.config_options,
            capabilities,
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
            close: session.close.is_some(),
        };
        self.support = Some(support);
        support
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
            Ok(result) => result.map_err(|error| self.map_error(&error)),
            Err(WaitError::Elapsed) => Err(timeout),
            Err(WaitError::TimerSpawnFailed) => Err(AcpError::Internal),
        }
    }

    fn map_error(&self, error: &SdkError) -> AcpError {
        self.read_failure
            .error()
            .unwrap_or_else(|| from_protocol_error(error, &self.auth_methods))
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
        // Drop cannot return the cancel error. The connection may already be closed.
        let _ = self.shared.cancel_pending();
        self.signal_shutdown();
    }
}

struct SessionCallGuard {
    shared: Arc<SharedState>,
    call_id: SessionCallId,
}

impl SessionCallGuard {
    fn new(shared: Arc<SharedState>, call_id: SessionCallId) -> Self {
        Self { shared, call_id }
    }
}

impl Drop for SessionCallGuard {
    fn drop(&mut self) {
        self.shared.clear_session_call(self.call_id);
    }
}

async fn run_connection<T>(
    transport: T,
    shared: Arc<SharedState>,
    ready: oneshot::Sender<ConnectionTo<Agent>>,
    shutdown: oneshot::Receiver<()>,
) -> Result<(), SdkError>
where
    T: ConnectTo<Client> + 'static,
{
    let permission_state = Arc::clone(&shared);
    let raw_state = Arc::clone(&shared);
    Client
        .v1()
        .name(CLIENT_NAME)
        .on_receive_dispatch(
            async move |dispatch: agent_client_protocol::v1::Dispatch<
                UntypedMessage,
                UntypedMessage,
            >,
                        _cx| {
                match &dispatch {
                    Dispatch::Notification(message) if message.method == "session/update" => {
                        raw_state.record_raw(false, &message.params);
                    }
                    Dispatch::Request(message, _)
                        if message.method == "session/request_permission" =>
                    {
                        raw_state.record_raw(true, &message.params);
                    }
                    Dispatch::Response(_, _) => {
                        raw_state.note_response_received();
                    }
                    _ => {}
                }
                Ok::<_, SdkError>(Handled::No {
                    message: dispatch,
                    retry: false,
                })
            },
            agent_client_protocol::on_receive_dispatch!(),
        )
        .on_receive_notification(
            async move |notification: SessionNotification, _cx| {
                shared.handle_notification(&notification);
                Ok(())
            },
            agent_client_protocol::on_receive_notification!(),
        )
        .on_receive_request(
            async move |request: RequestPermissionRequest, responder, _cx| {
                permission_state.handle_permission(request, responder)
            },
            agent_client_protocol::on_receive_request!(),
        )
        .connect_with(transport, async move |cx: ConnectionTo<Agent>| {
            if ready.send(cx.clone()).is_err() {
                return Ok(());
            }
            let closed = std::pin::pin!(cx.incoming_closed());
            let shutdown = std::pin::pin!(shutdown);
            match futures::future::select(closed, shutdown).await {
                Either::Left(((), _)) => Ok(()),
                Either::Right((_, _)) => Ok(()),
            }
        })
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
