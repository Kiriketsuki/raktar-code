use rusqlite::{OptionalExtension, Transaction, params};

use crate::Store;
use crate::error::StoreError;
use crate::read_models;
use crate::types::{ReadModelChange, StoredEdit};

impl Store {
    /// Replace the stored reply text of one command record.
    pub fn update_command_reply_text(
        &mut self,
        command_id: &str,
        reply_text: &str,
    ) -> Result<(), StoreError> {
        let changed = self
            .connection
            .execute(
                "UPDATE command_records SET reply_text = ?1 WHERE command_id = ?2",
                params![reply_text, command_id],
            )
            .map_err(StoreError::from_rusqlite)?;
        if changed == 0 {
            return Err(StoreError::new(
                crate::error::ErrorKind::CorruptRow,
                "command record was not found",
            ));
        }
        Ok(())
    }

    /// True when one named data migration ran already.
    pub fn data_migration_done(&self, name: &str) -> Result<bool, StoreError> {
        let found = self
            .connection
            .query_row(
                "SELECT 1 FROM data_migrations WHERE name = ?1",
                params![name],
                |_| Ok(()),
            )
            .optional()
            .map_err(StoreError::from_rusqlite)?;
        Ok(found.is_some())
    }

    /// Set or clear one named data migration marker.
    pub fn set_data_migration_done(&mut self, name: &str, done: bool) -> Result<(), StoreError> {
        if done {
            self.connection
                .execute(
                    "INSERT OR IGNORE INTO data_migrations (name) VALUES (?1)",
                    params![name],
                )
                .map_err(StoreError::from_rusqlite)?;
        } else {
            self.connection
                .execute("DELETE FROM data_migrations WHERE name = ?1", params![name])
                .map_err(StoreError::from_rusqlite)?;
        }
        Ok(())
    }

    /// Finish a pending free-space scrub and clear its marker.
    pub fn finish_pending_scrub(&mut self, marker: &str) -> Result<bool, StoreError> {
        if !self.data_migration_done(marker)? {
            return Ok(false);
        }
        self.scrub_free_space()?;
        self.set_data_migration_done(marker, false)?;
        Ok(true)
    }

    /// Apply one completed data migration and its completion marker.
    pub fn apply_data_migration(
        &mut self,
        marker: &str,
        edits: &[StoredEdit],
        read_model_changes: &[ReadModelChange],
    ) -> Result<(), StoreError> {
        let transaction = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(StoreError::from_rusqlite)?;
        apply_stored_edits(&transaction, edits)?;
        read_models::apply_read_model_changes(&transaction, read_model_changes)?;
        transaction
            .execute(
                "INSERT OR IGNORE INTO data_migrations (name) VALUES (?1)",
                params![marker],
            )
            .map_err(StoreError::from_rusqlite)?;
        transaction.commit().map_err(StoreError::from_rusqlite)?;
        Ok(())
    }

    /// Overwrite database free space and truncate the write-ahead journal.
    pub fn scrub_free_space(&self) -> Result<(), StoreError> {
        self.connection
            .execute_batch("PRAGMA secure_delete = ON; VACUUM;")
            .map_err(StoreError::from_rusqlite)?;
        self.checkpoint_for_shutdown()
    }

    /// Copy the write-ahead journal into the database and remove its tail.
    pub fn checkpoint_for_shutdown(&self) -> Result<(), StoreError> {
        self.connection
            .execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
            .map_err(StoreError::from_rusqlite)
    }
}

pub(crate) fn apply_stored_edits(
    transaction: &Transaction<'_>,
    edits: &[StoredEdit],
) -> Result<(), StoreError> {
    if edits.is_empty() {
        return Ok(());
    }
    let mut event_update = transaction
        .prepare("UPDATE events SET payload = ?1 WHERE seq = ?2")
        .map_err(StoreError::from_rusqlite)?;
    let mut reply_update = transaction
        .prepare("UPDATE command_records SET reply_text = ?1 WHERE command_id = ?2")
        .map_err(StoreError::from_rusqlite)?;
    for edit in edits {
        match edit {
            StoredEdit::EventPayload { seq, payload } => {
                event_update
                    .execute(params![payload, seq])
                    .map_err(StoreError::from_rusqlite)?;
            }
            StoredEdit::CommandReply {
                command_id,
                reply_text,
            } => {
                reply_update
                    .execute(params![reply_text, command_id])
                    .map_err(StoreError::from_rusqlite)?;
            }
        }
    }
    Ok(())
}
