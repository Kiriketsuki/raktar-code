use rusqlite::{OptionalExtension, Transaction, params};

use crate::Store;
use crate::error::{StoreError, corrupt};
use crate::types::{ReadModelChange, ReadModelRow};

pub(crate) const PROJECTION_STATE_ROW_ID: i64 = 1;

impl Store {
    /// Read all read model rows of one kind in ascending key order.
    pub fn read_model_rows(&self, kind: &str) -> Result<Vec<ReadModelRow>, StoreError> {
        let mut statement = self
            .connection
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

    /// Read one read model record text.
    pub fn read_model_row(&self, kind: &str, key: &str) -> Result<Option<String>, StoreError> {
        self.connection
            .query_row(
                "SELECT record_text FROM read_models WHERE kind = ?1 AND \"key\" = ?2",
                params![kind, key],
                |row| row.get(0),
            )
            .optional()
            .map_err(StoreError::from_rusqlite)
    }

    /// Stored projection position. Only thread commits advance it.
    pub fn projection_position(&self) -> Result<i64, StoreError> {
        let position = self
            .connection
            .query_row(
                "SELECT position FROM projection_state WHERE id = ?1",
                params![PROJECTION_STATE_ROW_ID],
                |row| row.get::<_, i64>(0),
            )
            .optional()
            .map_err(StoreError::from_rusqlite)?;
        position.ok_or_else(|| corrupt("projection position row is missing"))
    }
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
