#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )
)]

//! Durable state store for one environment. The store holds the event log,
//! read model rows and repeat-safe command records. It stores text and holds
//! no domain rule. Timestamps are caller filled integers.

mod actions;
mod error;
mod migrations;
mod types;

use std::path::Path;

use rusqlite::types::Value;
use rusqlite::{
    Connection, OptionalExtension, Row, Transaction, TransactionBehavior, params, params_from_iter,
};

pub use actions::{ActionRecord, ActionStatus};
pub use error::{ErrorKind, StoreError};
pub use types::{
    CommandRecord, CommandStatus, CommitRequest, CommitResult, EventFilter, NewEvent,
    ReadModelChange, ReadModelRow, StoreOptions, StoredEvent, TargetKind,
};

use migrations::Migration;

const EVENT_COLUMNS: &str = "seq, event_id, command_id, stream, stream_position, \"type\", occurred_at, run_id, turn_step_id, payload, schema_version";
const COMMAND_RECORD_COLUMNS: &str = "command_id, target_kind, target, command_name, accepted_at, status, outcome_sequence, error, reply_text";
const PROJECTION_STATE_ROW_ID: i64 = 1;

/// One open connection to the state database.
#[derive(Debug)]
pub struct Store {
    connection: Connection,
    schema_version: i64,
}

impl Store {
    /// Open the database file and run the known migrations.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, StoreError> {
        Self::open_with_options(path, StoreOptions::default())
    }

    /// Open the database file with explicit options.
    pub fn open_with_options(
        path: impl AsRef<Path>,
        options: StoreOptions,
    ) -> Result<Self, StoreError> {
        Self::open_with_migrations(path.as_ref(), options, migrations::MIGRATIONS)
    }

    /// Open the database file and signal when pending migrations start.
    pub fn open_with_migration_start<F>(
        path: impl AsRef<Path>,
        on_migration_start: F,
    ) -> Result<Self, StoreError>
    where
        F: FnOnce(),
    {
        Self::open_with_migrations_and_start(
            path.as_ref(),
            StoreOptions::default(),
            migrations::MIGRATIONS,
            on_migration_start,
        )
    }

    fn open_with_migrations(
        path: &Path,
        options: StoreOptions,
        migrations: &[Migration],
    ) -> Result<Self, StoreError> {
        Self::open_with_migrations_and_start(path, options, migrations, || {})
    }

    fn open_with_migrations_and_start<F>(
        path: &Path,
        options: StoreOptions,
        migrations: &[Migration],
        on_migration_start: F,
    ) -> Result<Self, StoreError>
    where
        F: FnOnce(),
    {
        let mut connection = Connection::open(path).map_err(StoreError::from_rusqlite)?;
        configure(&connection, &options)?;
        let schema_version =
            migrations::run_with_start(&mut connection, migrations, on_migration_start)?;
        Ok(Self {
            connection,
            schema_version,
        })
    }

    /// Highest known migration version applied to the database.
    pub fn schema_version(&self) -> i64 {
        self.schema_version
    }

    /// Commit events, read model changes and the command record in one transaction.
    pub fn commit(&mut self, request: CommitRequest) -> Result<CommitResult, StoreError> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(StoreError::from_rusqlite)?;
        if let Some(existing) = load_command_record(&transaction, &request.command_id)? {
            return repeat_or_conflict(transaction, existing, &request);
        }
        let stored_events = insert_events(&transaction, &request)?;
        let outcome_sequence = resolve_outcome_sequence(&transaction, &request, &stored_events)?;
        insert_command_record(&transaction, &request, outcome_sequence)?;
        apply_read_model_changes(&transaction, &request.read_model_changes)?;
        let queued_actions = actions::insert_actions(&transaction, &request.queued_actions)?;
        advance_projection_position(&transaction, request.target_kind, &stored_events)?;
        let command_record = build_command_record(&request, outcome_sequence);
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
    /// Read one stored command record.
    pub fn command_record(&self, command_id: &str) -> Result<Option<CommandRecord>, StoreError> {
        load_command_record(&self.connection, command_id)
    }
    /// Read events in ascending sequence order.
    pub fn read_events(&self, filter: &EventFilter) -> Result<Vec<StoredEvent>, StoreError> {
        let mut sql = format!("SELECT {EVENT_COLUMNS} FROM events WHERE seq > ?");
        let mut values = vec![Value::Integer(filter.start)];
        if let Some(end) = filter.end {
            sql.push_str(" AND seq <= ?");
            values.push(Value::Integer(end));
        }
        if let Some(stream) = &filter.stream {
            sql.push_str(" AND stream = ?");
            values.push(Value::Text(stream.clone()));
        }
        if let Some(event_type) = &filter.event_type {
            sql.push_str(" AND \"type\" = ?");
            values.push(Value::Text(event_type.clone()));
        }
        if let Some(command_id) = &filter.command_id {
            sql.push_str(" AND command_id = ?");
            values.push(Value::Text(command_id.clone()));
        }
        sql.push_str(" ORDER BY seq ASC");
        if let Some(limit) = filter.limit {
            sql.push_str(" LIMIT ?");
            values.push(Value::Integer(i64::from(limit)));
        }
        let mut statement = self
            .connection
            .prepare(&sql)
            .map_err(StoreError::from_rusqlite)?;
        let rows = statement
            .query_map(params_from_iter(values.iter()), map_event_row)
            .map_err(StoreError::from_rusqlite)?;
        let mut events = Vec::new();
        for row in rows {
            events.push(row.map_err(StoreError::from_rusqlite)?);
        }
        Ok(events)
    }
    /// Latest event sequence for the environment. Zero on an empty log.
    pub fn latest_sequence(&self) -> Result<i64, StoreError> {
        self.connection
            .query_row("SELECT COALESCE(MAX(seq), 0) FROM events", [], |row| {
                row.get(0)
            })
            .map_err(StoreError::from_rusqlite)
    }
    /// Latest event sequence for one event stream. Zero when the stream has no event.
    pub fn latest_stream_sequence(&self, stream: &str) -> Result<i64, StoreError> {
        latest_stream_sequence_on(&self.connection, stream)
    }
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

    /// Read one stored follow-up action.
    pub fn action(&self, action_id: &str) -> Result<Option<ActionRecord>, StoreError> {
        actions::load_action(&self.connection, action_id)
    }

    /// Read all stored follow-up actions in creation order.
    pub fn actions(&self) -> Result<Vec<ActionRecord>, StoreError> {
        actions::load_actions(&self.connection, None)
    }

    /// Read stored follow-up actions of one thread in creation order.
    pub fn actions_for_thread(&self, thread_id: &str) -> Result<Vec<ActionRecord>, StoreError> {
        actions::load_actions(&self.connection, Some(thread_id))
    }

    /// Write all mutable fields of one follow-up action row.
    pub fn save_action(&mut self, action: &ActionRecord) -> Result<(), StoreError> {
        actions::update_action(&self.connection, action)
    }
}

fn repeat_or_conflict(
    transaction: Transaction<'_>,
    existing: CommandRecord,
    request: &CommitRequest,
) -> Result<CommitResult, StoreError> {
    if existing.target_kind != request.target_kind || existing.target != request.target {
        let error = StoreError::new(ErrorKind::Conflict, "command id belongs to another target");
        transaction.rollback().map_err(StoreError::from_rusqlite)?;
        return Err(error);
    }
    let events = if request.target_kind == TargetKind::Thread {
        load_events_by_command(&transaction, &request.command_id)?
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

fn insert_events(
    transaction: &Transaction<'_>,
    request: &CommitRequest,
) -> Result<Vec<StoredEvent>, StoreError> {
    let mut stored_events = Vec::with_capacity(request.events.len());
    let mut insert_event = transaction
        .prepare(
            "INSERT INTO events (event_id, command_id, stream, stream_position, \"type\", occurred_at, run_id, turn_step_id, payload, schema_version) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        )
        .map_err(StoreError::from_rusqlite)?;
    for new_event in &request.events {
        insert_event
            .execute(params![
                &new_event.event_id,
                &request.command_id,
                &new_event.stream,
                new_event.stream_position,
                &new_event.event_type,
                new_event.occurred_at,
                &new_event.run_id,
                &new_event.turn_step_id,
                &new_event.payload,
                new_event.schema_version,
            ])
            .map_err(StoreError::from_rusqlite)?;
        stored_events.push(StoredEvent {
            seq: transaction.last_insert_rowid(),
            event_id: new_event.event_id.clone(),
            command_id: Some(request.command_id.clone()),
            stream: new_event.stream.clone(),
            stream_position: new_event.stream_position,
            event_type: new_event.event_type.clone(),
            occurred_at: new_event.occurred_at,
            run_id: new_event.run_id.clone(),
            turn_step_id: new_event.turn_step_id.clone(),
            payload: new_event.payload.clone(),
            schema_version: new_event.schema_version,
        });
    }
    Ok(stored_events)
}

fn resolve_outcome_sequence(
    transaction: &Transaction<'_>,
    request: &CommitRequest,
    stored_events: &[StoredEvent],
) -> Result<i64, StoreError> {
    match stored_events.last() {
        Some(last) => Ok(last.seq),
        None => latest_stream_sequence_on(transaction, &request.target_stream),
    }
}

fn insert_command_record(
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

fn apply_read_model_changes(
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

fn build_command_record(request: &CommitRequest, outcome_sequence: i64) -> CommandRecord {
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

fn events_for_reply(target_kind: TargetKind, stored_events: Vec<StoredEvent>) -> Vec<StoredEvent> {
    if target_kind == TargetKind::Thread {
        stored_events
    } else {
        Vec::new()
    }
}

fn configure(connection: &Connection, options: &StoreOptions) -> Result<(), StoreError> {
    connection
        .busy_timeout(options.busy_timeout)
        .map_err(StoreError::from_rusqlite)?;
    // Durability: write-ahead journal with synchronous NORMAL. A committed
    // command survives a process restart. A power cut may lose the newest
    // commits but never breaks the log.
    let journal_mode: String = connection
        .query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))
        .map_err(StoreError::from_rusqlite)?;
    if !journal_mode.eq_ignore_ascii_case("wal") {
        return Err(StoreError::new(
            ErrorKind::Io,
            "could not enable write-ahead journal",
        ));
    }
    connection
        .execute_batch("PRAGMA synchronous = NORMAL; PRAGMA foreign_keys = ON;")
        .map_err(StoreError::from_rusqlite)
}

fn latest_stream_sequence_on(connection: &Connection, stream: &str) -> Result<i64, StoreError> {
    connection
        .query_row(
            "SELECT COALESCE(MAX(seq), 0) FROM events WHERE stream = ?1",
            params![stream],
            |row| row.get(0),
        )
        .map_err(StoreError::from_rusqlite)
}

fn corrupt(message: &'static str) -> StoreError {
    StoreError::new(ErrorKind::CorruptRow, message)
}

fn map_event_row(row: &Row<'_>) -> rusqlite::Result<StoredEvent> {
    Ok(StoredEvent {
        seq: row.get(0)?,
        event_id: row.get(1)?,
        command_id: row.get(2)?,
        stream: row.get(3)?,
        stream_position: row.get(4)?,
        event_type: row.get(5)?,
        occurred_at: row.get(6)?,
        run_id: row.get(7)?,
        turn_step_id: row.get(8)?,
        payload: row.get(9)?,
        schema_version: row.get(10)?,
    })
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

fn load_command_record(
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

fn load_events_by_command(
    connection: &Connection,
    command_id: &str,
) -> Result<Vec<StoredEvent>, StoreError> {
    let sql = format!("SELECT {EVENT_COLUMNS} FROM events WHERE command_id = ?1 ORDER BY seq ASC");
    let mut statement = connection
        .prepare(&sql)
        .map_err(StoreError::from_rusqlite)?;
    let rows = statement
        .query_map(params![command_id], map_event_row)
        .map_err(StoreError::from_rusqlite)?;
    let mut events = Vec::new();
    for row in rows {
        events.push(row.map_err(StoreError::from_rusqlite)?);
    }
    Ok(events)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_ID: AtomicU64 = AtomicU64::new(0);

    fn temp_folder(name: &str) -> PathBuf {
        let unique = format!(
            "raktar-store-unit-{name}-{}-{}",
            std::process::id(),
            NEXT_ID.fetch_add(1, Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(unique);
        fs::create_dir_all(&path).expect("create temp folder");
        path
    }

    #[test]
    fn a17_migrations_run_once() {
        let folder = temp_folder("a17-older");
        let path = folder.join("state.db");
        {
            let mut raw = Connection::open(&path).expect("raw open");
            migrations::run_with_start(&mut raw, &migrations::MIGRATIONS[..1], || {})
                .expect("old schema");
            raw.execute(
                "INSERT INTO events (event_id, stream, stream_position, \"type\", occurred_at, payload, schema_version) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                rusqlite::params!["old-event", "t1", 1, "created", 11, "old payload", 1],
            )
            .expect("old event");
        }
        {
            let store = Store::open(&path).expect("run pending migration");
            assert_eq!(store.schema_version(), 3);
            let events = store
                .read_events(&EventFilter::default())
                .expect("old events");
            assert_eq!(events.len(), 1);
            assert_eq!(events[0].event_id, "old-event");
            assert_eq!(events[0].payload, "old payload");
        }
        assert_eq!(Store::open(&path).expect("reopen").schema_version(), 3);
        let raw = Connection::open(&path).expect("raw open");
        let versions: Vec<i64> = {
            let mut statement = raw
                .prepare("SELECT version FROM schema_migrations ORDER BY version ASC")
                .expect("prepare");
            let rows = statement.query_map([], |row| row.get(0)).expect("query");
            rows.collect::<Result<Vec<_>, _>>().expect("rows")
        };
        assert_eq!(versions, vec![1, 2, 3]);
        let _ = fs::remove_dir_all(&folder);
    }

    #[test]
    fn migration_start_hook_fires_only_for_pending_migrations() {
        let folder = temp_folder("hook");
        let path = folder.join("state.db");
        let starts = Cell::new(0_u32);
        {
            let store = Store::open_with_migration_start(&path, || {
                starts.set(starts.get() + 1);
            })
            .expect("first open");
            assert_eq!(store.schema_version(), 3);
        }
        assert_eq!(starts.get(), 1);
        let reopen_starts = Cell::new(0_u32);
        {
            let store = Store::open_with_migration_start(&path, || {
                reopen_starts.set(reopen_starts.get() + 1);
            })
            .expect("reopen");
            assert_eq!(store.schema_version(), 3);
        }
        assert_eq!(reopen_starts.get(), 0);
        let _ = fs::remove_dir_all(&folder);
    }
}
