//! Shared connection state updated by ACP callbacks and read by driver methods.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

use agent_client_protocol::Error as SdkError;
use agent_client_protocol::v1::Responder;
use agent_client_protocol::v1::schema::{
    PermissionOption, RequestPermissionOutcome, RequestPermissionRequest,
    RequestPermissionResponse, SessionConfigOption, SessionModeState, SessionNotification,
    SessionUpdate,
};
use futures::channel::{mpsc, oneshot};

use crate::approval::{
    ApprovalDecision, ApprovalRequest, AutomaticAnswer, changed_paths_for_update, kind_for_tool,
    policy_tool_kind, prompt_for_update, response_for, response_for_automatic,
};
use crate::error::AcpError;
use crate::session::SessionSetupData;
use crate::turn::TurnSignal;

pub(crate) struct SharedState {
    inner: Mutex<SharedInner>,
}

struct ActiveTurnShared {
    tx: mpsc::UnboundedSender<TurnSignal>,
    pending: HashMap<String, PendingApproval>,
}

struct PendingApproval {
    options: Vec<PermissionOption>,
    responder: Responder<RequestPermissionResponse>,
}

#[derive(Default)]
struct SharedInner {
    session_id: Option<String>,
    loading_session: bool,
    setup: SessionSetupData,
    load_mode_update: Option<String>,
    load_config_options: Option<Vec<SessionConfigOption>>,
    config_generation: u64,
    config_waiters: Vec<oneshot::Sender<()>>,
    active_turn: Option<ActiveTurnShared>,
    next_request: u64,
}

impl SharedState {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            inner: Mutex::new(SharedInner::default()),
        })
    }

    pub(crate) fn begin_new_session(&self) {
        let mut inner = self.lock();
        inner.session_id = None;
        inner.loading_session = false;
        inner.setup = SessionSetupData::default();
        inner.load_mode_update = None;
        inner.load_config_options = None;
    }

    pub(crate) fn begin_loading(&self, session_id: String) {
        let mut inner = self.lock();
        inner.session_id = Some(session_id);
        inner.loading_session = true;
        inner.setup = SessionSetupData::default();
        inner.load_mode_update = None;
        inner.load_config_options = None;
    }

    pub(crate) fn end_loading(&self) {
        self.lock().loading_session = false;
    }

    pub(crate) fn clear_session(&self) {
        let mut inner = self.lock();
        inner.session_id = None;
        inner.setup = SessionSetupData::default();
        inner.load_mode_update = None;
        inner.load_config_options = None;
    }

    pub(crate) fn set_session_id(&self, session_id: String) {
        self.lock().session_id = Some(session_id);
    }

    pub(crate) fn setup(&self) -> SessionSetupData {
        self.lock().setup.clone()
    }

    pub(crate) fn config_generation(&self) -> u64 {
        self.lock().config_generation
    }

    pub(crate) fn subscribe_config_updates(
        &self,
    ) -> (u64, crate::ModelList, oneshot::Receiver<()>) {
        let mut inner = self.lock();
        let (sender, receiver) = oneshot::channel();
        inner.config_waiters.push(sender);
        (
            inner.config_generation,
            inner.setup.models.clone(),
            receiver,
        )
    }

    pub(crate) fn set_current_mode(&self, mode_id: &str) {
        self.lock().setup.update_mode(mode_id);
    }

    pub(crate) fn apply_response(
        &self,
        modes: Option<&SessionModeState>,
        config_options: Option<&[SessionConfigOption]>,
    ) {
        let mut inner = self.lock();
        if let Some(modes) = modes {
            inner.setup.modes = crate::session::read_modes(Some(modes));
        }
        if let Some(options) = config_options {
            apply_config_options(&mut inner, options);
        }
    }

    pub(crate) fn apply_load_response(
        &self,
        modes: Option<&SessionModeState>,
        config_options: Option<&[SessionConfigOption]>,
    ) {
        let mut inner = self.lock();
        if let Some(modes) = modes {
            inner.setup.modes = crate::session::read_modes(Some(modes));
        }
        if let Some(options) = inner.load_config_options.take() {
            inner.setup.update_config_options(&options);
        } else if let Some(options) = config_options {
            apply_config_options(&mut inner, options);
        }
        if let Some(mode_id) = inner.load_mode_update.take() {
            inner.setup.update_mode(&mode_id);
        }
    }

    pub(crate) fn start_turn(&self, tx: mpsc::UnboundedSender<TurnSignal>) -> Result<(), AcpError> {
        let mut inner = self.lock();
        if inner.active_turn.is_some() {
            return Err(AcpError::TurnAlreadyActive);
        }
        inner.active_turn = Some(ActiveTurnShared {
            tx,
            pending: HashMap::new(),
        });
        Ok(())
    }

    pub(crate) fn end_turn(&self) {
        self.lock().active_turn = None;
    }

    pub(crate) fn cancel_pending(&self) -> Result<(), AcpError> {
        let pending = {
            let mut inner = self.lock();
            inner
                .active_turn
                .as_mut()
                .map(|turn| std::mem::take(&mut turn.pending))
                .unwrap_or_default()
        };
        let mut first_error = None;
        for (_, approval) in pending {
            let response = RequestPermissionResponse::new(RequestPermissionOutcome::Cancelled);
            if let Err(error) = approval.responder.respond(response)
                && first_error.is_none()
            {
                first_error = Some(crate::error::from_protocol_error(&error, &[]));
            }
        }
        match first_error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    pub(crate) fn answer_request(
        &self,
        request_id: &str,
        decision: ApprovalDecision,
    ) -> Result<(), AcpError> {
        self.answer_request_with_outcome(request_id, |options| {
            response_for(decision, options).outcome
        })
    }

    pub(crate) fn answer_request_automatic(
        &self,
        request_id: &str,
        answer: AutomaticAnswer,
    ) -> Result<(), AcpError> {
        self.answer_request_with_outcome(request_id, |options| {
            response_for_automatic(answer, options).outcome
        })
    }

    pub(crate) fn answer_request_with_outcome(
        &self,
        request_id: &str,
        build: impl FnOnce(&[PermissionOption]) -> RequestPermissionOutcome,
    ) -> Result<(), AcpError> {
        let approval = {
            let mut inner = self.lock();
            let Some(turn) = inner.active_turn.as_mut() else {
                return Err(AcpError::RequestNotFound);
            };
            let Some(approval) = turn.pending.remove(request_id) else {
                return Err(AcpError::RequestNotFound);
            };
            approval
        };
        approval
            .responder
            .respond(RequestPermissionResponse::new(build(&approval.options)))
            .map_err(|error| crate::error::from_protocol_error(&error, &[]))
    }

    pub(crate) fn handle_permission(
        &self,
        request: RequestPermissionRequest,
        responder: Responder<RequestPermissionResponse>,
    ) -> Result<(), SdkError> {
        let mut inner = self.lock();
        let session_matches = inner
            .session_id
            .as_ref()
            .is_none_or(|id| *id == request.session_id.to_string());
        if inner.loading_session || !session_matches || inner.active_turn.is_none() {
            drop(inner);
            return respond_cancelled(responder);
        }
        let Some(next) = inner.next_request.checked_add(1) else {
            drop(inner);
            return respond_cancelled(responder);
        };
        inner.next_request = next;
        let request_id = format!("request-{next}");
        let approval = ApprovalRequest {
            request_id: request_id.clone(),
            kind: kind_for_tool(request.tool_call.fields.kind.unwrap_or_default()),
            tool_kind: policy_tool_kind(request.tool_call.fields.kind.unwrap_or_default()),
            prompt: prompt_for_update(&request.tool_call),
            changed_paths: changed_paths_for_update(&request.tool_call),
        };
        let Some(turn) = inner.active_turn.as_mut() else {
            drop(inner);
            return respond_cancelled(responder);
        };
        turn.pending.insert(
            request_id.clone(),
            PendingApproval {
                options: request.options,
                responder,
            },
        );
        let tx = turn.tx.clone();
        if tx.unbounded_send(TurnSignal::Approval(approval)).is_err() {
            let removed = turn.pending.remove(&request_id);
            drop(inner);
            if let Some(removed) = removed {
                return respond_cancelled(removed.responder);
            }
        }
        Ok(())
    }

    pub(crate) fn handle_notification(&self, notification: &SessionNotification) {
        let mut inner = self.lock();
        let session_matches = inner
            .session_id
            .as_ref()
            .is_none_or(|id| *id == notification.session_id.to_string());
        if !session_matches {
            return;
        }
        match &notification.update {
            SessionUpdate::AvailableCommandsUpdate(_) => {}
            SessionUpdate::CurrentModeUpdate(update) => {
                let mode_id = update.current_mode_id.to_string();
                if inner.loading_session {
                    inner.load_mode_update = Some(mode_id);
                } else {
                    inner.setup.update_mode(&mode_id);
                }
            }
            SessionUpdate::ConfigOptionUpdate(update) => {
                if inner.loading_session {
                    inner.load_config_options = Some(update.config_options.clone());
                } else {
                    apply_config_options(&mut inner, &update.config_options);
                }
            }
            _ => {
                if inner.loading_session {
                    return;
                }
                let Some(turn) = inner.active_turn.as_ref() else {
                    return;
                };
                if turn
                    .tx
                    .unbounded_send(TurnSignal::Update(Box::new(notification.clone())))
                    .is_err()
                {
                    // The turn receiver is closed, so no reader needs this update.
                }
            }
        }
    }

    fn lock(&self) -> MutexGuard<'_, SharedInner> {
        match self.inner.lock() {
            Ok(guard) => guard,
            // No critical section can panic, so a poisoned lock still holds valid state.
            Err(poisoned) => poisoned.into_inner(),
        }
    }
}

fn apply_config_options(inner: &mut SharedInner, options: &[SessionConfigOption]) {
    inner.setup.update_config_options(options);
    inner.config_generation = inner.config_generation.wrapping_add(1);
    let waiters = std::mem::take(&mut inner.config_waiters);
    for waiter in waiters {
        // A waiter may have already timed out and dropped its receiver.
        let _ = waiter.send(());
    }
}

fn respond_cancelled(responder: Responder<RequestPermissionResponse>) -> Result<(), SdkError> {
    responder.respond(RequestPermissionResponse::new(
        RequestPermissionOutcome::Cancelled,
    ))
}
