//! Approval request records, rows and decisions.
//!
//! Rules: spec 12 B1 to B18, E1 to E9 and E11.

use crate::run_actions::answer_request_action;
use crate::run_activity::stored_activity_item_id;
use crate::run_state::{RunBuilder, decode_payload, require_ids, thread_id_from_stream};
use crate::run_types::*;
use crate::text::trim_white_space;
use crate::thread::{ACTIVITY_ITEM_CHANGED_EVENT, require_thread};
use crate::{CoreError, DecisionState};
use raktar_messages::{
    APPROVAL_ANSWER_STATE_LIVE, APPROVAL_ANSWER_STATE_UNAVAILABLE, APPROVAL_DECISION_APPROVE,
    APPROVAL_DECISION_DECLINE, APPROVAL_REQUEST_STATE_CANCELLED, APPROVAL_REQUEST_STATE_EXPIRED,
    APPROVAL_REQUEST_STATE_PENDING, APPROVAL_REQUEST_STATE_RESOLVED, ActivityItemChanged,
    ActivityItemRecord, ApprovalDecision, ApprovalRequestEnd, ApprovalRequestOutcome,
    ApprovalRequestRecord, PendingRequestSummary, ToValue, Value, record_field,
};

const REQUEST_ROW_ID_PREFIX: &str = "request:";
const FIELD_REQUEST_ID: &str = "request_id";
const FIELD_KIND: &str = "kind";
const FIELD_DETAIL: &str = "detail";
const FIELD_PATHS_UNKNOWN: &str = "paths_unknown";
const FIELD_REASON: &str = "reason";
const FIELD_STARTED_AT: &str = "started_at";
const FIELD_COMPLETED_AT: &str = "completed_at";
const FIELD_APPROVAL_DECISION: &str = "approval_decision";
const FIELD_TOOL_ITEM_ID: &str = "tool_item_id";
const COMPLETED_BODY_EXTRA_FIELDS: usize = 2;

/// Reason that ends one approval request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalRequestEndReason {
    Approved,
    Declined,
    Stop,
    SteerRestart,
    AgentExit,
    OrderlyClose,
    FailedConnection,
    StartAfterCrash,
}

impl ApprovalRequestEndReason {
    pub fn outcome(self) -> ApprovalRequestOutcome {
        match self {
            Self::Approved | Self::Declined => ApprovalRequestOutcome::Resolved,
            Self::Stop | Self::SteerRestart | Self::AgentExit | Self::OrderlyClose => {
                ApprovalRequestOutcome::Cancelled
            }
            Self::FailedConnection | Self::StartAfterCrash => ApprovalRequestOutcome::Expired,
        }
    }

    pub fn approval_decision(self) -> Option<&'static str> {
        match self {
            Self::Approved => Some(APPROVAL_DECISION_APPROVE),
            Self::Declined => Some(APPROVAL_DECISION_DECLINE),
            _ => None,
        }
    }

    fn row_status(self) -> &'static str {
        match self {
            Self::Approved => ACTIVITY_ITEM_STATUS_COMPLETED,
            Self::Declined
            | Self::SteerRestart
            | Self::AgentExit
            | Self::OrderlyClose
            | Self::StartAfterCrash => ACTIVITY_ITEM_STATUS_CANCELLED,
            Self::Stop => ACTIVITY_ITEM_STATUS_INTERRUPTED,
            Self::FailedConnection => ACTIVITY_ITEM_STATUS_FAILED,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ApprovalRequestState {
    pub(crate) record: ApprovalRequestRecord,
    pub(crate) thread_id: String,
    pub(crate) run_id: String,
    pub(crate) row: Option<ActivityItemRecord>,
    pub(crate) place: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalRequestPending {
    pub command_id: String,
    pub event_id: String,
    pub occurred_at: String,
    pub run_id: String,
    pub request_id: String,
    pub kind: String,
    pub detail: String,
    pub paths_unknown: bool,
    pub reason: Option<String>,
    pub tool_item_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalRequestEnded {
    pub command_id: String,
    pub event_id: String,
    pub occurred_at: String,
    pub thread_id: String,
    pub request_id: String,
    pub reason: ApprovalRequestEndReason,
    pub previous_row: Option<ActivityItemRecord>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnswerApprovalRequest {
    pub command_id: String,
    pub event_id: String,
    pub occurred_at: String,
    pub thread_id: String,
    pub request_id: String,
    pub decision: ApprovalDecision,
}

/// Stable activity item id of the request row of one approval request.
pub fn approval_request_row_id(request_id: &str) -> String {
    stored_activity_item_id(&format!("{REQUEST_ROW_ID_PREFIX}{request_id}"))
}

impl DecisionState {
    pub fn pending_request_mark(&self, thread_id: &str) -> Option<PendingRequestSummary> {
        let mut newest: Option<&ApprovalRequestState> = None;
        for request in self.approval_requests.values() {
            if request.thread_id != thread_id
                || request.record.state != APPROVAL_REQUEST_STATE_PENDING
            {
                continue;
            }
            if newest.is_none_or(|current| request_is_newer(request, current)) {
                newest = Some(request);
            }
        }
        newest.map(|request| PendingRequestSummary {
            request_id: request.record.request_id.clone(),
            kind: request.record.kind.clone(),
            created_at: request.record.created_at.clone(),
        })
    }

    pub fn pending_request_count(&self, thread_id: &str) -> usize {
        self.approval_requests
            .values()
            .filter(|request| {
                request.thread_id == thread_id
                    && request.record.state == APPROVAL_REQUEST_STATE_PENDING
            })
            .count()
    }

    pub fn pending_approval_threads(&self) -> Vec<String> {
        let mut threads = Vec::new();
        for request in self.approval_requests.values() {
            if request.record.state == APPROVAL_REQUEST_STATE_PENDING
                && !threads.contains(&request.thread_id)
            {
                threads.push(request.thread_id.clone());
            }
        }
        threads
    }

    pub(crate) fn approval_request(&self, request_id: &str) -> Option<&ApprovalRequestState> {
        self.approval_requests.get(request_id)
    }

    pub fn pending_request_ids(&self, thread_id: &str) -> Vec<String> {
        self.approval_requests
            .values()
            .filter(|request| {
                request.thread_id == thread_id
                    && request.record.state == APPROVAL_REQUEST_STATE_PENDING
            })
            .map(|request| request.record.request_id.clone())
            .collect()
    }
}

fn request_is_newer(left: &ApprovalRequestState, right: &ApprovalRequestState) -> bool {
    left.record
        .created_at
        .cmp(&right.record.created_at)
        .then_with(|| left.record.request_id.cmp(&right.record.request_id))
        .is_gt()
}

pub fn decide_approval_request_pending(
    state: &DecisionState,
    input: &ApprovalRequestPending,
) -> Result<RunDecision, CoreError> {
    require_ids(&[&input.command_id, &input.run_id, &input.request_id])?;
    let run_id = trim_white_space(&input.run_id).to_string();
    let request_id = trim_white_space(&input.request_id).to_string();
    let run = state
        .run(&run_id)
        .cloned()
        .ok_or(CoreError::Run(RunError::RunNotFound))?;
    let thread = require_thread(state, &run.thread_id)?;
    if thread.deleted_at.is_some() {
        return Err(CoreError::Thread(crate::ThreadError::ThreadNotFound));
    }
    if run.status != THREAD_STATUS_RUNNING {
        return Err(CoreError::Run(RunError::InvalidRunState {
            status: run.status.clone(),
        }));
    }
    let mut builder = RunBuilder::new(
        state,
        &input.command_id,
        &input.event_id,
        &input.occurred_at,
    );
    let reason = normalized_reason(input.reason.as_deref());
    let record = ApprovalRequestRecord {
        request_id: request_id.clone(),
        kind: input.kind.clone(),
        state: APPROVAL_REQUEST_STATE_PENDING.to_string(),
        approval_decision: None,
        answer_state: APPROVAL_ANSWER_STATE_LIVE.to_string(),
        reason: reason.clone(),
        created_at: input.occurred_at.clone(),
        resolved_at: None,
    };
    builder.emit(
        APPROVAL_REQUEST_PENDING_EVENT,
        &run.thread_id,
        Some(&run.run_id),
        record.to_value(),
    )?;
    let ordinal = builder.state.next_item_ordinal(&run_id)?;
    let item = request_row_item(input, &request_id, reason.as_deref(), &run, ordinal);
    emit_request_row(&mut builder, &run.thread_id, &run.run_id, item)?;
    builder.finish(RunReply::ApprovalRequestPending { request_id })
}

fn normalized_reason(reason: Option<&str>) -> Option<String> {
    let text = reason?;
    if trim_white_space(text).is_empty() {
        None
    } else {
        Some(text.to_string())
    }
}

fn request_row_item(
    input: &ApprovalRequestPending,
    request_id: &str,
    reason: Option<&str>,
    run: &raktar_messages::RunRecord,
    ordinal: u64,
) -> ActivityItemRecord {
    let mut fields = vec![
        (
            FIELD_REQUEST_ID.to_string(),
            Value::Text(request_id.to_string()),
        ),
        (FIELD_KIND.to_string(), Value::Text(input.kind.clone())),
        (FIELD_DETAIL.to_string(), Value::Text(input.detail.clone())),
        (
            FIELD_STARTED_AT.to_string(),
            Value::Text(input.occurred_at.clone()),
        ),
    ];
    if input.paths_unknown {
        fields.push((FIELD_PATHS_UNKNOWN.to_string(), Value::Bool(true)));
    }
    if let Some(reason) = reason {
        fields.push((FIELD_REASON.to_string(), Value::Text(reason.to_string())));
    }
    if let Some(tool_item_id) = input.tool_item_id.as_deref() {
        let trimmed = trim_white_space(tool_item_id);
        if !trimmed.is_empty() {
            fields.push((
                FIELD_TOOL_ITEM_ID.to_string(),
                Value::Text(stored_activity_item_id(trimmed)),
            ));
        }
    }
    ActivityItemRecord {
        item_id: approval_request_row_id(request_id),
        thread_id: run.thread_id.clone(),
        run_id: Some(run.run_id.clone()),
        attempt_id: run.current_attempt.clone(),
        ordinal,
        item_type: ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST.to_string(),
        status: ACTIVITY_ITEM_STATUS_WAITING.to_string(),
        body: Value::Record(fields),
        updated_at: input.occurred_at.clone(),
    }
}

fn emit_request_row(
    builder: &mut RunBuilder<'_>,
    thread_id: &str,
    run_id: &str,
    item: ActivityItemRecord,
) -> Result<(), CoreError> {
    builder.emit(
        ACTIVITY_ITEM_CHANGED_EVENT,
        thread_id,
        Some(run_id),
        ActivityItemChanged {
            item,
            continues_from: None,
        }
        .to_value(),
    )
}

pub fn decide_approval_request_ended(
    state: &DecisionState,
    input: &ApprovalRequestEnded,
) -> Result<RunDecision, CoreError> {
    require_ids(&[&input.command_id, &input.thread_id, &input.request_id])?;
    let thread_id = trim_white_space(&input.thread_id).to_string();
    let request_id = trim_white_space(&input.request_id).to_string();
    require_thread(state, &thread_id)?;
    let reason = input.reason;
    let mut builder = RunBuilder::new(
        state,
        &input.command_id,
        &input.event_id,
        &input.occurred_at,
    );
    end_pending_request(
        &mut builder,
        &thread_id,
        &request_id,
        reason,
        input.previous_row.clone(),
    )?;
    builder.finish(RunReply::ApprovalRequestEnded { request_id })
}

pub fn decide_answer_approval_request(
    state: &DecisionState,
    input: &AnswerApprovalRequest,
) -> Result<RunDecision, CoreError> {
    require_ids(&[&input.command_id, &input.thread_id, &input.request_id])?;
    let thread_id = trim_white_space(&input.thread_id).to_string();
    let request_id = trim_white_space(&input.request_id).to_string();
    require_thread(state, &thread_id)?;
    let Some(request) = state.approval_request(&request_id) else {
        return Err(CoreError::Run(RunError::RequestNotFound));
    };
    if request.thread_id != thread_id {
        return Err(CoreError::Run(RunError::RequestNotFound));
    }
    if request.record.state != APPROVAL_REQUEST_STATE_PENDING {
        return Err(CoreError::Run(RunError::RequestEnded));
    }
    if request.record.answer_state != APPROVAL_ANSWER_STATE_LIVE {
        return Err(CoreError::Run(RunError::RequestUnavailable));
    }
    let reason = match input.decision {
        ApprovalDecision::Approve => ApprovalRequestEndReason::Approved,
        ApprovalDecision::Decline => ApprovalRequestEndReason::Declined,
    };
    let mut builder = RunBuilder::new(
        state,
        &input.command_id,
        &input.event_id,
        &input.occurred_at,
    );
    end_pending_request(&mut builder, &thread_id, &request_id, reason, None)?;
    builder.queued_actions.push(answer_request_action(
        &builder.command_id,
        &builder.occurred_at,
        &thread_id,
        &request_id,
        input.decision,
    ));
    builder.finish(RunReply::ApprovalRequestAnswered { request_id })
}

pub(crate) fn cancel_pending_requests(
    builder: &mut RunBuilder<'_>,
    thread_id: &str,
    reason: ApprovalRequestEndReason,
) -> Result<(), CoreError> {
    let pending = builder.state.pending_request_ids(thread_id);
    for request_id in pending {
        end_pending_request(builder, thread_id, &request_id, reason, None)?;
    }
    Ok(())
}

pub(crate) fn end_pending_request(
    builder: &mut RunBuilder<'_>,
    thread_id: &str,
    request_id: &str,
    reason: ApprovalRequestEndReason,
    previous_row: Option<ActivityItemRecord>,
) -> Result<(), CoreError> {
    let Some(existing) = builder.state.approval_request(request_id).cloned() else {
        return Err(CoreError::Run(RunError::RequestNotFound));
    };
    if existing.thread_id != thread_id {
        return Err(CoreError::Run(RunError::RequestNotFound));
    }
    if existing.record.state != APPROVAL_REQUEST_STATE_PENDING {
        return Err(CoreError::Run(RunError::RequestEnded));
    }
    let row = existing.row.clone().or(previous_row);
    let payload = ApprovalRequestEnd {
        request_id: request_id.to_string(),
        outcome: reason.outcome(),
        approval_decision: reason.approval_decision().map(str::to_owned),
    };
    let run_ref = (!existing.run_id.is_empty()).then_some(existing.run_id.as_str());
    builder.emit(
        APPROVAL_REQUEST_ENDED_EVENT,
        thread_id,
        run_ref,
        payload.to_value(),
    )?;
    if let Some(mut item) = row {
        let ordinal = item.ordinal;
        item.status = reason.row_status().to_string();
        item.updated_at = builder.occurred_at.clone();
        item.body = complete_row_body(&item.body, &builder.occurred_at, reason.approval_decision());
        emit_request_row(builder, thread_id, &existing.run_id, item)?;
        if let Some(request) = builder.state.approval_requests.get_mut(request_id) {
            request.place = Some(ordinal);
        }
    }
    if let Some(request) = builder.state.approval_requests.get_mut(request_id) {
        request.row = None;
    }
    Ok(())
}

fn complete_row_body(body: &Value, completed_at: &str, approval_decision: Option<&str>) -> Value {
    let Value::Record(fields) = body else {
        return body.clone();
    };
    let mut next = Vec::with_capacity(fields.len().saturating_add(COMPLETED_BODY_EXTRA_FIELDS));
    let mut replaced = false;
    for (name, value) in fields {
        if name == FIELD_COMPLETED_AT {
            next.push((name.clone(), Value::Text(completed_at.to_string())));
            replaced = true;
        } else if name != FIELD_APPROVAL_DECISION {
            next.push((name.clone(), value.clone()));
        }
    }
    if !replaced {
        next.push((
            FIELD_COMPLETED_AT.to_string(),
            Value::Text(completed_at.to_string()),
        ));
    }
    if let Some(decision) = approval_decision {
        next.push((
            FIELD_APPROVAL_DECISION.to_string(),
            Value::Text(decision.to_string()),
        ));
    }
    Value::Record(next)
}

pub(crate) fn apply_approval_request_pending(
    mut state: DecisionState,
    event: &raktar_messages::Event,
) -> Result<DecisionState, CoreError> {
    let record: ApprovalRequestRecord = decode_payload(event.payload.clone())?;
    let thread_id = thread_id_from_stream(&event.stream)?.to_string();
    if state.thread(&thread_id).is_none() {
        return Err(malformed_request_event());
    }
    let request_id = record.request_id.clone();
    let request = ApprovalRequestState {
        record,
        thread_id,
        run_id: event.run_id.clone().unwrap_or_default(),
        row: None,
        place: None,
    };
    state.approval_requests.insert(request_id, request);
    Ok(state)
}

pub(crate) fn apply_approval_request_ended(
    mut state: DecisionState,
    event: &raktar_messages::Event,
) -> Result<DecisionState, CoreError> {
    let payload: ApprovalRequestEnd = decode_payload(event.payload.clone())?;
    let Some(request) = state.approval_requests.get_mut(&payload.request_id) else {
        return Err(malformed_request_event());
    };
    request.record.state = match payload.outcome {
        ApprovalRequestOutcome::Resolved => APPROVAL_REQUEST_STATE_RESOLVED.to_string(),
        ApprovalRequestOutcome::Cancelled => APPROVAL_REQUEST_STATE_CANCELLED.to_string(),
        ApprovalRequestOutcome::Expired => APPROVAL_REQUEST_STATE_EXPIRED.to_string(),
    };
    request.record.approval_decision = payload.approval_decision;
    if payload.outcome != ApprovalRequestOutcome::Resolved {
        request.record.answer_state = APPROVAL_ANSWER_STATE_UNAVAILABLE.to_string();
    }
    request.record.resolved_at = Some(event.occurred_at.clone());
    request.record.reason = None;
    request.row = None;
    Ok(state)
}

pub fn record_request_row(state: &mut DecisionState, item: &ActivityItemRecord) {
    if item.item_type != ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST {
        return;
    }
    let Ok(Value::Text(request_id)) = record_field(&item.body, FIELD_REQUEST_ID) else {
        return;
    };
    if let Some(request) = state.approval_requests.get_mut(request_id) {
        if request.record.state == APPROVAL_REQUEST_STATE_PENDING {
            request.row = Some(item.clone());
        }
        request.place = Some(item.ordinal);
    }
}

fn malformed_request_event() -> CoreError {
    CoreError::Thread(crate::ThreadError::MalformedEventPayload)
}
