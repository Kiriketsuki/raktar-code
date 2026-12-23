use rusqlite::{Connection, Transaction, TransactionBehavior, params};

use crate::error::{ErrorKind, StoreError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MigrationStep {
    pub step_number: u32,
    pub step_count: u32,
    pub long_step: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MigrationEvent {
    Started { new_database: bool },
    Step(MigrationStep),
    Finished,
}

pub(crate) struct Migration {
    pub(crate) version: i64,
    pub(crate) name: &'static str,
    pub(crate) sql: &'static str,
    pub(crate) long_step: bool,
}

const INITIAL_SCHEMA_VERSION: i64 = 1;
const INDEXES_SCHEMA_VERSION: i64 = 2;
const ACTIONS_SCHEMA_VERSION: i64 = 3;
const DATA_MIGRATIONS_SCHEMA_VERSION: i64 = 4;
const READ_MODEL_THREAD_SCHEMA_VERSION: i64 = 5;
const NO_MIGRATION_VERSION: i64 = 0;

const INITIAL_SCHEMA: &str = "\
CREATE TABLE command_records (command_id TEXT PRIMARY KEY, target_kind TEXT NOT NULL CHECK (target_kind IN ('project','thread')), target TEXT NOT NULL, command_name TEXT NOT NULL, accepted_at INTEGER NOT NULL, status TEXT NOT NULL CHECK (status IN ('accepted','rejected')), outcome_sequence INTEGER NOT NULL, error TEXT, reply_text TEXT);
CREATE TABLE events (seq INTEGER PRIMARY KEY AUTOINCREMENT, event_id TEXT NOT NULL UNIQUE, command_id TEXT REFERENCES command_records(command_id) DEFERRABLE INITIALLY DEFERRED, stream TEXT NOT NULL, stream_position INTEGER NOT NULL, \"type\" TEXT NOT NULL, occurred_at INTEGER NOT NULL, run_id TEXT, turn_step_id TEXT, payload TEXT NOT NULL, schema_version INTEGER NOT NULL);
CREATE TABLE read_models (kind TEXT NOT NULL, \"key\" TEXT NOT NULL, record_text TEXT NOT NULL, PRIMARY KEY (kind, \"key\"));
CREATE TABLE projection_state (id INTEGER PRIMARY KEY CHECK (id = 1), position INTEGER NOT NULL);
INSERT INTO projection_state (id, position) VALUES (1, 0);
";

const EVENT_AND_COMMAND_INDEXES: &str = "\
CREATE INDEX events_stream_seq ON events (stream, seq);
CREATE INDEX events_type_seq ON events (\"type\", seq);
CREATE INDEX events_command_id_seq ON events (command_id, seq);
CREATE INDEX command_records_target ON command_records (target_kind, target);
";

const ACTIONS_SCHEMA: &str = "\
CREATE TABLE follow_up_actions (action_id TEXT PRIMARY KEY, command_id TEXT NOT NULL, thread_id TEXT NOT NULL, kind TEXT NOT NULL, request_body TEXT NOT NULL, status TEXT NOT NULL CHECK (status IN ('pending','running','succeeded','failed','cancelled')), attempt_count INTEGER NOT NULL, available_at INTEGER NOT NULL, owner TEXT, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL, completed_at INTEGER, last_error TEXT);
CREATE INDEX follow_up_actions_thread ON follow_up_actions (thread_id, status);
CREATE INDEX follow_up_actions_status ON follow_up_actions (status, available_at);
";

const DATA_MIGRATIONS_SCHEMA: &str = "\
CREATE TABLE data_migrations (name TEXT PRIMARY KEY);
";

const READ_MODEL_THREAD_SCHEMA: &str = "\
ALTER TABLE read_models ADD COLUMN thread_id TEXT;
ALTER TABLE read_models ADD COLUMN place INTEGER;
CREATE INDEX read_models_thread_place ON read_models (kind, thread_id, place DESC);
";

pub(crate) const MIGRATIONS: &[Migration] = &[
    Migration {
        version: INITIAL_SCHEMA_VERSION,
        name: "initial schema",
        sql: INITIAL_SCHEMA,
        long_step: false,
    },
    Migration {
        version: INDEXES_SCHEMA_VERSION,
        name: "event and command indexes",
        sql: EVENT_AND_COMMAND_INDEXES,
        long_step: false,
    },
    Migration {
        version: ACTIONS_SCHEMA_VERSION,
        name: "follow-up actions",
        sql: ACTIONS_SCHEMA,
        long_step: false,
    },
    Migration {
        version: DATA_MIGRATIONS_SCHEMA_VERSION,
        name: "data migrations",
        sql: DATA_MIGRATIONS_SCHEMA,
        long_step: false,
    },
    Migration {
        version: READ_MODEL_THREAD_SCHEMA_VERSION,
        name: "read model thread and place",
        sql: READ_MODEL_THREAD_SCHEMA,
        long_step: false,
    },
];

pub(crate) fn run_with_events<F>(
    connection: &mut Connection,
    migrations: &[Migration],
    mut on_event: F,
) -> Result<i64, StoreError>
where
    F: FnMut(MigrationEvent),
{
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(StoreError::from_rusqlite)?;
    transaction
        .execute_batch(
            "CREATE TABLE IF NOT EXISTS schema_migrations (version INTEGER PRIMARY KEY, name TEXT NOT NULL)",
        )
        .map_err(StoreError::from_rusqlite)?;
    let stored = read_history(&transaction)?;
    if !history_matches(&stored, migrations) {
        return Err(StoreError::new(
            ErrorKind::IncompatibleSchema,
            "database migration history is newer or divergent",
        ));
    }
    let pending = migrations
        .get(stored.len()..)
        .filter(|pending| !pending.is_empty());
    let new_database = stored.is_empty();
    if let Some(pending) = pending {
        on_event(MigrationEvent::Started { new_database });
        apply_pending(&transaction, pending, &mut on_event)?;
    }
    transaction.commit().map_err(StoreError::from_rusqlite)?;
    if migrations.len() > stored.len() {
        on_event(MigrationEvent::Finished);
    }
    Ok(migrations
        .last()
        .map_or(NO_MIGRATION_VERSION, |migration| migration.version))
}

fn read_history(transaction: &Transaction<'_>) -> Result<Vec<i64>, StoreError> {
    let mut statement = transaction
        .prepare("SELECT version FROM schema_migrations ORDER BY version ASC")
        .map_err(StoreError::from_rusqlite)?;
    let rows = statement
        .query_map([], |row| row.get::<_, i64>(0))
        .map_err(StoreError::from_rusqlite)?;
    let mut versions = Vec::new();
    for row in rows {
        versions.push(row.map_err(StoreError::from_rusqlite)?);
    }
    Ok(versions)
}

fn history_matches(stored: &[i64], migrations: &[Migration]) -> bool {
    stored.len() <= migrations.len()
        && stored
            .iter()
            .zip(migrations.iter())
            .all(|(stored_version, migration)| *stored_version == migration.version)
}

fn apply_pending<F>(
    transaction: &Transaction<'_>,
    pending: &[Migration],
    on_event: &mut F,
) -> Result<(), StoreError>
where
    F: FnMut(MigrationEvent),
{
    let step_count = step_number(pending.len(), "migration step count is too large")?;
    for (index, migration) in pending.iter().enumerate() {
        let number = step_number(
            index.saturating_add(1),
            "migration step number is too large",
        )?;
        on_event(MigrationEvent::Step(MigrationStep {
            step_number: number,
            step_count,
            long_step: migration.long_step,
        }));
        transaction
            .execute_batch(migration.sql)
            .map_err(StoreError::from_rusqlite)?;
        transaction
            .execute(
                "INSERT INTO schema_migrations (version, name) VALUES (?1, ?2)",
                params![migration.version, migration.name],
            )
            .map_err(StoreError::from_rusqlite)?;
    }
    Ok(())
}

fn step_number(value: usize, message: &'static str) -> Result<u32, StoreError> {
    u32::try_from(value).map_err(|_| StoreError::new(ErrorKind::Io, message))
}
