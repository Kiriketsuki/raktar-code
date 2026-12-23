use rusqlite::{Connection, OptionalExtension, Transaction, params};

use crate::Store;
use crate::error::{StoreError, corrupt};
use crate::events::latest_sequence_on;
use crate::types::{ReadModelChange, ReadModelRow, ReadModelRowSnapshot, ReadModelRowsSnapshot};

pub(crate) const PROJECTION_STATE_ROW_ID: i64 = 1;

impl Store {
    /// Read all read model rows of one kind in ascending key order.
    pub fn read_model_rows(&self, kind: &str) -> Result<Vec<ReadModelRow>, StoreError> {
        read_model_rows_on(&self.connection, kind)
    }

    /// Read rows of the given kinds and the latest event sequence in one transaction.
    pub fn read_model_rows_snapshot(
        &self,
        kinds: &[&str],
    ) -> Result<ReadModelRowsSnapshot, StoreError> {
        let transaction = self
            .connection
            .unchecked_transaction()
            .map_err(StoreError::from_rusqlite)?;
        let latest_sequence = latest_sequence_on(&transaction)?;
        let mut rows = Vec::new();
        for kind in kinds {
            rows.extend(read_model_rows_on(&transaction, kind)?);
        }
        transaction.commit().map_err(StoreError::from_rusqlite)?;
        Ok(ReadModelRowsSnapshot {
            rows,
            latest_sequence,
        })
    }

    /// Read one read model record text.
    pub fn read_model_row(&self, kind: &str, key: &str) -> Result<Option<String>, StoreError> {
        read_model_row_text_on(&self.connection, kind, key)
    }

    /// Stored projection position. Only thread commits advance it.
    pub fn projection_position(&self) -> Result<i64, StoreError> {
        projection_position_on(&self.connection)
    }

    /// Read one row by kind and key with the projection position in one transaction.
    pub fn read_model_row_snapshot(
        &self,
        kind: &str,
        key: &str,
    ) -> Result<ReadModelRowSnapshot, StoreError> {
        let transaction = self
            .connection
            .unchecked_transaction()
            .map_err(StoreError::from_rusqlite)?;
        let position = projection_position_on(&transaction)?;
        let row =
            read_model_row_text_on(&transaction, kind, key)?.map(|record_text| ReadModelRow {
                kind: kind.to_string(),
                key: key.to_string(),
                record_text,
            });
        transaction.commit().map_err(StoreError::from_rusqlite)?;
        Ok(ReadModelRowSnapshot { row, position })
    }
}

fn read_model_rows_on(
    connection: &Connection,
    kind: &str,
) -> Result<Vec<ReadModelRow>, StoreError> {
    let mut statement = connection
        .prepare(
            "SELECT kind, \"key\", record_text FROM read_models WHERE kind = ?1 ORDER BY \"key\" ASC",
        )
        .map_err(StoreError::from_rusqlite)?;
    let rows = statement
        .query_map(params![kind], |row| {
            Ok(ReadModelRow {
                kind: row.get(0)?,
                key: row.get(1)?,
                record_text: row.get(2)?,
            })
        })
        .map_err(StoreError::from_rusqlite)?;
    let mut result = Vec::new();
    for row in rows {
        result.push(row.map_err(StoreError::from_rusqlite)?);
    }
    Ok(result)
}

fn read_model_row_text_on(
    connection: &rusqlite::Connection,
    kind: &str,
    key: &str,
) -> Result<Option<String>, StoreError> {
    connection
        .query_row(
            "SELECT record_text FROM read_models WHERE kind = ?1 AND \"key\" = ?2",
            params![kind, key],
            |row| row.get(0),
        )
        .optional()
        .map_err(StoreError::from_rusqlite)
}

fn projection_position_on(connection: &rusqlite::Connection) -> Result<i64, StoreError> {
    let position = connection
        .query_row(
            "SELECT position FROM projection_state WHERE id = ?1",
            params![PROJECTION_STATE_ROW_ID],
            |row| row.get::<_, i64>(0),
        )
        .optional()
        .map_err(StoreError::from_rusqlite)?;
    position.ok_or_else(|| corrupt("projection position row is missing"))
}

pub(crate) fn apply_read_model_changes(
    transaction: &Transaction<'_>,
    changes: &[ReadModelChange],
) -> Result<(), StoreError> {
    let mut put_row = transaction
        .prepare(
            "INSERT INTO read_models (kind, \"key\", record_text) VALUES (?1, ?2, ?3) ON CONFLICT(kind, \"key\") DO UPDATE SET record_text = excluded.record_text",
        )
        .map_err(StoreError::from_rusqlite)?;
    let mut delete_row = transaction
        .prepare("DELETE FROM read_models WHERE kind = ?1 AND \"key\" = ?2")
        .map_err(StoreError::from_rusqlite)?;
    for change in changes {
        match change {
            ReadModelChange::Put {
                kind,
                key,
                record_text,
            } => {
                put_row
                    .execute(params![kind, key, record_text])
                    .map_err(StoreError::from_rusqlite)?;
            }
            ReadModelChange::Delete { kind, key } => {
                delete_row
                    .execute(params![kind, key])
                    .map_err(StoreError::from_rusqlite)?;
            }
        }
    }
    Ok(())
}
