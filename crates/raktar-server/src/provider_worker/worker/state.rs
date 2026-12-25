use std::collections::HashMap;

use raktar_messages::FailureItem;

use super::super::config::ProviderWorkerConfig;
use super::super::data::{
    ApprovalRequestRecord, ApprovalStatus, ProviderConversationRecord, ProviderSnapshot,
    ProviderWorkerRecord, TurnRecord,
};
use super::SharedState;

const CLOCK_ERROR_EVENT: &str = "provider_worker_clock_error";

#[derive(Default)]
pub(crate) struct ProviderMemory {
    pub(crate) snapshot: ProviderSnapshot,
    next_turn_ordinals: HashMap<String, u64>,
}

pub(super) fn upsert_worker(state: &SharedState, record: &ProviderWorkerRecord) {
    let mut state = lock_state(state);
    if let Some(existing) = state
        .snapshot
        .workers
        .iter_mut()
        .find(|worker| worker.id == record.id)
    {
        *existing = record.clone();
    } else {
        state.snapshot.workers.push(record.clone());
    }
}

pub(super) fn upsert_conversation(state: &SharedState, record: &ProviderConversationRecord) {
    let mut state = lock_state(state);
    if let Some(existing) = state
        .snapshot
        .conversations
        .iter_mut()
        .find(|conversation| conversation.id == record.id)
    {
        *existing = record.clone();
    } else {
        state.snapshot.conversations.push(record.clone());
    }
}

pub(super) fn next_turn_ordinal(state: &SharedState, conversation_id: &str) -> u64 {
    let mut state = lock_state(state);
    let entry = state
        .next_turn_ordinals
        .entry(conversation_id.to_string())
        .or_insert(0);
    *entry = entry.saturating_add(1);
    *entry
}

pub(super) fn upsert_turn(state: &SharedState, record: &TurnRecord) {
    let mut state = lock_state(state);
    if let Some(existing) = state
        .snapshot
        .turns
        .iter_mut()
        .find(|turn| turn.id == record.id)
    {
        *existing = record.clone();
    } else {
        state.snapshot.turns.push(record.clone());
    }
}

pub(super) fn remove_turn(state: &SharedState, turn_id: &str) {
    let mut state = lock_state(state);
    state.snapshot.turns.retain(|turn| turn.id != turn_id);
}

pub(super) fn upsert_approval(state: &SharedState, record: &ApprovalRequestRecord) {
    let mut state = lock_state(state);
    if record.status != ApprovalStatus::Pending {
        state
            .snapshot
            .approvals
            .retain(|approval| approval.request_id != record.request_id);
        return;
    }
    if let Some(existing) = state
        .snapshot
        .approvals
        .iter_mut()
        .find(|approval| approval.request_id == record.request_id)
    {
        *existing = record.clone();
    } else {
        state.snapshot.approvals.push(record.clone());
    }
}

pub(super) fn remove_approval(
    state: &SharedState,
    request_id: &str,
) -> Option<ApprovalRequestRecord> {
    let mut state = lock_state(state);
    let index = state
        .snapshot
        .approvals
        .iter()
        .position(|approval| approval.request_id == request_id)?;
    Some(state.snapshot.approvals.remove(index))
}

pub(super) fn lock_state(state: &SharedState) -> std::sync::MutexGuard<'_, ProviderMemory> {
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
        Ok(time) => u64::try_from(time.unix_millis).unwrap_or_default(),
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

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use raktar_core::{ChangedPaths, RequestKind, ToolKind};

    use super::super::super::data::ProviderTurnStatus;
    use super::*;

    fn new_state() -> SharedState {
        Arc::new(Mutex::new(ProviderMemory::default()))
    }

    fn turn_record(id: &str, conversation_id: &str, ordinal: u64) -> TurnRecord {
        TurnRecord {
            id: id.to_string(),
            conversation_id: conversation_id.to_string(),
            ordinal,
            status: ProviderTurnStatus::Running,
            started_at: "2026-01-01T00:00:00Z".to_string(),
            completed_at: None,
        }
    }

    fn approval_record(request_id: &str, status: ApprovalStatus) -> ApprovalRequestRecord {
        ApprovalRequestRecord {
            request_id: request_id.to_string(),
            thread_id: "thread-1".to_string(),
            worker_id: "worker-1".to_string(),
            turn_id: "turn-1".to_string(),
            kind: RequestKind::Command,
            tool_kind: ToolKind::Execute,
            prompt: "run".to_string(),
            changed_paths: ChangedPaths::Known(Vec::new()),
            against_paths: ChangedPaths::Known(Vec::new()),
            readable_paths: Vec::new(),
            paths_unknown: false,
            tool_item_id: None,
            status,
        }
    }

    #[test]
    fn turn_ordinals_stay_monotonic_after_removal() {
        let state = new_state();
        let first = next_turn_ordinal(&state, "conv-1");
        let second = next_turn_ordinal(&state, "conv-1");
        let other = next_turn_ordinal(&state, "conv-2");
        upsert_turn(&state, &turn_record("turn-1", "conv-1", first));
        upsert_turn(&state, &turn_record("turn-2", "conv-1", second));
        remove_turn(&state, "turn-1");
        remove_turn(&state, "turn-2");
        let third = next_turn_ordinal(&state, "conv-1");
        assert_eq!((first, second, third, other), (1, 2, 3, 1));
        assert!(lock_state(&state).snapshot.turns.is_empty());
    }

    #[test]
    fn remove_turn_keeps_other_live_turns() {
        let state = new_state();
        upsert_turn(&state, &turn_record("turn-1", "conv-1", 1));
        upsert_turn(&state, &turn_record("turn-2", "conv-2", 1));
        remove_turn(&state, "turn-1");
        let snapshot = lock_state(&state).snapshot.clone();
        assert_eq!(snapshot.turns.len(), 1);
        assert_eq!(snapshot.turns[0].id, "turn-2");
    }

    #[test]
    fn approvals_store_only_pending_records() {
        let state = new_state();
        upsert_approval(&state, &approval_record("req-1", ApprovalStatus::Pending));
        upsert_approval(&state, &approval_record("req-2", ApprovalStatus::Cancelled));
        assert_eq!(lock_state(&state).snapshot.approvals.len(), 1);
        upsert_approval(&state, &approval_record("req-1", ApprovalStatus::Resolved));
        assert!(lock_state(&state).snapshot.approvals.is_empty());
    }

    #[test]
    fn remove_approval_returns_matching_record_once() {
        let state = new_state();
        upsert_approval(&state, &approval_record("req-1", ApprovalStatus::Pending));
        let removed = remove_approval(&state, "req-1");
        assert_eq!(
            removed.map(|record| record.request_id),
            Some("req-1".to_string())
        );
        assert!(remove_approval(&state, "req-1").is_none());
        assert!(lock_state(&state).snapshot.approvals.is_empty());
    }
}
