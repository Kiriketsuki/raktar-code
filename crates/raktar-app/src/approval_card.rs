//! Pure approval card view model and answer state of spec 12.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::Arc;

use raktar_client::{AnswerApprovalRequestInput, ApprovalDecision, ClientError};
use raktar_wire::{ErrorReason, ErrorTag};

use crate::approval_text::ApprovalText;
use crate::approval_texts::{
    APPROVAL_CONNECTION_NOT_READY_REASON, APPROVAL_MISSING_RIGHT_REASON, APPROVAL_NO_TEXT,
    APPROVAL_PATHS_UNKNOWN_NOTE, APPROVAL_STALE_NOTICE, APPROVAL_UNKNOWN_REQUEST_REASON,
    answer_error_text,
};
use crate::local_state::debug_text_len;

pub const APPROVAL_ROW_STATUS_WAITING: &str = crate::thread_status::STATUS_WAITING;
pub const APPROVAL_DECISION_DECLINE: &str = "decline";
pub const APPROVAL_ANSWER_LIVE: &str = "live";
/// The slice-1 local server grants every scope to the local desktop session.
/// The add step uses the same value for its operate checks until scopes arrive here.
pub const LOCAL_SESSION_CAN_OPERATE: bool = true;
const KIND_COMMAND: &str = "command";
const KIND_FILE_CHANGE: &str = "file change";
const KIND_FILE_READ: &str = "file read";

pub fn normalize_reason(reason: Option<&str>) -> Option<&str> {
    reason.filter(|text| !text.trim().is_empty())
}

#[derive(Clone, PartialEq, Eq)]
pub struct PendingApprovalRequest {
    pub request_id: String,
    pub kind: String,
    pub answer_state: String,
    pub reason: Option<String>,
}

impl fmt::Debug for PendingApprovalRequest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PendingApprovalRequest")
            .field("request_id", &self.request_id)
            .field("kind", &self.kind)
            .field("answer_state", &self.answer_state)
            .field("reason_len", &self.reason.as_deref().map(debug_text_len))
            .finish()
    }
}

impl PendingApprovalRequest {
    pub fn is_live(&self) -> bool {
        self.answer_state == APPROVAL_ANSWER_LIVE
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct ApprovalRow {
    pub item_id: String,
    pub run_id: Option<String>,
    pub request_id: String,
    pub kind: String,
    pub detail: String,
    pub paths_unknown: bool,
    pub reason: Option<String>,
    pub status: String,
    pub approval_decision: Option<String>,
    pub tool_item_id: Option<String>,
    pub pending: Option<PendingApprovalRequest>,
}

impl fmt::Debug for ApprovalRow {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ApprovalRow")
            .field("item_id", &self.item_id)
            .field("run_id", &self.run_id)
            .field("request_id", &self.request_id)
            .field("kind", &self.kind)
            .field("detail_len", &debug_text_len(&self.detail))
            .field("paths_unknown", &self.paths_unknown)
            .field("reason_len", &self.reason.as_deref().map(debug_text_len))
            .field("status", &self.status)
            .field("approval_decision", &self.approval_decision)
            .field("tool_item_id", &self.tool_item_id)
            .field("pending", &self.pending)
            .finish()
    }
}

impl ApprovalRow {
    pub fn shows_card(&self) -> bool {
        self.pending.is_some() && self.status == APPROVAL_ROW_STATUS_WAITING
    }

    pub fn is_declined(&self) -> bool {
        self.approval_decision.as_deref() == Some(APPROVAL_DECISION_DECLINE)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalKind {
    Command,
    FileChange,
    FileRead,
    Other,
}

impl ApprovalKind {
    pub fn from_wire(kind: &str) -> Self {
        match kind {
            KIND_COMMAND => Self::Command,
            KIND_FILE_CHANGE => Self::FileChange,
            KIND_FILE_READ => Self::FileRead,
            _ => Self::Other,
        }
    }

    pub const fn kind_word(self) -> &'static str {
        match self {
            Self::Command => "Command",
            Self::FileChange => "File change",
            Self::FileRead => "File read",
            Self::Other => "Request",
        }
    }

    pub const fn kind_name(self) -> &'static str {
        match self {
            Self::Command => KIND_COMMAND,
            Self::FileChange => KIND_FILE_CHANGE,
            Self::FileRead => KIND_FILE_READ,
            Self::Other => "request",
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct ApprovalCardInputs<'a> {
    pub row: &'a ApprovalRow,
    pub record: &'a PendingApprovalRequest,
    pub has_state_operate: bool,
    pub connection_ready: bool,
    pub answer_unavailable: bool,
    pub running_answer: Option<ApprovalDecision>,
    pub failed_answer: Option<&'a str>,
}

impl fmt::Debug for ApprovalCardInputs<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ApprovalCardInputs")
            .field("row", &self.row)
            .field("record", &self.record)
            .field("has_state_operate", &self.has_state_operate)
            .field("connection_ready", &self.connection_ready)
            .field("answer_unavailable", &self.answer_unavailable)
            .field("running_answer", &self.running_answer)
            .field("failed_answer_len", &self.failed_answer.map(debug_text_len))
            .finish()
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct ApprovalCard {
    pub request_id: String,
    pub kind: ApprovalKind,
    pub kind_word: &'static str,
    pub kind_name: &'static str,
    pub detail: Arc<ApprovalText>,
    pub reason: Option<Arc<ApprovalText>>,
    pub paths_note: Option<&'static str>,
    pub stale_notice: Option<&'static str>,
    pub actions_visible: bool,
    pub approve_enabled: bool,
    pub decline_enabled: bool,
    pub answer_error: Option<Arc<ApprovalText>>,
    pub connection_ready: bool,
    pub sending: Option<ApprovalDecision>,
}

impl fmt::Debug for ApprovalCard {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ApprovalCard")
            .field("request_id", &self.request_id)
            .field("kind", &self.kind)
            .field("kind_word", &self.kind_word)
            .field("kind_name", &self.kind_name)
            .field("detail", &self.detail)
            .field("reason", &self.reason)
            .field("paths_note", &self.paths_note)
            .field("stale_notice", &self.stale_notice)
            .field("actions_visible", &self.actions_visible)
            .field("approve_enabled", &self.approve_enabled)
            .field("decline_enabled", &self.decline_enabled)
            .field("answer_error", &self.answer_error)
            .field("connection_ready", &self.connection_ready)
            .field("sending", &self.sending)
            .finish()
    }
}

impl ApprovalCard {
    pub fn detail_source(row: &ApprovalRow) -> &str {
        if row.detail.is_empty() {
            APPROVAL_NO_TEXT
        } else {
            row.detail.as_str()
        }
    }

    pub fn reason_source(row: &ApprovalRow) -> Option<&str> {
        normalize_reason(row.reason.as_deref()).or_else(|| {
            row.pending
                .as_ref()
                .and_then(|record| normalize_reason(record.reason.as_deref()))
        })
    }

    pub fn can_answer(input: &ApprovalCardInputs<'_>) -> bool {
        input.record.is_live()
            && !input.answer_unavailable
            && input.row.status == APPROVAL_ROW_STATUS_WAITING
            && input.has_state_operate
            && input.running_answer.is_none()
    }

    pub fn build(input: ApprovalCardInputs<'_>) -> Self {
        let detail = Arc::new(ApprovalText::parse(Self::detail_source(input.row)));
        let reason = Self::reason_source(input.row).map(|text| Arc::new(ApprovalText::parse(text)));
        Self::build_with_texts(input, detail, reason)
    }

    pub(crate) fn build_with_texts(
        input: ApprovalCardInputs<'_>,
        detail: Arc<ApprovalText>,
        reason: Option<Arc<ApprovalText>>,
    ) -> Self {
        let kind = ApprovalKind::from_wire(&input.row.kind);
        let live = input.record.is_live() && !input.answer_unavailable;
        let actions_visible = live && input.row.status == APPROVAL_ROW_STATUS_WAITING;
        let enabled = actions_visible && input.has_state_operate && input.running_answer.is_none();
        let needs_paths_note = kind == ApprovalKind::FileChange && input.row.paths_unknown;
        Self {
            request_id: input.record.request_id.clone(),
            kind,
            kind_word: kind.kind_word(),
            kind_name: kind.kind_name(),
            detail,
            reason,
            paths_note: needs_paths_note.then_some(APPROVAL_PATHS_UNKNOWN_NOTE),
            stale_notice: (!live).then_some(APPROVAL_STALE_NOTICE),
            actions_visible,
            approve_enabled: enabled,
            decline_enabled: enabled,
            answer_error: input
                .failed_answer
                .map(|reason| Arc::new(ApprovalText::parse(&answer_error_text(reason)))),
            connection_ready: input.connection_ready,
            sending: input.running_answer,
        }
    }

    pub fn kind_label(&self) -> String {
        crate::approval_texts::card_label(self.kind_word)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalAnswerCall {
    pub command_id: String,
    pub input: AnswerApprovalRequestInput,
}

pub trait ApprovalAnswerPort {
    fn start_answer(&mut self, call: ApprovalAnswerCall) -> Result<(), String>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApprovalAnswerError {
    UnknownRequest,
    RequestEnded,
    RequestUnavailable,
    Message(String),
}

pub fn answer_failure(error: &ClientError) -> ApprovalAnswerError {
    let Some(refusal) = error.refusal() else {
        return ApprovalAnswerError::Message(error.message().to_string());
    };
    if refusal.tag == ErrorTag::ScopeDenied {
        return ApprovalAnswerError::Message(APPROVAL_MISSING_RIGHT_REASON.to_string());
    }
    match refusal.reason {
        Some(ErrorReason::UnknownRequest) => ApprovalAnswerError::UnknownRequest,
        Some(ErrorReason::RequestEnded) => ApprovalAnswerError::RequestEnded,
        Some(ErrorReason::RequestUnavailable) => ApprovalAnswerError::RequestUnavailable,
        _ => ApprovalAnswerError::Message(error.message().to_string()),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalPressRequest {
    pub thread_id: String,
    pub request_id: String,
    pub decision: ApprovalDecision,
    pub click_count: usize,
    pub has_state_operate: bool,
    pub live_answer: bool,
    pub connection_ready: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApprovalPressOutcome {
    Ignored,
    Started(ApprovalDecision),
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApprovalFinishOutcome {
    Ignored,
    Cleared { request_id: String },
    Held { request_id: String },
    Stale { request_id: String },
    Failed { request_id: String, reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct RunningAnswer {
    command_id: String,
    thread_id: String,
    request_id: String,
    decision: ApprovalDecision,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct FailedAnswer {
    thread_id: String,
    reason: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ApprovalAnswers {
    running: BTreeMap<String, RunningAnswer>,
    failed: BTreeMap<String, FailedAnswer>,
    unavailable: BTreeMap<String, String>,
    pending: BTreeMap<String, BTreeSet<String>>,
}

impl ApprovalAnswers {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn observe_pending(&mut self, thread_id: &str, request_ids: &[String]) {
        let next: BTreeSet<String> = request_ids.iter().cloned().collect();
        self.running
            .retain(|_, answer| answer.thread_id != thread_id || next.contains(&answer.request_id));
        self.failed.retain(|request_id, answer| {
            answer.thread_id != thread_id || next.contains(request_id)
        });
        self.unavailable.retain(|request_id, answer_thread| {
            answer_thread != thread_id || next.contains(request_id)
        });
        self.pending.insert(thread_id.to_string(), next);
    }

    pub fn running(&self, request_id: &str) -> Option<ApprovalDecision> {
        self.running.get(request_id).map(|answer| answer.decision)
    }

    pub fn failed_reason(&self, request_id: &str) -> Option<&str> {
        self.failed
            .get(request_id)
            .map(|answer| answer.reason.as_str())
    }

    pub fn is_running(&self, request_id: &str) -> bool {
        self.running.contains_key(request_id)
    }

    pub fn running_request_ids(&self, thread_id: &str) -> BTreeSet<String> {
        self.running
            .iter()
            .filter(|(_, answer)| answer.thread_id == thread_id)
            .map(|(request_id, _)| request_id.clone())
            .collect()
    }

    pub fn start_external_answer(
        &mut self,
        command_id: String,
        thread_id: String,
        request_id: String,
        decision: ApprovalDecision,
        port: &mut (impl ApprovalAnswerPort + ?Sized),
    ) -> Result<(), String> {
        self.failed.remove(&request_id);
        let call = ApprovalAnswerCall {
            command_id: command_id.clone(),
            input: AnswerApprovalRequestInput {
                thread_id: thread_id.clone(),
                request_id: request_id.clone(),
                decision,
            },
        };
        self.running.insert(
            request_id.clone(),
            RunningAnswer {
                command_id,
                thread_id: thread_id.clone(),
                request_id: request_id.clone(),
                decision,
            },
        );
        match port.start_answer(call) {
            Ok(()) => Ok(()),
            Err(reason) => {
                self.running.remove(&request_id);
                self.set_finished_failure(&request_id, thread_id, &reason);
                Err(reason)
            }
        }
    }

    pub fn answer_unavailable(&self, request_id: &str) -> bool {
        self.unavailable.contains_key(request_id)
    }

    pub fn press(
        &mut self,
        request: &ApprovalPressRequest,
        mut make_command_id: impl FnMut() -> Result<String, String>,
        port: &mut (impl ApprovalAnswerPort + ?Sized),
    ) -> ApprovalPressOutcome {
        if self.is_blocked(request) {
            return ApprovalPressOutcome::Ignored;
        }
        if !request.connection_ready {
            return self.fail_press(request, APPROVAL_CONNECTION_NOT_READY_REASON.to_string());
        }
        let command_id = match make_command_id() {
            Ok(id) => id,
            Err(reason) => return self.fail_press(request, reason),
        };
        self.failed.remove(&request.request_id);
        let call = self.insert_running(request, command_id);
        match port.start_answer(call) {
            Ok(()) => ApprovalPressOutcome::Started(request.decision),
            Err(reason) => {
                self.running.remove(&request.request_id);
                self.fail_press(request, reason)
            }
        }
    }

    fn is_blocked(&self, request: &ApprovalPressRequest) -> bool {
        request.click_count != 1
            || !request.has_state_operate
            || !request.live_answer
            || self.running.contains_key(&request.request_id)
            || self.unavailable.contains_key(&request.request_id)
    }

    fn insert_running(
        &mut self,
        request: &ApprovalPressRequest,
        command_id: String,
    ) -> ApprovalAnswerCall {
        let call = ApprovalAnswerCall {
            command_id: command_id.clone(),
            input: AnswerApprovalRequestInput {
                thread_id: request.thread_id.clone(),
                request_id: request.request_id.clone(),
                decision: request.decision,
            },
        };
        self.running.insert(
            request.request_id.clone(),
            RunningAnswer {
                command_id,
                thread_id: request.thread_id.clone(),
                request_id: request.request_id.clone(),
                decision: request.decision,
            },
        );
        call
    }

    fn fail_press(
        &mut self,
        request: &ApprovalPressRequest,
        reason: String,
    ) -> ApprovalPressOutcome {
        self.set_failed(request, reason.clone());
        ApprovalPressOutcome::Failed(reason)
    }

    pub fn finish(
        &mut self,
        command_id: &str,
        result: Result<(), ApprovalAnswerError>,
    ) -> ApprovalFinishOutcome {
        let Some((request_id, answer)) = self
            .running
            .iter()
            .find(|(_, answer)| answer.command_id == command_id)
            .map(|(id, answer)| (id.clone(), answer.clone()))
        else {
            return ApprovalFinishOutcome::Ignored;
        };
        let pending = self
            .pending
            .get(&answer.thread_id)
            .is_some_and(|ids| ids.contains(&answer.request_id));
        let holds_running = matches!(&result, Ok(()) | Err(ApprovalAnswerError::RequestEnded));
        if pending && holds_running {
            self.clear_notice(&request_id);
            return ApprovalFinishOutcome::Held { request_id };
        }
        match result {
            Ok(()) => {
                self.running.remove(&request_id);
                self.clear_notice(&request_id);
                ApprovalFinishOutcome::Cleared { request_id }
            }
            Err(error) => self.finish_error(request_id, answer, error, pending),
        }
    }

    fn finish_error(
        &mut self,
        request_id: String,
        answer: RunningAnswer,
        error: ApprovalAnswerError,
        pending: bool,
    ) -> ApprovalFinishOutcome {
        self.running.remove(&request_id);
        if !pending {
            self.clear_notice(&request_id);
            return ApprovalFinishOutcome::Cleared { request_id };
        }
        match error {
            ApprovalAnswerError::RequestUnavailable => {
                self.failed.remove(&request_id);
                self.unavailable
                    .insert(request_id.clone(), answer.thread_id);
                ApprovalFinishOutcome::Stale { request_id }
            }
            ApprovalAnswerError::UnknownRequest => self.finish_failure(
                request_id,
                answer.thread_id,
                APPROVAL_UNKNOWN_REQUEST_REASON.to_string(),
            ),
            ApprovalAnswerError::Message(reason) => {
                self.finish_failure(request_id, answer.thread_id, reason)
            }
            ApprovalAnswerError::RequestEnded => {
                self.clear_notice(&request_id);
                ApprovalFinishOutcome::Cleared { request_id }
            }
        }
    }

    fn finish_failure(
        &mut self,
        request_id: String,
        thread_id: String,
        reason: String,
    ) -> ApprovalFinishOutcome {
        self.set_finished_failure(&request_id, thread_id, &reason);
        ApprovalFinishOutcome::Failed { request_id, reason }
    }

    fn clear_notice(&mut self, request_id: &str) {
        self.failed.remove(request_id);
        self.unavailable.remove(request_id);
    }

    fn set_finished_failure(&mut self, request_id: &str, thread_id: String, reason: &str) {
        self.failed.insert(
            request_id.to_string(),
            FailedAnswer {
                thread_id,
                reason: reason.to_string(),
            },
        );
    }

    fn set_failed(&mut self, request: &ApprovalPressRequest, reason: String) {
        self.failed.insert(
            request.request_id.clone(),
            FailedAnswer {
                thread_id: request.thread_id.clone(),
                reason,
            },
        );
    }
}

#[cfg(test)]
#[path = "approval_card_model_tests.rs"]
mod tests;
