use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};

use crate::Store;
use crate::error::{StoreError, corrupt};
use crate::events::latest_sequence_on;
use crate::types::{
    ReadModelChange, ReadModelRow, ReadModelRowSnapshot, ReadModelRowsSnapshot,
    ReadModelThreadRowsSnapshot, ReadModelThreadSnapshot, ThreadPlace,
};

pub(crate) const PROJECTION_STATE_ROW_ID: i64 = 1;
const ROW_COLUMNS: &str = "kind, \"key\", record_text, thread_id, place";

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

    /// Read one kind of one thread, newest place first, below a place and with a limit.
    pub fn read_model_thread_rows_snapshot(
        &self,
        kind: &str,
        thread_id: &str,
        below_place: Option<i64>,
        limit: u32,
    ) -> Result<ReadModelThreadRowsSnapshot, StoreError> {
        let transaction = self
            .connection
            .unchecked_transaction()
            .map_err(StoreError::from_rusqlite)?;
        let position = projection_position_on(&transaction)?;
        let rows = read_thread_rows_on(&transaction, kind, thread_id, below_place, limit)?;
        transaction.commit().map_err(StoreError::from_rusqlite)?;
        Ok(ReadModelThreadRowsSnapshot { rows, position })
    }

    /// Read one kind of one thread in a half-open place range, newest place first.
    pub fn read_model_thread_rows_in_range_snapshot(
        &self,
        kind: &str,
        thread_id: &str,
        at_least_place: i64,
        below_place: i64,
        limit: u32,
    ) -> Result<ReadModelThreadRowsSnapshot, StoreError> {
        let transaction = self
            .connection
            .unchecked_transaction()
            .map_err(StoreError::from_rusqlite)?;
        let position = projection_position_on(&transaction)?;
        let rows = read_thread_rows_in_range_on(
            &transaction,
            kind,
            thread_id,
            at_least_place,
            below_place,
            limit,
        )?;
        transaction.commit().map_err(StoreError::from_rusqlite)?;
        Ok(ReadModelThreadRowsSnapshot { rows, position })
    }

    /// Read one row, its thread part rows and the projection position in one transaction.
    pub fn read_model_thread_snapshot(
        &self,
        kind: &str,
        key: &str,
        thread_id: &str,
        part_kinds: &[(&str, Option<u32>)],
    ) -> Result<ReadModelThreadSnapshot, StoreError> {
        let transaction = self
            .connection
            .unchecked_transaction()
            .map_err(StoreError::from_rusqlite)?;
        let position = projection_position_on(&transaction)?;
        let row = read_model_row_on(&transaction, kind, key)?;
        let mut parts = Vec::new();
        for (part_kind, limit) in part_kinds {
            parts.extend(read_thread_part_rows_on(
                &transaction,
                part_kind,
                thread_id,
                *limit,
            )?);
        }
        transaction.commit().map_err(StoreError::from_rusqlite)?;
        Ok(ReadModelThreadSnapshot {
            row,
            parts,
            position,
        })
    }

    /// Read one read model record text.
    pub fn read_model_row(&self, kind: &str, key: &str) -> Result<Option<String>, StoreError> {
        read_model_row_text_on(&self.connection, kind, key)
    }

    /// Highest read model place in each run group of one kind.
    pub fn read_max_places_by_thread(
        &self,
        kind: &str,
        stride: i64,
    ) -> Result<Vec<ThreadPlace>, StoreError> {
        read_max_places_by_thread_on(&self.connection, kind, stride)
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
        let row = read_model_row_on(&transaction, kind, key)?;
        transaction.commit().map_err(StoreError::from_rusqlite)?;
        Ok(ReadModelRowSnapshot { row, position })
    }
}

fn read_model_rows_on(
    connection: &Connection,
    kind: &str,
) -> Result<Vec<ReadModelRow>, StoreError> {
    let sql = format!("SELECT {ROW_COLUMNS} FROM read_models WHERE kind = ?1 ORDER BY \"key\" ASC");
    let mut statement = connection
        .prepare(&sql)
        .map_err(StoreError::from_rusqlite)?;
    let rows = statement
        .query_map(params![kind], map_read_model_row)
        .map_err(StoreError::from_rusqlite)?;
    let mut result = Vec::new();
    for row in rows {
        result.push(row.map_err(StoreError::from_rusqlite)?);
    }
    Ok(result)
}

fn read_max_places_by_thread_on(
    connection: &Connection,
    kind: &str,
    stride: i64,
) -> Result<Vec<ThreadPlace>, StoreError> {
    let mut statement = connection
        .prepare(
            "SELECT thread_id, MAX(place) FROM read_models WHERE kind = ?1 AND thread_id IS NOT NULL AND place IS NOT NULL GROUP BY thread_id, place / ?2 ORDER BY thread_id ASC, MAX(place) ASC",
        )
        .map_err(StoreError::from_rusqlite)?;
    let rows = statement
        .query_map(params![kind, stride], map_thread_place_row)
        .map_err(StoreError::from_rusqlite)?;
    let mut places = Vec::new();
    for row in rows {
        places.push(row.map_err(StoreError::from_rusqlite)?);
    }
    Ok(places)
}

fn map_thread_place_row(row: &Row<'_>) -> rusqlite::Result<ThreadPlace> {
    let thread_id: String = row.get(0)?;
    let stored_place: i64 = row.get(1)?;
    let place = u64::try_from(stored_place)
        .map_err(|_| rusqlite::Error::IntegralValueOutOfRange(1, stored_place))?;
    Ok(ThreadPlace { thread_id, place })
}

fn read_thread_rows_on(
    connection: &Connection,
    kind: &str,
    thread_id: &str,
    below_place: Option<i64>,
    limit: u32,
) -> Result<Vec<ReadModelRow>, StoreError> {
    let limit = i64::from(limit);
    let mut result = Vec::new();
    if let Some(place) = below_place {
        let sql = format!(
            "SELECT {ROW_COLUMNS} FROM read_models WHERE kind = ?1 AND thread_id = ?2 AND place < ?3 ORDER BY place DESC LIMIT ?4"
        );
        let mut statement = connection
            .prepare(&sql)
            .map_err(StoreError::from_rusqlite)?;
        let rows = statement
            .query_map(params![kind, thread_id, place, limit], map_read_model_row)
            .map_err(StoreError::from_rusqlite)?;
        for row in rows {
            result.push(row.map_err(StoreError::from_rusqlite)?);
        }
        return Ok(result);
    }
    let sql = format!(
        "SELECT {ROW_COLUMNS} FROM read_models WHERE kind = ?1 AND thread_id = ?2 ORDER BY place DESC LIMIT ?3"
    );
    let mut statement = connection
        .prepare(&sql)
        .map_err(StoreError::from_rusqlite)?;
    let rows = statement
        .query_map(params![kind, thread_id, limit], map_read_model_row)
        .map_err(StoreError::from_rusqlite)?;
    for row in rows {
        result.push(row.map_err(StoreError::from_rusqlite)?);
    }
    Ok(result)
}

fn read_thread_rows_in_range_on(
    connection: &Connection,
    kind: &str,
    thread_id: &str,
    at_least_place: i64,
    below_place: i64,
    limit: u32,
) -> Result<Vec<ReadModelRow>, StoreError> {
    let sql = format!(
        "SELECT {ROW_COLUMNS} FROM read_models WHERE kind = ?1 AND thread_id = ?2 AND place >= ?3 AND place < ?4 ORDER BY place DESC LIMIT ?5"
    );
    let limit = i64::from(limit);
    query_thread_part_rows(
        connection,
        &sql,
        params![kind, thread_id, at_least_place, below_place, limit],
    )
}

fn read_thread_part_rows_on(
    connection: &Connection,
    kind: &str,
    thread_id: &str,
    limit: Option<u32>,
) -> Result<Vec<ReadModelRow>, StoreError> {
    if let Some(limit) = limit {
        let sql = format!(
            "SELECT {ROW_COLUMNS} FROM read_models WHERE kind = ?1 AND thread_id = ?2 ORDER BY place DESC LIMIT ?3"
        );
        let limit = i64::from(limit);
        return query_thread_part_rows(connection, &sql, params![kind, thread_id, limit]);
    }
    let sql = format!(
        "SELECT {ROW_COLUMNS} FROM read_models WHERE kind = ?1 AND thread_id = ?2 ORDER BY place DESC"
    );
    query_thread_part_rows(connection, &sql, params![kind, thread_id])
}

fn query_thread_part_rows<P: rusqlite::Params>(
    connection: &Connection,
    sql: &str,
    parameters: P,
) -> Result<Vec<ReadModelRow>, StoreError> {
    let mut statement = connection.prepare(sql).map_err(StoreError::from_rusqlite)?;
    let rows = statement
        .query_map(parameters, map_read_model_row)
        .map_err(StoreError::from_rusqlite)?;
    let mut result = Vec::new();
    for row in rows {
        result.push(row.map_err(StoreError::from_rusqlite)?);
    }
    Ok(result)
}

fn map_read_model_row(row: &Row<'_>) -> rusqlite::Result<ReadModelRow> {
    Ok(ReadModelRow {
        kind: row.get(0)?,
        key: row.get(1)?,
        record_text: row.get(2)?,
        thread_id: row.get(3)?,
        place: row.get(4)?,
    })
}

fn read_model_row_on(
    connection: &Connection,
    kind: &str,
    key: &str,
) -> Result<Option<ReadModelRow>, StoreError> {
    let sql = format!("SELECT {ROW_COLUMNS} FROM read_models WHERE kind = ?1 AND \"key\" = ?2");
    connection
        .query_row(&sql, params![kind, key], map_read_model_row)
        .optional()
        .map_err(StoreError::from_rusqlite)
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
            "INSERT INTO read_models (kind, \"key\", record_text, thread_id, place) VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT(kind, \"key\") DO UPDATE SET record_text = excluded.record_text, thread_id = excluded.thread_id, place = excluded.place",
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
                thread_id,
                place,
            } => {
                put_row
                    .execute(params![kind, key, record_text, thread_id, place])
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
