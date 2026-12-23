use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};

use crate::Store;
use crate::error::{StoreError, corrupt};
use crate::types::{CommandRecord, CommandStatus, CommitRequest, TargetKind};

pub(crate) const COMMAND_RECORD_COLUMNS: &str = "command_id, target_kind, target, command_name, accepted_at, status, outcome_sequence, error, reply_text";

impl Store {
    /// Read one stored command record.
    pub fn command_record(&self, command_id: &str) -> Result<Option<CommandRecord>, StoreError> {
        load_command_record(&self.connection, command_id)
    }

    /// Read every stored command record in command id order.
    pub fn command_records(&self) -> Result<Vec<CommandRecord>, StoreError> {
        let sql = format!(
            "SELECT {COMMAND_RECORD_COLUMNS} FROM command_records ORDER BY command_id ASC"
        );
        let mut statement = self
            .connection
            .prepare(&sql)
            .map_err(StoreError::from_rusqlite)?;
        let rows = statement
            .query_map([], map_raw_command_record)
            .map_err(StoreError::from_rusqlite)?;
        let mut records = Vec::new();
        for row in rows {
            let raw = row.map_err(StoreError::from_rusqlite)?;
            records.push(parse_command_record(raw)?);
        }
        Ok(records)
    }
}

struct RawCommandRecord {
    command_id: String,
    target_kind: String,
    target: String,
    command_name: String,
    accepted_at: i64,
    status: String,
    outcome_sequence: i64,
    error: Option<String>,
    reply_text: Option<String>,
}

fn map_raw_command_record(row: &Row<'_>) -> rusqlite::Result<RawCommandRecord> {
    Ok(RawCommandRecord {
        command_id: row.get(0)?,
        target_kind: row.get(1)?,
        target: row.get(2)?,
        command_name: row.get(3)?,
        accepted_at: row.get(4)?,
        status: row.get(5)?,
        outcome_sequence: row.get(6)?,
        error: row.get(7)?,
        reply_text: row.get(8)?,
    })
}

fn parse_command_record(raw: RawCommandRecord) -> Result<CommandRecord, StoreError> {
    let target_kind = TargetKind::parse(&raw.target_kind)
        .ok_or_else(|| corrupt("stored target kind is unknown"))?;
    let status =
        CommandStatus::parse(&raw.status).ok_or_else(|| corrupt("stored status is unknown"))?;
    Ok(CommandRecord {
        command_id: raw.command_id,
        target_kind,
        target: raw.target,
        command_name: raw.command_name,
        accepted_at: raw.accepted_at,
        status,
        outcome_sequence: raw.outcome_sequence,
        error: raw.error,
        reply_text: raw.reply_text,
    })
}

pub(crate) fn load_command_record(
    connection: &Connection,
    command_id: &str,
) -> Result<Option<CommandRecord>, StoreError> {
    let sql = format!("SELECT {COMMAND_RECORD_COLUMNS} FROM command_records WHERE command_id = ?1");
    let raw = connection
        .query_row(&sql, params![command_id], map_raw_command_record)
        .optional()
        .map_err(StoreError::from_rusqlite)?;
    match raw {
        Some(raw) => Ok(Some(parse_command_record(raw)?)),
        None => Ok(None),
    }
}

pub(crate) fn insert_command_record(
    transaction: &Transaction<'_>,
    request: &CommitRequest,
    outcome_sequence: i64,
) -> Result<(), StoreError> {
    transaction
        .execute(
            "INSERT INTO command_records (command_id, target_kind, target, command_name, accepted_at, status, outcome_sequence, error, reply_text) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                &request.command_id,
                request.target_kind.as_str(),
                &request.target,
                &request.command_name,
                request.accepted_at,
                request.status.as_str(),
                outcome_sequence,
                &request.error,
                &request.reply_text,
            ],
        )
        .map_err(StoreError::from_rusqlite)?;
    Ok(())
}

pub(crate) fn build_command_record(
    request: &CommitRequest,
    outcome_sequence: i64,
) -> CommandRecord {
    CommandRecord {
        command_id: request.command_id.clone(),
        target_kind: request.target_kind,
        target: request.target.clone(),
        command_name: request.command_name.clone(),
        accepted_at: request.accepted_at,
        status: request.status,
        outcome_sequence,
        error: request.error.clone(),
        reply_text: request.reply_text.clone(),
    }
}
