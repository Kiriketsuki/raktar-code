use rusqlite::{Transaction, TransactionBehavior, params};

use crate::Store;
use crate::actions;
use crate::command_records;
use crate::error::{ErrorKind, StoreError};
use crate::events;
use crate::read_models::{self, PROJECTION_STATE_ROW_ID};
use crate::types::{
    CommandRecord, CommandStatus, CommitRequest, CommitResult, StoredEdit, StoredEvent, TargetKind,
};

impl Store {
    /// Commit events, read model changes and the command record in one transaction.
    pub fn commit(&mut self, request: CommitRequest) -> Result<CommitResult, StoreError> {
        self.commit_with_stored_edits(request, &[])
    }

    /// Commit a command and apply the stored edits allowed by spec 03 B45.
    pub fn commit_with_stored_edits(
        &mut self,
        request: CommitRequest,
        edits: &[StoredEdit],
    ) -> Result<CommitResult, StoreError> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(StoreError::from_rusqlite)?;
        if let Some(existing) =
            command_records::load_command_record(&transaction, &request.command_id)?
        {
            return repeat_or_conflict(transaction, existing, &request);
        }
        let stored_events = events::insert_events(&transaction, &request)?;
        let outcome_sequence = resolve_outcome_sequence(&transaction, &request, &stored_events)?;
        command_records::insert_command_record(&transaction, &request, outcome_sequence)?;
        read_models::apply_read_model_changes(&transaction, &request.read_model_changes)?;
        let queued_actions = actions::insert_actions(&transaction, &request.queued_actions)?;
        advance_projection_position(&transaction, request.target_kind, &stored_events)?;
        crate::edits::apply_stored_edits(&transaction, edits)?;
        let command_record = command_records::build_command_record(&request, outcome_sequence);
        #[cfg(any(test, feature = "test-support"))]
        crate::test_support::take_commit_sqlite_fault(&mut self.next_commit_sqlite_code)?;
        transaction.commit().map_err(StoreError::from_rusqlite)?;
        let events = events_for_reply(request.target_kind, stored_events);
        Ok(CommitResult {
            command_record,
            outcome_sequence,
            events,
            repeat: false,
            queued_actions,
        })
    }
}

fn repeat_or_conflict(
    transaction: Transaction<'_>,
    existing: CommandRecord,
    request: &CommitRequest,
) -> Result<CommitResult, StoreError> {
    let another_accepted_name =
        existing.status == CommandStatus::Accepted && existing.command_name != request.command_name;
    if existing.target_kind != request.target_kind
        || existing.target != request.target
        || another_accepted_name
    {
        let error = StoreError::new(ErrorKind::Conflict, "command id belongs to another target");
        transaction.rollback().map_err(StoreError::from_rusqlite)?;
        return Err(error);
    }
    let events = if request.target_kind == TargetKind::Thread {
        events::load_events_by_command(&transaction, &request.command_id)?
    } else {
        Vec::new()
    };
    let outcome_sequence = existing.outcome_sequence;
    transaction.rollback().map_err(StoreError::from_rusqlite)?;
    Ok(CommitResult {
        command_record: existing,
        outcome_sequence,
        events,
        repeat: true,
        queued_actions: Vec::new(),
    })
}

fn resolve_outcome_sequence(
    transaction: &Transaction<'_>,
    request: &CommitRequest,
    stored_events: &[StoredEvent],
) -> Result<i64, StoreError> {
    match stored_events.last() {
        Some(last) => Ok(last.seq),
        None => events::latest_stream_sequence_on(transaction, &request.target_stream),
    }
}

fn advance_projection_position(
    transaction: &Transaction<'_>,
    target_kind: TargetKind,
    stored_events: &[StoredEvent],
) -> Result<(), StoreError> {
    if target_kind == TargetKind::Thread
        && let Some(last) = stored_events.last()
    {
        transaction
            .execute(
                "UPDATE projection_state SET position = MAX(position, ?1) WHERE id = ?2",
                params![last.seq, PROJECTION_STATE_ROW_ID],
            )
            .map_err(StoreError::from_rusqlite)?;
    }
    Ok(())
}

fn events_for_reply(target_kind: TargetKind, stored_events: Vec<StoredEvent>) -> Vec<StoredEvent> {
    if target_kind == TargetKind::Thread {
        stored_events
    } else {
        Vec::new()
    }
}
