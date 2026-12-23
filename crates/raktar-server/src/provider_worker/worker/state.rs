use raktar_messages::FailureItem;

use super::super::config::ProviderWorkerConfig;
use super::super::data::{
    ApprovalRequestRecord, ApprovalStatus, ProviderConversationRecord, ProviderSnapshot,
    ProviderWorkerRecord, TurnRecord,
};
use super::SharedState;

const CLOCK_ERROR_EVENT: &str = "provider_worker_clock_error";

pub(super) fn upsert_worker(state: &SharedState, record: &ProviderWorkerRecord) {
    let mut state = lock_state(state);
    if let Some(existing) = state
        .workers
        .iter_mut()
        .find(|worker| worker.id == record.id)
    {
        *existing = record.clone();
    } else {
        state.workers.push(record.clone());
    }
}

pub(super) fn upsert_conversation(state: &SharedState, record: &ProviderConversationRecord) {
    let mut state = lock_state(state);
    if let Some(existing) = state
        .conversations
        .iter_mut()
        .find(|conversation| conversation.id == record.id)
    {
        *existing = record.clone();
    } else {
        state.conversations.push(record.clone());
    }
}

pub(super) fn upsert_turn(state: &SharedState, record: &TurnRecord) {
    let mut state = lock_state(state);
    if let Some(existing) = state.turns.iter_mut().find(|turn| turn.id == record.id) {
        *existing = record.clone();
    } else {
        state.turns.push(record.clone());
    }
}

pub(super) fn upsert_approval(state: &SharedState, record: &ApprovalRequestRecord) {
    let mut state = lock_state(state);
    if let Some(existing) = state
        .approvals
        .iter_mut()
        .find(|approval| approval.request_id == record.request_id)
    {
        *existing = record.clone();
    } else {
        state.approvals.push(record.clone());
    }
}

pub(super) fn update_approval_status(
    state: &SharedState,
    request_id: &str,
    status: ApprovalStatus,
) -> Option<ApprovalRequestRecord> {
    let mut state = lock_state(state);
    let existing = state
        .approvals
        .iter_mut()
        .find(|approval| approval.request_id == request_id)?;
    existing.status = status;
    Some(existing.clone())
}

pub(super) fn lock_state(state: &SharedState) -> std::sync::MutexGuard<'_, ProviderSnapshot> {
    match state.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

pub(super) fn timestamp(config: &ProviderWorkerConfig) -> String {
    match config.clock.now() {
        Ok(time) => time.timestamp,
        Err(error) => {
            log_clock_error(error.tag());
            String::new()
        }
    }
}

pub(super) fn timestamp_ms(config: &ProviderWorkerConfig) -> u64 {
    match config.clock.now() {
        Ok(time) => match u64::try_from(time.unix_millis) {
            Ok(value) => value,
            Err(_) => 0,
        },
        Err(error) => {
            log_clock_error(error.tag());
            0
        }
    }
}

fn log_clock_error(tag: &str) {
    tracing::warn!(
        component = crate::logging::COMPONENT,
        event = CLOCK_ERROR_EVENT,
        error_tag = tag,
        message = "server clock failed for a provider worker timestamp"
    );
}

pub(super) fn failure(tag: &str, message: &str) -> FailureItem {
    FailureItem {
        tag: tag.to_string(),
        code: None,
        message: message.to_string(),
    }
}
