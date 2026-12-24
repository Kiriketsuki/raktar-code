use std::cmp::Ordering;

use raktar_messages::{RunRecord, ThreadRecord};

use crate::run_state::presented_run;
use crate::run_types::{THREAD_STATUS_COMPLETED, THREAD_STATUS_FAILED};
use crate::thread::{
    EventInput, THREAD_VISITED_EVENT, ThreadError, require_thread, thread_event,
    thread_read_model_change, validate_common_ids,
};
use crate::visit_time::{compare_timestamps, is_valid_timestamp, one_millisecond_before};
use crate::{CoreError, Decision, DecisionState, Reply};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisitThread {
    pub command_id: String,
    pub event_id: String,
    pub occurred_at: String,
    pub thread_id: String,
    pub visit_time: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarkThreadUnread {
    pub command_id: String,
    pub event_id: String,
    pub occurred_at: String,
    pub thread_id: String,
}

pub fn decide_visit_thread(
    state: &DecisionState,
    command: &VisitThread,
) -> Result<Decision, CoreError> {
    validate_common_ids(&command.command_id, &command.thread_id)?;
    if !is_valid_timestamp(&command.visit_time) {
        return Err(CoreError::Thread(ThreadError::InvalidVisitTime));
    }
    let current = require_thread(state, &command.thread_id)?.clone();
    if let Some(existing) = current.last_visited_at.as_deref()
        && compare_timestamps(&command.visit_time, existing) != Some(Ordering::Greater)
    {
        return Ok(unchanged_decision(Reply::ThreadVisited));
    }
    visit_decision(
        state,
        VisitEventIds {
            command_id: &command.command_id,
            event_id: &command.event_id,
            occurred_at: &command.occurred_at,
        },
        &current,
        command.visit_time.clone(),
        Reply::ThreadVisited,
    )
}

pub fn decide_mark_thread_unread(
    state: &DecisionState,
    command: &MarkThreadUnread,
) -> Result<Decision, CoreError> {
    validate_common_ids(&command.command_id, &command.thread_id)?;
    let current = require_thread(state, &command.thread_id)?.clone();
    let last_visited_at = mark_unread_visit_time(state, &current.thread_id)?;
    visit_decision(
        state,
        VisitEventIds {
            command_id: &command.command_id,
            event_id: &command.event_id,
            occurred_at: &command.occurred_at,
        },
        &current,
        last_visited_at,
        Reply::ThreadMarkedUnread,
    )
}

pub(crate) fn last_visit_before(time: &str) -> Result<String, CoreError> {
    one_millisecond_before(time).ok_or(CoreError::Thread(ThreadError::InvalidVisitTime))
}

struct VisitEventIds<'a> {
    command_id: &'a str,
    event_id: &'a str,
    occurred_at: &'a str,
}

fn visit_decision(
    state: &DecisionState,
    ids: VisitEventIds<'_>,
    current: &ThreadRecord,
    last_visited_at: String,
    reply: Reply,
) -> Result<Decision, CoreError> {
    let record = ThreadRecord {
        last_visited_at: Some(last_visited_at),
        ..current.clone()
    };
    let position = state.next_thread_stream_position(&current.thread_id)?;
    let event = thread_event(
        &EventInput {
            command_id: ids.command_id,
            event_id: ids.event_id,
            occurred_at: ids.occurred_at,
            event_type: THREAD_VISITED_EVENT,
        },
        &record,
        position,
    );
    let change = thread_read_model_change(&record)?;
    Ok(Decision {
        events: vec![event],
        read_model_changes: vec![change],
        queued_actions: Vec::new(),
        cancelled_action_ids: Vec::new(),
        reply,
        dropped_rule_count: 0,
    })
}

fn mark_unread_visit_time(state: &DecisionState, thread_id: &str) -> Result<String, CoreError> {
    let runs: Vec<RunRecord> = state.thread_runs(thread_id).into_iter().cloned().collect();
    let run = presented_run(&runs).ok_or_else(mark_unread_unavailable)?;
    if !matches!(
        run.status.as_str(),
        THREAD_STATUS_COMPLETED | THREAD_STATUS_FAILED
    ) {
        return Err(mark_unread_unavailable());
    }
    let finish = run
        .completed_at
        .as_deref()
        .ok_or_else(mark_unread_unavailable)?;
    one_millisecond_before(finish).ok_or_else(mark_unread_unavailable)
}

fn mark_unread_unavailable() -> CoreError {
    CoreError::Thread(ThreadError::MarkUnreadUnavailable)
}

fn unchanged_decision(reply: Reply) -> Decision {
    Decision {
        events: Vec::new(),
        read_model_changes: Vec::new(),
        queued_actions: Vec::new(),
        cancelled_action_ids: Vec::new(),
        reply,
        dropped_rule_count: 0,
    }
}
