//! Shared connection state updated by ACP callbacks and read by driver methods.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard};

use agent_client_protocol::Error as SdkError;
use agent_client_protocol::v1::Responder;
use agent_client_protocol::v1::schema::{
    PermissionOption, RequestPermissionOutcome, RequestPermissionRequest,
    RequestPermissionResponse, SessionConfigOption, SessionModeState, SessionNotification,
    SessionUpdate,
};
use futures::channel::{mpsc, oneshot};

use crate::ModelList;
use crate::approval::{
    ApprovalDecision, AutomaticAnswer, CallMarks, ToolPathTracker, response_for,
    response_for_automatic,
};
use crate::error::AcpError;
use crate::models::read_models;
use crate::session::SessionSetupData;
use crate::state_early::{EarlyUpdate, EarlyUpdateKind};
use crate::turn::TurnSignal;

/// Maximum early updates held before a session reply (spec 05 B183).
const MAX_EARLY_UPDATES: usize = 32;
const CONFIG_UPDATE_VERSION_STEP: u64 = 1;
const RAW_PLAN_UPDATE: &str = "plan";
const RAW_ITEMIZED_PLAN_UPDATE: &str = "plan_update";
const RAW_PLAN_ITEMS_TYPE: &str = "items";
const RAW_STEP_COMPLETED: &str = "completed";
const RAW_STEP_CANCELLED: &str = "cancelled";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SessionCallId(u64);

pub(crate) struct SharedState {
    inner: Mutex<SharedInner>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReactivationKind {
    Load,
    Resume,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum SessionPhase {
    #[default]
    Idle,
    OpeningNew {
        call_id: SessionCallId,
        reopen: bool,
    },
    Reactivating {
        call_id: SessionCallId,
        kind: ReactivationKind,
        opens_new_worker: bool,
    },
}

impl SessionPhase {
    fn call_id(&self) -> Option<SessionCallId> {
        match self {
            Self::Idle => None,
            Self::OpeningNew { call_id, .. } | Self::Reactivating { call_id, .. } => Some(*call_id),
        }
    }
}

struct ActiveTurnShared {
    tx: mpsc::UnboundedSender<TurnSignal>,
    pending: HashMap<String, PendingApproval>,
    changed_paths: ToolPathTracker,
    last_raw_plan_all_closed: Option<bool>,
}

struct PendingApproval {
    options: Vec<PermissionOption>,
    responder: Responder<RequestPermissionResponse>,
}

#[derive(Default)]
enum CancelDelivery {
    #[default]
    Idle,
    Pending,
    Waiting(oneshot::Sender<()>),
}

#[derive(Default)]
struct SharedInner {
    session_id: Option<String>,
    phase: SessionPhase,
    next_session_call: u64,
    setup: SessionSetupData,
    early_updates: VecDeque<EarlyUpdate>,
    ready_models: ModelList,
    ready_has_update: bool,
    config_update_generation: u64,
    model_waiters: Vec<oneshot::Sender<ModelList>>,
    active_turn: Option<ActiveTurnShared>,
    prompt_responded: bool,
    cancel_delivery: CancelDelivery,
    next_request: u64,
    marks: CallMarks,
}

impl SharedState {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            inner: Mutex::new(SharedInner::default()),
        })
    }

    pub(crate) fn begin_new_session(&self, reopen: bool) -> SessionCallId {
        let mut inner = self.lock();
        let call_id = inner.next_call();
        inner.session_id = None;
        inner.phase = SessionPhase::OpeningNew { call_id, reopen };
        inner.reset_session_data();
        call_id
    }

    pub(crate) fn begin_reactivating(
        &self,
        session_id: String,
        kind: ReactivationKind,
        opens_new_worker: bool,
    ) -> SessionCallId {
        let mut inner = self.lock();
        let call_id = inner.next_call();
        inner.session_id = Some(session_id);
        inner.phase = SessionPhase::Reactivating {
            call_id,
            kind,
            opens_new_worker,
        };
        inner.reset_session_data();
        call_id
    }

    pub(crate) fn clear_session_call(&self, call_id: SessionCallId) {
        let mut inner = self.lock();
        if inner.phase.call_id() == Some(call_id) {
            inner.clear_session_now();
        }
    }

    /// Apply the session/new reply and the held updates that count for it.
    /// Spec 05 B181 to B184 and spec 06 B46, B48.
    pub(crate) fn finish_new_session(
        &self,
        call_id: SessionCallId,
        session_id: String,
        modes: Option<&SessionModeState>,
        config_options: Option<&[SessionConfigOption]>,
    ) {
        let mut inner = self.lock();
        let reopen = match inner.phase {
            SessionPhase::OpeningNew {
                call_id: active,
                reopen,
            } if active == call_id => reopen,
            _ => return,
        };
        inner.session_id = Some(session_id.clone());
        inner.setup = SessionSetupData::default();
        apply_reply_setup(&mut inner.setup, modes, config_options);
        let early: Vec<EarlyUpdate> = inner
            .early_updates
            .drain(..)
            .filter(|update| update.session_id == session_id)
            .collect();
        if !reopen {
            for update in early {
                apply_early_update(&mut inner.setup, update.kind);
            }
        }
        if !inner.ready_has_update {
            inner.ready_models = read_models(config_options).models;
        }
        inner.ready_has_update = false;
        inner.phase = SessionPhase::Idle;
    }

    /// Apply the session/load or session/resume reply.
    /// Spec 05 B86, B87, B181, B185, B186.
    pub(crate) fn finish_reactivating(
        &self,
        call_id: SessionCallId,
        session_id: &str,
        modes: Option<&SessionModeState>,
        config_options: Option<&[SessionConfigOption]>,
    ) {
        let mut inner = self.lock();
        if inner.phase.call_id() != Some(call_id) {
            return;
        }
        let phase = std::mem::take(&mut inner.phase);
        let early: Vec<EarlyUpdate> = inner
            .early_updates
            .drain(..)
            .filter(|update| update.session_id == session_id)
            .collect();
        inner.setup = SessionSetupData::default();
        apply_reply_modes(&mut inner.setup, modes);
        match phase {
            SessionPhase::Reactivating {
                opens_new_worker: true,
                ..
            } => {
                apply_reply_config(&mut inner.setup, config_options);
                for update in early {
                    apply_early_update(&mut inner.setup, update.kind);
                }
            }
            SessionPhase::Reactivating {
                kind: ReactivationKind::Load,
                opens_new_worker: false,
                ..
            } => apply_followup_load(&mut inner.setup, config_options, &early),
            SessionPhase::Reactivating {
                kind: ReactivationKind::Resume,
                opens_new_worker: false,
                ..
            } => apply_reply_config(&mut inner.setup, config_options),
            _ => {}
        }
        inner.phase = SessionPhase::Idle;
    }

    pub(crate) fn setup(&self) -> SessionSetupData {
        self.lock().setup.clone()
    }

    /// Subscribe for the next config option update with more than one model.
    pub(crate) fn subscribe_model_updates(&self) -> Option<oneshot::Receiver<ModelList>> {
        let mut inner = self.lock();
        if inner.ready_models.models.len() > 1 {
            return None;
        }
        let (sender, receiver) = oneshot::channel();
        inner.model_waiters.push(sender);
        Some(receiver)
    }

    pub(crate) fn ready_models(&self) -> ModelList {
        self.lock().ready_models.clone()
    }

    pub(crate) fn set_current_mode(&self, mode_id: &str) {
        self.lock().setup.set_current_mode(mode_id);
    }

    pub(crate) fn config_update_generation(&self) -> u64 {
        self.lock().config_update_generation
    }

    /// Apply the answer unless a config update arrived first (spec 05 B187).
    pub(crate) fn apply_option_response_if_unchanged(
        &self,
        generation: u64,
        config_options: &[SessionConfigOption],
    ) {
        let mut inner = self.lock();
        if inner.config_update_generation != generation {
            return;
        }
        inner.setup.update_config_options(config_options);
    }

    pub(crate) fn start_turn(&self, tx: mpsc::UnboundedSender<TurnSignal>) -> Result<(), AcpError> {
        let mut inner = self.lock();
        if inner.active_turn.is_some() {
            return Err(AcpError::TurnAlreadyActive);
        }
        let marks = inner.marks.clone();
        inner.prompt_responded = false;
        inner.cancel_delivery = CancelDelivery::Idle;
        inner.active_turn = Some(ActiveTurnShared {
            tx,
            pending: HashMap::new(),
            changed_paths: ToolPathTracker::with_marks(marks),
            last_raw_plan_all_closed: None,
        });
        Ok(())
    }

    pub(crate) fn end_turn(&self) {
        let mut inner = self.lock();
        if let Some(turn) = inner.active_turn.take() {
            inner.marks.merge(turn.changed_paths.marks());
        }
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
        let mut sent_any = false;
        for (_, approval) in pending {
            let response = RequestPermissionResponse::new(RequestPermissionOutcome::Cancelled);
            match approval.responder.respond(response) {
                Ok(()) => sent_any = true,
                Err(error) if first_error.is_none() => {
                    first_error = Some(crate::error::from_protocol_error(&error, &[]));
                }
                Err(_) => {}
            }
        }
        if sent_any {
            let mut inner = self.lock();
            if !inner.prompt_responded {
                inner.cancel_delivery = CancelDelivery::Pending;
            }
        }
        match first_error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    pub(crate) fn note_response_received(&self) {
        let mut inner = self.lock();
        inner.prompt_responded = true;
        if let CancelDelivery::Waiting(waiter) = std::mem::take(&mut inner.cancel_delivery) {
            // The closing caller may have timed out before this reply arrived.
            let _ = waiter.send(());
        }
    }

    pub(crate) fn take_pending_cancel_waiter(&self) -> Option<oneshot::Receiver<()>> {
        let mut inner = self.lock();
        if !matches!(inner.cancel_delivery, CancelDelivery::Pending) {
            return None;
        }
        let (sender, receiver) = oneshot::channel();
        inner.cancel_delivery = CancelDelivery::Waiting(sender);
        Some(receiver)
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

    pub(crate) fn cancel_request(&self, request_id: &str) -> Result<(), AcpError> {
        self.answer_request_with_outcome(request_id, |_| RequestPermissionOutcome::Cancelled)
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
        if inner.phase != SessionPhase::Idle || !session_matches || inner.active_turn.is_none() {
            drop(inner);
            return respond_cancelled(responder);
        }
        let Some(next) = inner.next_request.checked_add(1) else {
            drop(inner);
            return respond_cancelled(responder);
        };
        inner.next_request = next;
        let request_id = format!("request-{next}");
        let Some(turn) = inner.active_turn.as_mut() else {
            drop(inner);
            return respond_cancelled(responder);
        };
        let call_id = request.tool_call.tool_call_id.to_string();
        let approval = turn
            .changed_paths
            .approval_request(request_id.clone(), &call_id);
        turn.changed_paths.clear_pending_request();
        let changed_files = turn.changed_paths.activity_files(&call_id);
        turn.pending.insert(
            request_id.clone(),
            PendingApproval {
                options: request.options,
                responder,
            },
        );
        let tx = turn.tx.clone();
        if tx
            .unbounded_send(TurnSignal::Approval {
                request: approval,
                call_id,
                changed_files,
            })
            .is_err()
        {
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
        let session_id = notification.session_id.to_string();
        match &notification.update {
            SessionUpdate::AvailableCommandsUpdate(_) => {}
            SessionUpdate::CurrentModeUpdate(update) => {
                inner.handle_mode_update(session_id, update.current_mode_id.to_string());
            }
            SessionUpdate::ConfigOptionUpdate(update) => {
                inner.handle_config_option_update(session_id, update.config_options.clone());
            }
            _ => inner.handle_turn_update(notification, &session_id),
        }
    }

    fn lock(&self) -> MutexGuard<'_, SharedInner> {
        match self.inner.lock() {
            Ok(guard) => guard,
            // No critical section can panic, so a poisoned lock still holds valid state.
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    pub(crate) fn record_raw(&self, permission: bool, params: &serde_json::Value) {
        let mut inner = self.lock();
        if inner.phase != SessionPhase::Idle {
            return;
        }
        let in_turn = inner.active_turn.is_some();
        let session_bad = match params.get("sessionId") {
            Some(serde_json::Value::String(session_id)) => {
                if !inner.matches_session(session_id) {
                    return;
                }
                false
            }
            _ if permission => return,
            _ => true,
        };
        if in_turn {
            let Some(turn) = inner.active_turn.as_mut() else {
                return;
            };
            if permission {
                crate::raw_paths::record_permission(&mut turn.changed_paths, params);
            } else if session_bad {
                crate::raw_paths::record_bad_session_update(&mut turn.changed_paths, params, true);
            } else {
                crate::raw_paths::record_update(&mut turn.changed_paths, params);
                turn.last_raw_plan_all_closed = raw_plan_all_closed(params);
            }
        } else {
            if permission {
                return;
            }
            let mut scratch = ToolPathTracker::with_marks(inner.marks.clone());
            if session_bad {
                crate::raw_paths::record_bad_session_update(&mut scratch, params, false);
            } else {
                crate::raw_paths::record_update_between_turns(&mut scratch, params);
            }
            inner.marks.merge(scratch.marks());
        }
    }
}

impl SharedInner {
    fn next_call(&mut self) -> SessionCallId {
        self.next_session_call = self.next_session_call.wrapping_add(1);
        SessionCallId(self.next_session_call)
    }

    fn clear_session_now(&mut self) {
        self.session_id = None;
        self.phase = SessionPhase::Idle;
        self.reset_session_data();
    }

    fn handle_mode_update(&mut self, session_id: String, mode_id: String) {
        if self.phase == SessionPhase::Idle {
            if self.matches_session(&session_id) {
                self.setup.apply_mode_update(&mode_id);
            }
            return;
        }
        hold_early_update(self, session_id, EarlyUpdateKind::Mode(mode_id));
    }

    fn handle_config_option_update(
        &mut self,
        session_id: String,
        options: Vec<SessionConfigOption>,
    ) {
        self.update_ready_models(&options);
        if self.phase == SessionPhase::Idle {
            if self.matches_session(&session_id) {
                self.setup.update_config_options(&options);
                self.config_update_generation = self
                    .config_update_generation
                    .wrapping_add(CONFIG_UPDATE_VERSION_STEP);
            }
            return;
        }
        hold_early_update(self, session_id, EarlyUpdateKind::Config(options));
    }

    fn update_ready_models(&mut self, options: &[SessionConfigOption]) {
        if matches!(self.phase, SessionPhase::OpeningNew { reopen: true, .. }) {
            return;
        }
        apply_ready_config_options(self, options);
        if matches!(self.phase, SessionPhase::OpeningNew { .. }) {
            self.ready_has_update = true;
        }
    }

    fn handle_turn_update(&mut self, notification: &SessionNotification, session_id: &str) {
        if self.phase != SessionPhase::Idle || !self.matches_session(session_id) {
            return;
        }
        let Some(turn) = self.active_turn.as_mut() else {
            return;
        };
        let changed_files = update_tool_call_id(&notification.update)
            .map(|call_id| turn.changed_paths.activity_files(&call_id))
            .unwrap_or_default();
        let raw_plan_all_closed = turn.last_raw_plan_all_closed.take();
        if turn
            .tx
            .unbounded_send(TurnSignal::Update {
                notification: Box::new(notification.clone()),
                changed_files,
                raw_plan_all_closed,
            })
            .is_err()
        {
            // The turn receiver is closed, so no reader needs this update.
        }
    }

    fn reset_session_data(&mut self) {
        self.setup = SessionSetupData::default();
        self.early_updates.clear();
        self.ready_models = ModelList::default();
        self.ready_has_update = false;
        self.config_update_generation = 0;
        self.model_waiters.clear();
        self.marks = CallMarks::default();
    }

    fn matches_session(&self, session_id: &str) -> bool {
        self.session_id
            .as_deref()
            .is_some_and(|id| id == session_id)
    }
}

fn hold_early_update(inner: &mut SharedInner, session_id: String, kind: EarlyUpdateKind) {
    inner
        .early_updates
        .retain(|update| !(update.session_id == session_id && update.same_kind(&kind)));
    if inner.early_updates.len() >= MAX_EARLY_UPDATES {
        inner.early_updates.pop_front();
    }
    inner
        .early_updates
        .push_back(EarlyUpdate { session_id, kind });
}

fn apply_reply_setup(
    setup: &mut SessionSetupData,
    modes: Option<&SessionModeState>,
    config_options: Option<&[SessionConfigOption]>,
) {
    apply_reply_modes(setup, modes);
    apply_reply_config(setup, config_options);
}

fn apply_reply_modes(setup: &mut SessionSetupData, modes: Option<&SessionModeState>) {
    if modes.is_some() {
        setup.modes = crate::session::read_modes(modes);
    }
}

fn apply_reply_config(
    setup: &mut SessionSetupData,
    config_options: Option<&[SessionConfigOption]>,
) {
    if let Some(options) = config_options {
        setup.update_config_options(options);
    }
}

fn apply_followup_load(
    setup: &mut SessionSetupData,
    config_options: Option<&[SessionConfigOption]>,
    early: &[EarlyUpdate],
) {
    let reply_has_options = config_options.is_some_and(|options| !options.is_empty());
    if reply_has_options || !early_has_config(early) {
        apply_reply_config(setup, config_options);
        return;
    }
    let last_config = early.iter().rev().find_map(|update| match &update.kind {
        EarlyUpdateKind::Config(options) => Some(options),
        EarlyUpdateKind::Mode(_) => None,
    });
    if let Some(options) = last_config {
        setup.update_config_options(options);
    }
}

fn early_has_config(early: &[EarlyUpdate]) -> bool {
    early
        .iter()
        .any(|update| matches!(update.kind, EarlyUpdateKind::Config(_)))
}

fn apply_early_update(setup: &mut SessionSetupData, kind: EarlyUpdateKind) {
    match kind {
        EarlyUpdateKind::Config(options) => setup.update_config_options(&options),
        EarlyUpdateKind::Mode(mode_id) => setup.apply_mode_update(&mode_id),
    }
}

fn apply_ready_config_options(inner: &mut SharedInner, options: &[SessionConfigOption]) {
    inner.ready_models = read_models(Some(options)).models;
    if inner.ready_models.models.len() <= 1 {
        return;
    }
    let waiters = std::mem::take(&mut inner.model_waiters);
    let models = inner.ready_models.clone();
    for waiter in waiters {
        // A waiter may have already timed out and dropped its receiver.
        let _ = waiter.send(models.clone());
    }
}

fn respond_cancelled(responder: Responder<RequestPermissionResponse>) -> Result<(), SdkError> {
    responder.respond(RequestPermissionResponse::new(
        RequestPermissionOutcome::Cancelled,
    ))
}

fn update_tool_call_id(update: &SessionUpdate) -> Option<String> {
    match update {
        SessionUpdate::ToolCall(call) => Some(call.tool_call_id.to_string()),
        SessionUpdate::ToolCallUpdate(update) => Some(update.tool_call_id.to_string()),
        _ => None,
    }
}

/// Read step closure before the SDK drops cancelled entries during decoding.
fn raw_plan_all_closed(params: &serde_json::Value) -> Option<bool> {
    let update = params.get("update")?.as_object()?;
    let entries = match update
        .get("sessionUpdate")
        .and_then(serde_json::Value::as_str)
    {
        Some(RAW_PLAN_UPDATE) => update.get("entries")?.as_array()?,
        Some(RAW_ITEMIZED_PLAN_UPDATE) => {
            let plan = update.get("plan")?.as_object()?;
            if plan.get("type").and_then(serde_json::Value::as_str) != Some(RAW_PLAN_ITEMS_TYPE) {
                return None;
            }
            plan.get("entries")?.as_array()?
        }
        _ => return None,
    };
    let all_closed = !entries.is_empty()
        && entries.iter().all(|entry| {
            matches!(
                entry.get("status").and_then(serde_json::Value::as_str),
                Some(RAW_STEP_COMPLETED | RAW_STEP_CANCELLED)
            )
        });
    Some(all_closed)
}

#[cfg(test)]
#[path = "state_tests.rs"]
mod tests;
