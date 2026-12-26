//! Turn streaming and stop confirmation on one connection.

use agent_client_protocol::v1::schema::{
    CancelNotification, ContentBlock, PromptRequest, PromptResponse, SessionConfigOptionValue,
    SessionId, SetSessionConfigOptionRequest, SetSessionModeRequest, StopReason, TextContent,
};
use agent_client_protocol::{
    Error as SdkError, JsonRpcRequest, is_connection_terminated, is_incoming_transport_closed,
};
use futures::StreamExt as _;
use futures::channel::mpsc;
use futures::future::Either;

use crate::activity::{ActivityItemChange, ActivityMapper, ActivityStatus};
use crate::approval::{ApprovalDecision, AutomaticAnswer};
use crate::connection::AcpConnection;
use crate::error::{AcpError, from_protocol_error};
use crate::session::SessionSetupData;
use crate::timeout::{Delay, WaitError, run_with_timeout};
use crate::turn::{TurnEnd, TurnEvent, TurnRequest, TurnRuntime, TurnSignal, TurnStatus};
use crate::turn_setup::{ModeSelection, SetupPlan, is_copilot_cli, plan_turn_setup};

const TAG_MAX_TOKENS: &str = "max-tokens";
const TAG_MAX_TURN_REQUESTS: &str = "max-turn-requests";
const TAG_REFUSAL: &str = "refusal";
const TAG_PROMPT_ERROR: &str = "prompt-error";
const TAG_TRANSPORT_CLOSED: &str = "transport-closed";
const TAG_UNKNOWN_STOP: &str = "unknown-stop-reason";
const MSG_MAX_TOKENS: &str = "The agent reached the token limit.";
const MSG_MAX_TURN_REQUESTS: &str = "The agent reached the request limit.";
const MSG_REFUSAL: &str =
    "The agent refused the prompt. The next turn excludes the message and reply.";
const MSG_TRANSPORT_CLOSED: &str = "The agent connection closed.";
const MSG_UNKNOWN_STOP: &str = "The agent stopped with an unknown reason.";

impl AcpConnection {
    /// Start one turn with a prompt and preflight model and mode setup.
    pub async fn start_turn(&mut self, request: TurnRequest) -> Result<(), AcpError> {
        self.prepare_turn_setup(&request).await?;
        self.send_prepared_prompt(request.message)
    }

    /// Run preflight model and mode setup calls before opening a turn.
    pub async fn prepare_turn_setup(&mut self, request: &TurnRequest) -> Result<(), AcpError> {
        if self.turn.is_some() {
            return Err(AcpError::TurnAlreadyActive);
        }
        let session_id = self.session_id.clone().ok_or(AcpError::NotInitialized)?;
        let setup = self.shared.setup();
        let copilot_cli = is_copilot_cli(self.options.agent_program.as_deref());
        let plan = plan_turn_setup(&setup, request, &self.turn_setup, copilot_cli)?;
        self.apply_turn_setup(&session_id, &setup, &plan).await?;
        self.turn_setup = plan.next_state;
        Ok(())
    }

    /// Send the prompt for a turn after preflight setup succeeds.
    pub fn send_prepared_prompt(&mut self, message: String) -> Result<(), AcpError> {
        if self.turn.is_some() {
            return Err(AcpError::TurnAlreadyActive);
        }
        let session_id = self.session_id.clone().ok_or(AcpError::NotInitialized)?;
        let (tx, rx) = mpsc::unbounded();
        self.shared.start_turn(tx.clone())?;
        let prompt = PromptRequest::new(
            session_id,
            vec![ContentBlock::Text(TextContent::new(message))],
        );
        let sent = self.cx.send_request(prompt);
        let fail_state = self.shared.clone();
        if let Err(error) = self.cx.spawn(async move {
            let result = sent.block_task().await;
            if tx
                .unbounded_send(TurnSignal::PromptResponse(result))
                .is_err()
            {
                // The turn receiver is closed, so no reader needs the result.
            }
            Ok(())
        }) {
            fail_state.end_turn();
            return Err(from_protocol_error(&error, &self.auth_methods));
        }
        self.turn = Some(TurnRuntime {
            rx,
            mapper: ActivityMapper::new(self.next_item),
            stop_requested: false,
            pending_events: Default::default(),
            prompt_received: false,
            cancelled_wait: None,
        });
        Ok(())
    }

    /// Read the next plain turn event.
    pub async fn next_turn_event(&mut self) -> Result<TurnEvent, AcpError> {
        loop {
            if let Some(event) = self.pop_queued_event() {
                return Ok(event);
            }
            if self.turn.is_none() {
                return Err(AcpError::NoActiveTurn);
            }
            if self.has_cancelled_wait() {
                self.poll_cancelled_wait().await;
                continue;
            }
            let signal = self.receive_signal().await?;
            self.process_signal(signal)?;
        }
    }

    /// Answer one pending approval request.
    pub fn answer_approval(
        &mut self,
        request_id: &str,
        decision: ApprovalDecision,
    ) -> Result<(), AcpError> {
        self.shared.answer_request(request_id, decision)
    }

    /// Answer one pending approval request without a person (spec 05 B110, B111).
    pub fn answer_approval_automatic(
        &mut self,
        request_id: &str,
        answer: AutomaticAnswer,
    ) -> Result<(), AcpError> {
        self.shared.answer_request_automatic(request_id, answer)
    }

    /// Answer one pending approval request with cancelled (spec 05 B197).
    pub fn cancel_approval(&mut self, request_id: &str) -> Result<(), AcpError> {
        self.shared.cancel_request(request_id)
    }

    /// Ask the agent to cancel the current turn and wait for confirmation.
    pub async fn stop_turn(&mut self) -> Result<(), AcpError> {
        let active = self.turn.as_ref().is_some_and(|turn| !turn.prompt_received);
        if !active {
            return Err(AcpError::NoActiveTurn);
        }
        let session_id = self.session_id.clone().ok_or(AcpError::NoActiveTurn)?;
        if let Some(turn) = self.turn.as_mut() {
            turn.stop_requested = true;
        }
        if let Some(result) = self.finish_cancelled_wait_on_stop(session_id.clone()) {
            return result;
        }
        let notification_result = self
            .cx
            .send_notification(CancelNotification::new(session_id))
            .map_err(|error| from_protocol_error(&error, &self.auth_methods));
        self.shared.cancel_pending()?;
        notification_result?;
        let limit = self.options.stop_confirmation_timeout;
        let future = self.wait_for_stop();
        match run_with_timeout(limit, future).await {
            Ok(result) => result,
            Err(WaitError::Elapsed) => Err(AcpError::StopTimeout),
            Err(WaitError::TimerSpawnFailed) => Err(AcpError::Internal),
        }
    }

    /// End the active turn and answer pending requests cancelled before a worker close.
    /// Spec 05 B197 and B29.
    pub fn close_active_turn(
        &mut self,
        status: ActivityStatus,
    ) -> (Vec<ActivityItemChange>, Option<AcpError>) {
        let cancel_error = self.shared.cancel_pending().err();
        self.shared.end_turn();
        let (changes, next_item) = match self.turn.as_mut() {
            Some(turn) => {
                let changes = turn.mapper.finish_open_items(status);
                (changes, Some(turn.mapper.next_item))
            }
            None => (Vec::new(), None),
        };
        if let Some(next_item) = next_item {
            self.next_item = next_item;
        }
        self.turn = None;
        (changes, cancel_error)
    }

    async fn apply_turn_setup(
        &mut self,
        session_id: &SessionId,
        setup: &SessionSetupData,
        plan: &SetupPlan,
    ) -> Result<(), AcpError> {
        if let Some(model) = &plan.model {
            let config_id = setup.model_config_id.as_ref().ok_or(AcpError::Internal)?;
            let change = SetSessionConfigOptionRequest::new(
                session_id.clone(),
                config_id.clone(),
                SessionConfigOptionValue::value_id(model.clone()),
            );
            let generation = self.shared.config_update_generation();
            let response = match self.send_setup_request(change).await {
                Ok(response) => response,
                Err(error) if is_model_refusal(&error) => {
                    return Err(AcpError::ModelRefused {
                        model: model.clone(),
                    });
                }
                Err(error) => return Err(error),
            };
            self.shared
                .apply_option_response_if_unchanged(generation, &response.config_options);
        }
        if let Some(mode) = &plan.mode {
            self.apply_mode_selection(session_id, mode).await?;
        }
        Ok(())
    }

    async fn apply_mode_selection(
        &mut self,
        session_id: &SessionId,
        mode: &ModeSelection,
    ) -> Result<(), AcpError> {
        match mode {
            ModeSelection::ConfigOption { option_id, mode_id } => {
                let change = SetSessionConfigOptionRequest::new(
                    session_id.clone(),
                    option_id.clone(),
                    SessionConfigOptionValue::value_id(mode_id.clone()),
                );
                let generation = self.shared.config_update_generation();
                let response = self.send_setup_request(change).await?;
                self.shared
                    .apply_option_response_if_unchanged(generation, &response.config_options);
            }
            ModeSelection::SessionMode { mode_id } => {
                let change = SetSessionModeRequest::new(session_id.clone(), mode_id.clone());
                let _response = self.send_setup_request(change).await?;
                self.shared.set_current_mode(mode_id);
            }
        }
        Ok(())
    }

    async fn send_setup_request<Req>(&self, request: Req) -> Result<Req::Response, AcpError>
    where
        Req: JsonRpcRequest,
    {
        self.cx
            .send_request(request)
            .block_task()
            .await
            .map_err(|error| from_protocol_error(&error, &self.auth_methods))
    }

    fn pop_queued_event(&mut self) -> Option<TurnEvent> {
        let event = self.turn.as_mut()?.pending_events.pop_front()?;
        let is_end = matches!(event, TurnEvent::End(_));
        if is_end {
            if let Some(turn) = self.turn.as_ref() {
                self.next_item = turn.mapper.next_item;
            }
            self.turn = None;
        }
        Some(event)
    }

    async fn receive_signal(&mut self) -> Result<TurnSignal, AcpError> {
        let AcpConnection { turn, cx, .. } = self;
        let turn = turn.as_mut().ok_or(AcpError::NoActiveTurn)?;
        let next = turn.rx.next();
        let closed = cx.terminated();
        futures::pin_mut!(next, closed);
        match futures::future::select(next, closed).await {
            Either::Left((Some(signal), _)) => Ok(signal),
            Either::Left((None, _)) | Either::Right((_, _)) => Ok(TurnSignal::TransportClosed),
        }
    }

    fn process_signal(&mut self, signal: TurnSignal) -> Result<(), AcpError> {
        match signal {
            TurnSignal::Update {
                notification,
                changed_files,
                raw_plan_all_closed,
            } => {
                self.queue_activity_update(&notification.update, changed_files, raw_plan_all_closed)
            }
            TurnSignal::Approval {
                mut request,
                call_id,
                changed_files,
            } => {
                let (change, tool_item_id) = match self.turn.as_mut() {
                    Some(turn) => (
                        turn.mapper.apply_changed_files(&call_id, changed_files),
                        turn.mapper.tool_item_id(&call_id),
                    ),
                    None => (None, None),
                };
                request.tool_item_id = tool_item_id;
                if let Some(change) = change {
                    self.push_event(TurnEvent::Activity(change));
                }
                self.push_event(TurnEvent::ApprovalRequest(request));
            }
            TurnSignal::PromptResponse(Ok(response)) => self.finish_prompt_ok(response)?,
            TurnSignal::PromptResponse(Err(error)) => self.finish_prompt_error(&error),
            TurnSignal::TransportClosed => self.finish_transport_closed(),
        }
        Ok(())
    }

    fn push_event(&mut self, event: TurnEvent) {
        if let Some(turn) = self.turn.as_mut() {
            turn.pending_events.push_back(event);
        }
    }

    fn queue_activity_update(
        &mut self,
        update: &agent_client_protocol::v1::schema::SessionUpdate,
        changed_files: Vec<String>,
        raw_plan_all_closed: Option<bool>,
    ) {
        if let Some(turn) = self.turn.as_mut() {
            let changes = turn.mapper.apply_update_with_plan_status(
                update,
                changed_files,
                raw_plan_all_closed,
            );
            for change in changes {
                turn.pending_events.push_back(TurnEvent::Activity(change));
            }
        }
    }

    fn finish_prompt_ok(&mut self, response: PromptResponse) -> Result<(), AcpError> {
        let (status, error) = match response.stop_reason {
            StopReason::EndTurn => (TurnStatus::Completed, None),
            StopReason::MaxTokens => (
                TurnStatus::Failed,
                Some((TAG_MAX_TOKENS, MSG_MAX_TOKENS.to_owned())),
            ),
            StopReason::MaxTurnRequests => (
                TurnStatus::Failed,
                Some((TAG_MAX_TURN_REQUESTS, MSG_MAX_TURN_REQUESTS.to_owned())),
            ),
            StopReason::Refusal => (
                TurnStatus::Failed,
                Some((TAG_REFUSAL, MSG_REFUSAL.to_owned())),
            ),
            StopReason::Cancelled => return self.start_cancelled_outcome(),
            _ => (
                TurnStatus::Failed,
                Some((TAG_UNKNOWN_STOP, MSG_UNKNOWN_STOP.to_owned())),
            ),
        };
        self.finish_turn(status, error, None);
        Ok(())
    }

    fn start_cancelled_outcome(&mut self) -> Result<(), AcpError> {
        if self.turn.as_ref().is_some_and(|turn| turn.stop_requested) {
            self.finish_turn(TurnStatus::Interrupted, None, None);
            return Ok(());
        }
        let delay =
            Delay::start(self.options.cancelled_stop_wait).map_err(|_| AcpError::Internal)?;
        if let Some(turn) = self.turn.as_mut() {
            turn.cancelled_wait = Some(delay);
        }
        Ok(())
    }

    fn has_cancelled_wait(&self) -> bool {
        self.turn
            .as_ref()
            .is_some_and(|turn| turn.cancelled_wait.is_some())
    }

    async fn poll_cancelled_wait(&mut self) {
        let closed = {
            let AcpConnection { turn, cx, .. } = self;
            let Some(turn) = turn.as_mut() else {
                return;
            };
            let Some(delay) = turn.cancelled_wait.as_mut() else {
                return;
            };
            let terminated = cx.terminated();
            futures::pin_mut!(terminated);
            matches!(
                futures::future::select(terminated, delay).await,
                Either::Left((_, _))
            )
        };
        if let Some(turn) = self.turn.as_mut() {
            turn.cancelled_wait = None;
        }
        if closed {
            self.finish_transport_closed();
        } else {
            self.finish_turn(TurnStatus::Cancelled, None, None);
        }
    }

    fn finish_cancelled_wait_on_stop(
        &mut self,
        session_id: SessionId,
    ) -> Option<Result<(), AcpError>> {
        let had_wait = self
            .turn
            .as_mut()
            .and_then(|turn| turn.cancelled_wait.take())
            .is_some();
        if !had_wait {
            return None;
        }
        if self.is_transport_closed() {
            self.finish_transport_closed();
            return Some(Err(AcpError::TransportClosed));
        }
        let notification_result = self
            .cx
            .send_notification(CancelNotification::new(session_id))
            .map_err(|error| from_protocol_error(&error, &self.auth_methods));
        let cancel_result = self.shared.cancel_pending();
        if let Err(error) = cancel_result.and(notification_result) {
            if self.is_transport_closed() || error == AcpError::TransportClosed {
                self.finish_transport_closed();
                return Some(Err(AcpError::TransportClosed));
            }
            return Some(Err(error));
        }
        self.finish_turn(TurnStatus::Interrupted, None, None);
        Some(Ok(()))
    }

    fn finish_prompt_error(&mut self, error: &SdkError) {
        if is_incoming_transport_closed(error) || is_connection_terminated(error) {
            self.finish_transport_closed();
            return;
        }
        let message = error.message.clone();
        let code = error.code.value().to_string();
        self.finish_turn(
            TurnStatus::Failed,
            Some((TAG_PROMPT_ERROR, message)),
            Some(code),
        );
    }

    fn finish_transport_closed(&mut self) {
        self.finish_turn(
            TurnStatus::Failed,
            Some((TAG_TRANSPORT_CLOSED, MSG_TRANSPORT_CLOSED.to_owned())),
            None,
        );
    }

    fn finish_turn(
        &mut self,
        status: TurnStatus,
        error: Option<(&'static str, String)>,
        code: Option<String>,
    ) {
        // A failed cancel of a pending request is logged by the server.
        // It does not turn a completed turn into a failed one.
        let pending_cancel_error = self.shared.cancel_pending().err();
        self.shared.end_turn();
        let Some(turn) = self.turn.as_mut() else {
            return;
        };
        turn.prompt_received = true;
        let changes = turn.mapper.finish(activity_status(status));
        for change in changes {
            turn.pending_events.push_back(TurnEvent::Activity(change));
        }
        let error_item = match error {
            Some((tag, message)) => Some(turn.mapper.error_item(tag, &message, code)),
            None => None,
        };
        turn.pending_events.push_back(TurnEvent::End(TurnEnd {
            status,
            error_item,
            pending_cancel_error,
        }));
    }

    async fn wait_for_stop(&mut self) -> Result<(), AcpError> {
        loop {
            let signal = self.receive_signal().await?;
            let prompt = matches!(signal, TurnSignal::PromptResponse(_));
            let transport = matches!(signal, TurnSignal::TransportClosed);
            self.process_signal(signal)?;
            if prompt {
                return Ok(());
            }
            if transport {
                return Err(AcpError::TransportClosed);
            }
        }
    }
}
fn activity_status(status: TurnStatus) -> ActivityStatus {
    match status {
        TurnStatus::Running => ActivityStatus::Running,
        TurnStatus::Completed => ActivityStatus::Completed,
        TurnStatus::Failed => ActivityStatus::Failed,
        TurnStatus::Interrupted => ActivityStatus::Interrupted,
        TurnStatus::Cancelled => ActivityStatus::Cancelled,
    }
}

/// Spec 05 E20: an error answer of a model call fails with the model error.
fn is_model_refusal(error: &AcpError) -> bool {
    matches!(error, AcpError::RejectedRequest | AcpError::ProtocolError)
}
