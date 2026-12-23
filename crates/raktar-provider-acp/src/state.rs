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
}

struct PendingApproval {
    options: Vec<PermissionOption>,
    responder: Responder<RequestPermissionResponse>,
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
        inner.active_turn = Some(ActiveTurnShared {
            tx,
            pending: HashMap::new(),
            changed_paths: ToolPathTracker::with_marks(marks),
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
        let Some(turn) = self.active_turn.as_ref() else {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::approval::{ApprovalRequest, ApprovalToolKind, ChangedPaths};
    use serde_json::json;

    fn active_request(state: &SharedState, call_id: &str) -> ApprovalRequest {
        let inner = state.lock();
        let turn = inner.active_turn.as_ref().expect("active turn");
        turn.changed_paths.approval_request("r".to_owned(), call_id)
    }

    #[test]
    // Spec 05 B200 and B201.
    fn comparison_update_without_readable_session_id_marks_named_call() {
        for session_id in [None, Some(json!(7))] {
            let state = SharedState::new();
            {
                let mut inner = state.lock();
                inner.session_id = Some("s".to_owned());
            }
            let (tx, _rx) = mpsc::unbounded();
            state.start_turn(tx).expect("start turn");
            state.record_raw(
                false,
                &json!({
                    "sessionId": "s",
                    "update": {
                        "sessionUpdate": "tool_call",
                        "toolCallId": "c",
                        "title": "Edit",
                        "kind": "edit",
                        "locations": [{"path": "/tmp/inside.txt"}],
                    },
                }),
            );
            let mut params = serde_json::Map::new();
            params.insert(
                "update".to_owned(),
                json!({
                    "sessionUpdate": "tool_call_update",
                    "toolCallId": "c",
                    "kind": "read",
                    "locations": [{"path": "/tmp/inside.txt"}],
                }),
            );
            if let Some(session_id) = &session_id {
                params.insert("sessionId".to_owned(), session_id.clone());
            }
            state.record_raw(false, &serde_json::Value::Object(params));
            let request = active_request(&state, "c");
            assert_eq!(request.tool_kind, ApprovalToolKind::Edit);
            assert_eq!(request.changed_paths, ChangedPaths::Unknown);
            assert!(request.paths_unknown);
        }
    }

    #[test]
    // Spec 05 B201: between turns, an unnamed message counts for nothing.
    fn b201_between_turns_unnamed_message_counts_for_nothing() {
        let state = SharedState::new();
        {
            let mut inner = state.lock();
            inner.session_id = Some("s".to_owned());
        }
        let (tx, _rx) = mpsc::unbounded();
        state.start_turn(tx).expect("start first turn");
        state.record_raw(
            false,
            &json!({
                "sessionId": "s",
                "update": {
                    "sessionUpdate": "tool_call",
                    "toolCallId": "c",
                    "title": "Edit",
                    "kind": "edit",
                    "locations": [{"path": "/tmp/inside.txt"}],
                },
            }),
        );
        state.end_turn();
        state.record_raw(
            false,
            &json!({
                "sessionId": "s",
                "update": {
                    "sessionUpdate": "tool_call_update",
                    "kind": "read",
                    "locations": [{"path": "/tmp/inside.txt"}],
                },
            }),
        );
        let (tx, _rx) = mpsc::unbounded();
        state.start_turn(tx).expect("start second turn");
        state.record_raw(
            false,
            &json!({
                "sessionId": "s",
                "update": {
                    "sessionUpdate": "tool_call",
                    "toolCallId": "c",
                    "title": "Edit",
                    "kind": "edit",
                    "locations": [{"path": "/tmp/inside.txt"}],
                },
            }),
        );
        state.record_raw(
            true,
            &json!({"sessionId": "s", "toolCall": {"toolCallId": "c"}}),
        );
        let request = active_request(&state, "c");
        assert_eq!(request.tool_kind, ApprovalToolKind::Edit);
        assert_eq!(
            request.changed_paths,
            ChangedPaths::Known(vec!["/tmp/inside.txt".to_owned()])
        );
        assert!(!request.paths_unknown);
    }

    #[test]
    // Spec 05 B201: between turns, a named damaged message marks that call.
    fn b201_between_turns_named_message_marks_that_call() {
        let state = SharedState::new();
        {
            let mut inner = state.lock();
            inner.session_id = Some("s".to_owned());
        }
        state.record_raw(
            false,
            &json!({
                "sessionId": "s",
                "update": {
                    "sessionUpdate": "tool_call_update",
                    "toolCallId": "c",
                    "title": 9,
                },
            }),
        );
        let (tx, _rx) = mpsc::unbounded();
        state.start_turn(tx).expect("start turn");
        state.record_raw(
            false,
            &json!({
                "sessionId": "s",
                "update": {
                    "sessionUpdate": "tool_call",
                    "toolCallId": "c",
                    "title": "Edit",
                    "kind": "edit",
                    "locations": [{"path": "/tmp/inside.txt"}],
                },
            }),
        );
        state.record_raw(
            true,
            &json!({"sessionId": "s", "toolCall": {"toolCallId": "c"}}),
        );
        let request = active_request(&state, "c");
        assert_eq!(request.changed_paths, ChangedPaths::Unknown);
        assert!(request.paths_unknown);
    }

    #[test]
    // Spec 05 B193: call data ends with the turn.
    fn b193_call_data_ends_with_the_turn() {
        let state = SharedState::new();
        {
            let mut inner = state.lock();
            inner.session_id = Some("s".to_owned());
        }
        let (tx, _rx) = mpsc::unbounded();
        state.start_turn(tx).expect("start first turn");
        state.record_raw(
            false,
            &json!({
                "sessionId": "s",
                "update": {
                    "sessionUpdate": "tool_call",
                    "toolCallId": "1",
                    "title": "Read",
                    "kind": "read",
                    "locations": [{"path": "/tmp/inside.txt"}],
                },
            }),
        );
        state.end_turn();
        let (tx, _rx) = mpsc::unbounded();
        state.start_turn(tx).expect("start second turn");
        state.record_raw(
            true,
            &json!({
                "sessionId": "s",
                "toolCall": {"toolCallId": "1"},
            }),
        );
        let request = active_request(&state, "1");
        assert_eq!(request.tool_kind, ApprovalToolKind::Other);
        assert_eq!(request.changed_paths, ChangedPaths::Unknown);
    }
}
