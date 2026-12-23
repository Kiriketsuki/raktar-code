use crate::run_actions::{queued_message_item, start_turn_action};
use crate::run_read_models::read_model_changes;
use crate::run_types::*;
use crate::text::id_within_limit;
use crate::thread::THREAD_STREAM_PREFIX;
use crate::{CoreError, Decision, DecisionState, Reply, apply, thread_stream};
use raktar_messages::{
    ActivityItemChanged, ActivityItemRecord, ApprovalRequestEnd, AttemptRecord, FromValue,
    MessageError, PendingRequestSummary, RunRecord, ThreadRecord, ToValue, Value,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PendingApprovalRequest {
    pub(crate) summary: PendingRequestSummary,
    pub(crate) run_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RunBuilder<'a> {
    before: &'a DecisionState,
    pub(crate) state: DecisionState,
    pub(crate) events: Vec<raktar_messages::Event>,
    pub(crate) queued_actions: Vec<raktar_messages::ActionRequest>,
    pub(crate) cancelled_action_ids: Vec<String>,
    pub(crate) command_id: String,
    pub(crate) occurred_at: String,
    base_event_id: String,
    next_event_index: usize,
}

impl<'a> RunBuilder<'a> {
    pub(crate) fn new(
        state: &'a DecisionState,
        command_id: &str,
        event_id: &str,
        occurred_at: &str,
    ) -> Self {
        Self {
            before: state,
            state: state.clone(),
            events: Vec::new(),
            queued_actions: Vec::new(),
            cancelled_action_ids: Vec::new(),
            command_id: command_id.to_string(),
            occurred_at: occurred_at.to_string(),
            base_event_id: event_id.to_string(),
            next_event_index: 0,
        }
    }

    pub(crate) fn emit(
        &mut self,
        event_type: &str,
        thread_id: &str,
        run_id: Option<&str>,
        payload: Value,
    ) -> Result<(), CoreError> {
        let stream_position = self.state.next_thread_stream_position(thread_id)?;
        let event_id = derived_event_id(&self.base_event_id, self.next_event_index)?;
        self.next_event_index = self
            .next_event_index
            .checked_add(1)
            .ok_or(CoreError::StreamPositionOverflow)?;
        let event = raktar_messages::Event {
            event_sequence: 0,
            event_id,
            command_id: Some(self.command_id.clone()),
            stream: thread_stream(thread_id),
            stream_position,
            event_type: event_type.to_string(),
            occurred_at: self.occurred_at.clone(),
            run_id: run_id.map(str::to_string),
            turn_step_id: None,
            payload,
        };
        let previous = std::mem::take(&mut self.state);
        let next = apply(previous, &event)?;
        self.state = next;
        self.events.push(event);
        Ok(())
    }

    pub(crate) fn finish(self, reply: RunReply) -> Result<RunDecision, CoreError> {
        let RunBuilder {
            before,
            state,
            events,
            queued_actions,
            cancelled_action_ids,
            ..
        } = self;
        let read_model_changes = read_model_changes(before, &state, &events)?;
        Ok(RunDecision {
            events,
            read_model_changes,
            queued_actions,
            cancelled_action_ids,
            reply,
        })
    }

    pub(crate) fn finish_as_decision(self, reply: Reply) -> Result<Decision, CoreError> {
        let RunBuilder {
            before,
            state,
            events,
            queued_actions,
            cancelled_action_ids,
            ..
        } = self;
        let read_model_changes = read_model_changes(before, &state, &events)?;
        Ok(Decision {
            events,
            read_model_changes,
            queued_actions,
            cancelled_action_ids,
            reply,
            dropped_rule_count: 0,
        })
    }
}

fn derived_event_id(base: &str, index: usize) -> Result<String, CoreError> {
    if index == 0 {
        return Ok(base.to_string());
    }
    let number = index
        .checked_add(1)
        .ok_or(CoreError::StreamPositionOverflow)?;
    Ok(format!("{base}:{number}"))
}

impl DecisionState {
    pub fn run(&self, run_id: &str) -> Option<&RunRecord> {
        self.runs.get(run_id)
    }

    pub fn runs(&self) -> impl Iterator<Item = &RunRecord> {
        self.runs.values()
    }

    pub fn thread_runs(&self, thread_id: &str) -> Vec<&RunRecord> {
        let mut runs: Vec<&RunRecord> = self
            .runs
            .values()
            .filter(|run| run.thread_id == thread_id)
            .collect();
        runs.sort_by_key(|run| run.ordinal);
        runs
    }

    pub fn attempt(&self, attempt_id: &str) -> Option<&AttemptRecord> {
        self.attempts.get(attempt_id)
    }

    pub fn run_attempts(&self, run_id: &str) -> Vec<&AttemptRecord> {
        let mut attempts: Vec<&AttemptRecord> = self
            .attempts
            .values()
            .filter(|attempt| attempt.run_id == run_id)
            .collect();
        attempts.sort_by_key(|attempt| attempt.ordinal);
        attempts
    }

    pub fn highest_item_number(&self, run_id: &str) -> Option<u64> {
        self.item_numbers.get(run_id).copied()
    }

    pub fn next_item_number(&self, run_id: &str) -> Result<u64, CoreError> {
        let Some(highest) = self.item_numbers.get(run_id).copied() else {
            return Ok(FIRST_ITEM_NUMBER);
        };
        let next = highest
            .checked_add(FIRST_ITEM_NUMBER)
            .ok_or(CoreError::Run(RunError::OrdinalOverflow))?;
        if next >= RUN_ORDINAL_STRIDE {
            return Err(CoreError::Run(RunError::OrdinalOverflow));
        }
        Ok(next)
    }

    pub fn next_item_ordinal(&self, run_id: &str) -> Result<u64, CoreError> {
        let run = self
            .run(run_id)
            .ok_or(CoreError::Run(RunError::RunNotFound))?;
        let item_number = self.next_item_number(run_id)?;
        item_ordinal(run.ordinal, item_number)
    }

    pub fn pending_request_mark(&self, thread_id: &str) -> Option<&PendingRequestSummary> {
        self.pending_approval_requests
            .get(thread_id)
            .and_then(|requests| newest_summary(requests))
    }

    pub fn pending_request_count(&self, thread_id: &str) -> usize {
        self.pending_approval_requests
            .get(thread_id)
            .map_or(0, Vec::len)
    }

    pub(crate) fn pending_requests_for(&self, thread_id: &str) -> Vec<(String, String)> {
        self.pending_approval_requests
            .get(thread_id)
            .map(|requests| {
                requests
                    .iter()
                    .map(|request| (request.summary.request_id.clone(), request.run_id.clone()))
                    .collect()
            })
            .unwrap_or_default()
    }

    pub(crate) fn pending_request_run_id(
        &self,
        thread_id: &str,
        request_id: &str,
    ) -> Option<String> {
        self.pending_approval_requests
            .get(thread_id)
            .and_then(|requests| {
                requests
                    .iter()
                    .find(|request| request.summary.request_id == request_id)
            })
            .map(|request| request.run_id.clone())
    }
}

pub(crate) fn require_ids(ids: &[&str]) -> Result<(), CoreError> {
    if ids.iter().any(|id| !id_within_limit(id)) {
        return Err(CoreError::Thread(crate::ThreadError::InvalidId));
    }
    Ok(())
}

pub(crate) fn require_new_user_message_id(
    state: &DecisionState,
    message_id: &str,
) -> Result<(), CoreError> {
    if state.runs().any(|run| run.user_message_id == message_id) {
        return Err(CoreError::Run(RunError::MessageIdExists));
    }
    Ok(())
}

fn newest_summary(requests: &[PendingApprovalRequest]) -> Option<&PendingRequestSummary> {
    requests
        .iter()
        .map(|request| &request.summary)
        .max_by(|left, right| {
            left.created_at
                .cmp(&right.created_at)
                .then_with(|| left.request_id.cmp(&right.request_id))
        })
}

pub fn presented_run(runs: &[RunRecord]) -> Option<&RunRecord> {
    let mut ordered: Vec<&RunRecord> = runs.iter().collect();
    ordered.sort_by_key(|run| run.ordinal);
    let mut presented = None;
    for run in ordered.iter().copied() {
        if run_excluded(run, &ordered) {
            continue;
        }
        presented = Some(run);
    }
    presented
}

fn run_excluded(run: &RunRecord, ordered: &[&RunRecord]) -> bool {
    if run.status == THREAD_STATUS_QUEUED && run.on_hold {
        return true;
    }
    if run.status != THREAD_STATUS_CANCELLED || run.started_at.is_some() {
        return false;
    }
    outlived_by_earlier_run(run, ordered)
}

fn outlived_by_earlier_run(cancelled: &RunRecord, ordered: &[&RunRecord]) -> bool {
    ordered.iter().any(|earlier| {
        earlier.ordinal < cancelled.ordinal
            && earlier.status != THREAD_STATUS_QUEUED
            && outlives(earlier, cancelled)
    })
}

fn outlives(earlier: &RunRecord, cancelled: &RunRecord) -> bool {
    match (&earlier.completed_at, &cancelled.completed_at) {
        (None, _) => true,
        (Some(_), None) => false,
        (Some(earlier_at), Some(cancelled_at)) => earlier_at >= cancelled_at,
    }
}

pub fn thread_status_from_runs(runs: &[RunRecord]) -> String {
    presented_run(runs)
        .map(|run| run.status.clone())
        .unwrap_or_else(|| THREAD_STATUS_IDLE.to_string())
}

pub fn retire_blocker(state: &DecisionState, thread_id: &str) -> Option<RetireBlocker> {
    let mut queued = false;
    for run in state.runs.values().filter(|run| run.thread_id == thread_id) {
        if is_in_flight_status(&run.status) {
            return Some(RetireBlocker::InFlightRun);
        }
        if run.status == THREAD_STATUS_QUEUED {
            queued = true;
        }
    }
    if queued {
        return Some(RetireBlocker::QueuedMessage);
    }
    if state.pending_request_count(thread_id) > 0 {
        return Some(RetireBlocker::PendingApprovalRequest);
    }
    None
}

pub(crate) fn is_in_flight_status(status: &str) -> bool {
    matches!(
        status,
        THREAD_STATUS_PREPARING | THREAD_STATUS_STARTING | THREAD_STATUS_RUNNING
    )
}

pub(crate) fn latest_in_flight(state: &DecisionState, thread_id: &str) -> Option<RunRecord> {
    state
        .runs
        .values()
        .filter(|run| run.thread_id == thread_id && is_in_flight_status(&run.status))
        .max_by_key(|run| run.ordinal)
        .cloned()
}

pub(crate) fn next_run_ordinal(
    state: &DecisionState,
    thread_id: &str,
    exclude_run_id: Option<&str>,
) -> Result<u64, CoreError> {
    let highest = state
        .runs
        .values()
        .filter(|run| run.thread_id == thread_id && Some(run.run_id.as_str()) != exclude_run_id)
        .map(|run| run.ordinal)
        .max();
    match highest {
        None => Ok(FIRST_RUN_ORDINAL),
        Some(value) => value
            .checked_add(1)
            .ok_or(CoreError::StreamPositionOverflow),
    }
}

pub(crate) fn item_ordinal(run_ordinal: u64, item_number: u64) -> Result<u64, CoreError> {
    if !(FIRST_ITEM_NUMBER..RUN_ORDINAL_STRIDE).contains(&item_number) {
        return Err(CoreError::Run(RunError::OrdinalOverflow));
    }
    let base = run_ordinal
        .checked_mul(RUN_ORDINAL_STRIDE)
        .ok_or(CoreError::Run(RunError::OrdinalOverflow))?;
    base.checked_add(item_number)
        .ok_or(CoreError::Run(RunError::OrdinalOverflow))
}

pub(crate) fn queued_runs(state: &DecisionState, thread_id: &str) -> Vec<RunRecord> {
    let mut queued: Vec<RunRecord> = state
        .runs
        .values()
        .filter(|run| run.thread_id == thread_id && run.status == THREAD_STATUS_QUEUED)
        .cloned()
        .collect();
    queued.sort_by_key(|run| run.ordinal);
    queued
}

pub(crate) fn advance_queue(
    builder: &mut RunBuilder<'_>,
    thread_id: &str,
) -> Result<Option<String>, CoreError> {
    if latest_in_flight(&builder.state, thread_id).is_some() {
        return Ok(None);
    }
    let queued = queued_runs(&builder.state, thread_id);
    if queued.is_empty() || queued.iter().any(|run| run.on_hold) {
        return Ok(None);
    }
    let Some(mut run) = queued.into_iter().next() else {
        return Ok(None);
    };
    let attempt_id = run
        .current_attempt
        .clone()
        .ok_or(CoreError::Run(RunError::AttemptNotFound))?;
    let attempt = builder
        .state
        .attempt(&attempt_id)
        .cloned()
        .ok_or(CoreError::Run(RunError::AttemptNotFound))?;
    emit_queued_run_start(builder, thread_id, &mut run)?;
    builder.emit(
        RUN_UPDATED_EVENT,
        thread_id,
        Some(&run.run_id),
        run.to_value(),
    )?;
    let action = start_turn_action(&builder.command_id, &builder.occurred_at, &run, &attempt);
    builder.queued_actions.push(action);
    Ok(Some(run.run_id))
}

fn emit_queued_run_start(
    builder: &mut RunBuilder<'_>,
    thread_id: &str,
    run: &mut RunRecord,
) -> Result<(), CoreError> {
    let queued_message = run
        .queued_message
        .clone()
        .ok_or(CoreError::Run(RunError::MessageNotFound))?;
    let run_ordinal = queued_start_ordinal(&builder.state, thread_id, run)?;
    run.ordinal = run_ordinal;
    emit_queued_message_item(
        builder,
        thread_id,
        &run.run_id,
        run_ordinal,
        &queued_message,
    )?;
    run.status = THREAD_STATUS_STARTING.to_string();
    run.queued_message = None;
    Ok(())
}

fn queued_start_ordinal(
    state: &DecisionState,
    thread_id: &str,
    run: &RunRecord,
) -> Result<u64, CoreError> {
    let newer_run_started = state
        .thread_runs(thread_id)
        .into_iter()
        .any(|other| other.ordinal > run.ordinal && left_queue_by_start(other));
    if newer_run_started {
        next_run_ordinal(state, thread_id, Some(&run.run_id))
    } else {
        Ok(run.ordinal)
    }
}

fn left_queue_by_start(run: &RunRecord) -> bool {
    match run.status.as_str() {
        THREAD_STATUS_QUEUED => false,
        THREAD_STATUS_CANCELLED => run.started_at.is_some(),
        _ => true,
    }
}

fn emit_queued_message_item(
    builder: &mut RunBuilder<'_>,
    thread_id: &str,
    run_id: &str,
    run_ordinal: u64,
    queued_message: &raktar_messages::QueuedMessage,
) -> Result<(), CoreError> {
    let ordinal = item_ordinal(run_ordinal, FIRST_ITEM_NUMBER)?;
    let item = queued_message_item(thread_id, run_id, ordinal, queued_message);
    builder.emit(
        crate::thread::ACTIVITY_ITEM_CHANGED_EVENT,
        thread_id,
        Some(run_id),
        ActivityItemChanged {
            item,
            continues_from: None,
        }
        .to_value(),
    )
}

pub(crate) fn apply_run_event(
    state: DecisionState,
    event: &raktar_messages::Event,
) -> Result<DecisionState, CoreError> {
    let next = match event.event_type.as_str() {
        crate::thread::ACTIVITY_ITEM_CHANGED_EVENT => apply_activity_item_changed(state, event)?,
        RUN_CREATED_EVENT | RUN_UPDATED_EVENT => apply_run_changed(state, event)?,
        ATTEMPT_CREATED_EVENT | ATTEMPT_UPDATED_EVENT => apply_attempt_changed(state, event)?,
        APPROVAL_REQUEST_PENDING_EVENT => apply_request_pending(state, event)?,
        APPROVAL_REQUEST_ENDED_EVENT => apply_request_ended(state, event)?,
        _ => return Err(CoreError::UnknownEventType(event.event_type.clone())),
    };
    record_stream_position(next, event)
}

fn record_stream_position(
    mut state: DecisionState,
    event: &raktar_messages::Event,
) -> Result<DecisionState, CoreError> {
    let thread_id = thread_id_from_stream(&event.stream)?.to_string();
    state
        .thread_stream_positions
        .insert(thread_id, event.stream_position);
    Ok(state)
}

pub(crate) fn seed_thread_stream_position(
    state: &mut DecisionState,
    stream: &str,
    stream_position: u64,
) -> Result<(), CoreError> {
    let thread_id = thread_id_from_stream(stream)?.to_string();
    let current = state
        .thread_stream_positions
        .entry(thread_id)
        .or_insert(stream_position);
    if *current < stream_position {
        *current = stream_position;
    }
    Ok(())
}

pub(crate) fn record_item_place(
    state: &mut DecisionState,
    thread_id: &str,
    place: u64,
) -> Result<(), CoreError> {
    let run_ordinal = place
        .checked_div(RUN_ORDINAL_STRIDE)
        .ok_or(CoreError::Run(RunError::OrdinalOverflow))?;
    let item_number = place
        .checked_rem(RUN_ORDINAL_STRIDE)
        .ok_or(CoreError::Run(RunError::OrdinalOverflow))?;
    if item_number < FIRST_ITEM_NUMBER {
        return Ok(());
    }
    let Some(run) = state
        .runs
        .values()
        .find(|run| run.thread_id == thread_id && run.ordinal == run_ordinal)
    else {
        return Ok(());
    };
    let highest = state
        .item_numbers
        .entry(run.run_id.clone())
        .or_insert(item_number);
    if item_number > *highest {
        *highest = item_number;
    }
    Ok(())
}

fn apply_activity_item_changed(
    mut state: DecisionState,
    event: &raktar_messages::Event,
) -> Result<DecisionState, CoreError> {
    let payload: ActivityItemChanged = decode_payload(event.payload.clone())?;
    if event.stream != thread_stream(&payload.item.thread_id) {
        return Err(malformed_event());
    }
    record_item_number(&mut state, &payload.item)?;
    Ok(state)
}

pub(crate) fn record_item_number(
    state: &mut DecisionState,
    item: &ActivityItemRecord,
) -> Result<(), CoreError> {
    let Some(run_id) = &item.run_id else {
        return Ok(());
    };
    let item_number = item
        .ordinal
        .checked_rem(RUN_ORDINAL_STRIDE)
        .ok_or(CoreError::Run(RunError::OrdinalOverflow))?;
    if item_number < FIRST_ITEM_NUMBER {
        return Ok(());
    }
    let highest = state
        .item_numbers
        .entry(run_id.clone())
        .or_insert(item_number);
    if item_number > *highest {
        *highest = item_number;
    }
    Ok(())
}

fn apply_run_changed(
    mut state: DecisionState,
    event: &raktar_messages::Event,
) -> Result<DecisionState, CoreError> {
    let record: RunRecord = decode_payload(event.payload.clone())?;
    if event.stream != thread_stream(&record.thread_id) {
        return Err(malformed_event());
    }
    let thread_id = record.thread_id.clone();
    state.runs.insert(record.run_id.clone(), record);
    recompute_thread_status(&mut state, &thread_id, &event.occurred_at)?;
    Ok(state)
}

fn apply_attempt_changed(
    mut state: DecisionState,
    event: &raktar_messages::Event,
) -> Result<DecisionState, CoreError> {
    let record: AttemptRecord = decode_payload(event.payload.clone())?;
    let thread_id = state
        .runs
        .get(&record.run_id)
        .map(|run| run.thread_id.clone())
        .ok_or_else(malformed_event)?;
    if event.stream != thread_stream(&thread_id) {
        return Err(malformed_event());
    }
    state.attempts.insert(record.attempt_id.clone(), record);
    Ok(state)
}

fn apply_request_pending(
    mut state: DecisionState,
    event: &raktar_messages::Event,
) -> Result<DecisionState, CoreError> {
    let summary: PendingRequestSummary = decode_payload(event.payload.clone())?;
    let thread_id = thread_id_from_stream(&event.stream)?.to_string();
    if state.thread(&thread_id).is_none() {
        return Err(malformed_event());
    }
    let request = PendingApprovalRequest {
        summary,
        run_id: event.run_id.clone().unwrap_or_default(),
    };
    let list = state
        .pending_approval_requests
        .entry(thread_id)
        .or_default();
    list.retain(|existing| existing.summary.request_id != request.summary.request_id);
    list.push(request);
    Ok(state)
}

fn apply_request_ended(
    mut state: DecisionState,
    event: &raktar_messages::Event,
) -> Result<DecisionState, CoreError> {
    let record: ApprovalRequestEnd = decode_payload(event.payload.clone())?;
    let thread_id = thread_id_from_stream(&event.stream)?.to_string();
    if let Some(list) = state.pending_approval_requests.get_mut(&thread_id) {
        list.retain(|existing| existing.summary.request_id != record.request_id);
    }
    let empty = state
        .pending_approval_requests
        .get(&thread_id)
        .is_some_and(|list| list.is_empty());
    if empty {
        state.pending_approval_requests.remove(&thread_id);
    }
    Ok(state)
}

fn recompute_thread_status(
    state: &mut DecisionState,
    thread_id: &str,
    occurred_at: &str,
) -> Result<(), CoreError> {
    let runs: Vec<RunRecord> = state
        .runs
        .values()
        .filter(|run| run.thread_id == thread_id)
        .cloned()
        .collect();
    let status = thread_status_from_runs(&runs);
    if let Some(thread) = state.threads.get(thread_id)
        && thread.status != status
    {
        let updated = ThreadRecord {
            status,
            updated_at: occurred_at.to_string(),
            ..thread.clone()
        };
        state.threads.insert(thread_id.to_string(), updated);
    }
    Ok(())
}

pub(crate) fn decode_payload<T: FromValue>(payload: Value) -> Result<T, CoreError> {
    T::from_value(payload).map_err(|error| CoreError::Message(MessageError::Value(error)))
}

fn malformed_event() -> CoreError {
    CoreError::Thread(crate::ThreadError::MalformedEventPayload)
}

pub(crate) fn thread_id_from_stream(stream: &str) -> Result<&str, CoreError> {
    stream
        .strip_prefix(THREAD_STREAM_PREFIX)
        .filter(|thread_id| !thread_id.is_empty())
        .ok_or_else(malformed_event)
}
