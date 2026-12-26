//! Helpers shared by server and app tests.

use std::path::Path;

use rusqlite::{Connection, Error as SqliteError, OpenFlags, ffi};

use crate::Store;
use crate::error::StoreError;
use crate::migrations::MIGRATIONS;

const SCHEMA_MIGRATIONS_TABLE: &str = "CREATE TABLE IF NOT EXISTS schema_migrations (version INTEGER PRIMARY KEY, name TEXT NOT NULL);";
const MIN_PAGE_COUNT: i64 = 1;
const TEST_SQLITE_FAILURE_DETAIL: &str = "injected sqlite commit failure";
const INSERT_EVENT_WITH_COMMAND_ID: &str = "INSERT INTO events (event_id, command_id, stream, stream_position, \"type\", occurred_at, payload, schema_version) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)";
const TEST_EVENT_STREAM: &str = "test-stream";
const TEST_STREAM_POSITION: i64 = 1;
const TEST_EVENT_TYPE: &str = "test-event";
const TEST_OCCURRED_AT: i64 = 1;
const TEST_EVENT_PAYLOAD: &str = "{}";
const TEST_SCHEMA_VERSION: i64 = 1;

/// SQLite error code for a full database or full disk.
pub const SQLITE_FULL_CODE: i32 = ffi::SQLITE_FULL;
/// SQLite error code for a disk I/O error.
pub const SQLITE_IOERR_CODE: i32 = ffi::SQLITE_IOERR;

/// Write a migration history table with the given versions into a database file.
pub fn write_schema_history(path: &Path, versions: &[i64]) -> Result<(), StoreError> {
    let connection = Connection::open(path).map_err(StoreError::from_rusqlite)?;
    connection
        .execute_batch(SCHEMA_MIGRATIONS_TABLE)
        .map_err(StoreError::from_rusqlite)?;
    for version in versions {
        connection
            .execute(
                "INSERT INTO schema_migrations (version, name) VALUES (?1, ?2)",
                rusqlite::params![version, "test migration"],
            )
            .map_err(StoreError::from_rusqlite)?;
    }
    Ok(())
}

/// Schema history with every known version and one newer version.
pub fn newer_schema_history() -> Vec<i64> {
    let current = MIGRATIONS.last().map_or(0, |migration| migration.version);
    let newer = current + 1;
    (1..=newer).collect()
}

/// Create or populate a database file by running one SQL fixture script.
pub fn execute_sql_fixture(path: &Path, sql: &str) -> Result<(), StoreError> {
    let connection = Connection::open(path).map_err(StoreError::from_rusqlite)?;
    connection
        .execute_batch(sql)
        .map_err(StoreError::from_rusqlite)?;
    Ok(())
}

/// Summary of an existing database read before the server starts and migrates it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreStartDbSummary {
    pub schema_versions: Vec<i64>,
    pub event_rows: Vec<(String, String)>,
    pub read_model_rows: Vec<(String, String, String)>,
}

/// Read schema versions, event rows, and read model rows without running migrations.
pub fn inspect_pre_start_db(path: &Path) -> Result<PreStartDbSummary, StoreError> {
    let connection = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(StoreError::from_rusqlite)?;
    let schema_versions = read_schema_versions(&connection)?;
    let event_rows = read_pre_start_events(&connection)?;
    let read_model_rows = read_pre_start_read_models(&connection)?;
    Ok(PreStartDbSummary {
        schema_versions,
        event_rows,
        read_model_rows,
    })
}

fn read_schema_versions(connection: &Connection) -> Result<Vec<i64>, StoreError> {
    let mut statement = connection
        .prepare("SELECT version FROM schema_migrations ORDER BY version ASC")
        .map_err(StoreError::from_rusqlite)?;
    let rows = statement
        .query_map([], |row| row.get(0))
        .map_err(StoreError::from_rusqlite)?;
    let mut versions = Vec::new();
    for row in rows {
        versions.push(row.map_err(StoreError::from_rusqlite)?);
    }
    Ok(versions)
}

fn read_pre_start_events(connection: &Connection) -> Result<Vec<(String, String)>, StoreError> {
    let mut statement = connection
        .prepare("SELECT \"type\", payload FROM events ORDER BY seq ASC")
        .map_err(StoreError::from_rusqlite)?;
    let rows = statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .map_err(StoreError::from_rusqlite)?;
    let mut events = Vec::new();
    for row in rows {
        events.push(row.map_err(StoreError::from_rusqlite)?);
    }
    Ok(events)
}

fn read_pre_start_read_models(
    connection: &Connection,
) -> Result<Vec<(String, String, String)>, StoreError> {
    let mut statement = connection
        .prepare(
            "SELECT kind, \"key\", record_text FROM read_models ORDER BY kind ASC, \"key\" ASC",
        )
        .map_err(StoreError::from_rusqlite)?;
    let rows = statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .map_err(StoreError::from_rusqlite)?;
    let mut models = Vec::new();
    for row in rows {
        models.push(row.map_err(StoreError::from_rusqlite)?);
    }
    Ok(models)
}

/// Read a deterministic text snapshot of schema objects and durable domain rows.
///
/// Excludes per-start telemetry rows (`startup_report` and `provider_record`
/// check timestamps) that every normal server start refreshes.
pub fn durable_state_snapshot(path: &Path) -> Result<String, StoreError> {
    let connection = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(StoreError::from_rusqlite)?;
    let mut lines = read_schema_lines(&connection)?;
    let queries = [
        (
            "schema_migrations",
            "SELECT version, name FROM schema_migrations ORDER BY version ASC",
        ),
        (
            "data_migrations",
            "SELECT name FROM data_migrations ORDER BY name ASC",
        ),
        (
            "projection_state",
            "SELECT id, position FROM projection_state ORDER BY id ASC",
        ),
        (
            "command_records",
            "SELECT command_id, target_kind, target, command_name, status, outcome_sequence, error, reply_text \
             FROM command_records \
             WHERE command_name NOT IN ('environment-startup-report', 'provider-record-check') \
             ORDER BY command_id ASC",
        ),
        (
            "read_models",
            "SELECT kind, \"key\", record_text, thread_id, place FROM read_models \
             WHERE kind NOT IN ('startup_report', 'provider_record') \
             ORDER BY kind ASC, \"key\" ASC",
        ),
        (
            "events",
            "SELECT stream, stream_position, \"type\", run_id, turn_step_id, payload, schema_version \
             FROM events \
             WHERE \"type\" NOT IN ('environment.startup_report_changed', 'setting.provider_record_saved') \
             ORDER BY seq ASC",
        ),
        (
            "follow_up_actions",
            "SELECT action_id, command_id, thread_id, kind, request_body, status \
             FROM follow_up_actions ORDER BY action_id ASC",
        ),
    ];
    for (label, query) in queries {
        lines.push(format!("TABLE {label}"));
        lines.extend(read_query_rows(&connection, query)?);
    }
    Ok(lines.join("\n"))
}

fn read_schema_lines(connection: &Connection) -> Result<Vec<String>, StoreError> {
    let mut statement = connection
        .prepare(
            "SELECT type, name, COALESCE(sql, '') FROM sqlite_master \
             WHERE name NOT LIKE 'sqlite_%' ORDER BY type ASC, name ASC",
        )
        .map_err(StoreError::from_rusqlite)?;
    let rows = statement
        .query_map([], |row| {
            let kind: String = row.get(0)?;
            let name: String = row.get(1)?;
            let sql: String = row.get(2)?;
            Ok(format!("SCHEMA {kind} {name}: {sql}"))
        })
        .map_err(StoreError::from_rusqlite)?;
    collect_rows(rows)
}

fn read_query_rows(connection: &Connection, query: &str) -> Result<Vec<String>, StoreError> {
    let mut statement = connection
        .prepare(query)
        .map_err(StoreError::from_rusqlite)?;
    let count = statement.column_count();
    let rows = statement
        .query_map([], |row| format_row(row, count))
        .map_err(StoreError::from_rusqlite)?;
    collect_rows(rows)
}

fn format_row(row: &rusqlite::Row<'_>, count: usize) -> Result<String, SqliteError> {
    let mut parts = Vec::with_capacity(count);
    for index in 0..count {
        let text = match row.get_ref(index)? {
            rusqlite::types::ValueRef::Null => "NULL".to_string(),
            rusqlite::types::ValueRef::Integer(value) => format!("I:{value}"),
            rusqlite::types::ValueRef::Real(value) => format!("R:{value}"),
            rusqlite::types::ValueRef::Text(bytes) => {
                format!("T:{}", String::from_utf8_lossy(bytes))
            }
            rusqlite::types::ValueRef::Blob(bytes) => format!("B:{}", bytes.len()),
        };
        parts.push(text);
    }
    Ok(parts.join(" | "))
}

fn collect_rows<I>(rows: I) -> Result<Vec<String>, StoreError>
where
    I: Iterator<Item = Result<String, SqliteError>>,
{
    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(StoreError::from_rusqlite)?);
    }
    Ok(out)
}

impl Store {
    /// Cap the database at its current page count so page growth triggers `SQLITE_FULL`.
    pub fn cap_pages_for_test(&mut self) -> Result<i64, StoreError> {
        let previous = self.pragma_i64("PRAGMA max_page_count")?;
        let current = self.pragma_i64("PRAGMA page_count")?;
        self.set_max_page_count_for_test(current)?;
        Ok(previous)
    }

    /// Set `PRAGMA max_page_count` on this connection for tests.
    pub fn set_max_page_count_for_test(&mut self, pages: i64) -> Result<(), StoreError> {
        let clamped = pages.max(MIN_PAGE_COUNT);
        let sql = format!("PRAGMA max_page_count = {clamped}");
        let _applied = self.pragma_i64(&sql)?;
        Ok(())
    }

    /// Fail the next commit right before `transaction.commit()` with one SQLite error code.
    pub fn fail_next_commit_with_sqlite_code(&mut self, code: i32) {
        self.next_commit_sqlite_code = Some(code);
    }

    /// Read `PRAGMA journal_mode` on this connection for tests.
    pub fn journal_mode_for_test(&self) -> Result<String, StoreError> {
        self.connection
            .query_row("PRAGMA journal_mode", [], |row| row.get(0))
            .map_err(StoreError::from_rusqlite)
    }

    /// Read `PRAGMA synchronous` on this connection for tests.
    pub fn synchronous_for_test(&self) -> Result<i64, StoreError> {
        self.pragma_i64("PRAGMA synchronous")
    }

    /// Read `PRAGMA foreign_keys` on this connection for tests.
    pub fn foreign_keys_for_test(&self) -> Result<i64, StoreError> {
        self.pragma_i64("PRAGMA foreign_keys")
    }

    /// Attempt to insert an event row referencing the given command id.
    pub fn insert_event_with_command_id_for_test(
        &self,
        event_id: &str,
        command_id: &str,
    ) -> Result<(), StoreError> {
        let _rows = self
            .connection
            .execute(
                INSERT_EVENT_WITH_COMMAND_ID,
                rusqlite::params![
                    event_id,
                    command_id,
                    TEST_EVENT_STREAM,
                    TEST_STREAM_POSITION,
                    TEST_EVENT_TYPE,
                    TEST_OCCURRED_AT,
                    TEST_EVENT_PAYLOAD,
                    TEST_SCHEMA_VERSION,
                ],
            )
            .map_err(StoreError::from_rusqlite)?;
        Ok(())
    }

    fn pragma_i64(&self, sql: &str) -> Result<i64, StoreError> {
        self.connection
            .query_row(sql, [], |row| row.get(0))
            .map_err(StoreError::from_rusqlite)
    }
}

pub(crate) fn take_commit_sqlite_fault(slot: &mut Option<i32>) -> Result<(), StoreError> {
    let Some(code) = slot.take() else {
        return Ok(());
    };
    let error = SqliteError::SqliteFailure(
        ffi::Error::new(code),
        Some(TEST_SQLITE_FAILURE_DETAIL.to_string()),
    );
    Err(StoreError::from_rusqlite(error))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::{durable_state_snapshot, inspect_pre_start_db};

    const MISSING_DB_FILE: &str = "state.db";

    static NEXT_TEST_DIR_ID: AtomicU64 = AtomicU64::new(0);

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(label: &str) -> Self {
            let id = NEXT_TEST_DIR_ID.fetch_add(1, Ordering::Relaxed);
            let dir = format!(
                "raktar-store-test-support-{label}-{}-{id}",
                std::process::id()
            );
            let path = std::env::temp_dir().join(dir);
            fs::create_dir_all(&path).expect("create temp test folder");
            Self { path }
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            // Test cleanup ignores missing or busy temp folders on exit.
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    #[test]
    fn inspect_pre_start_db_fails_without_creating_missing_database() {
        let folder = TempDir::new("missing-db");
        let db_path = folder.path.join(MISSING_DB_FILE);
        assert!(!db_path.exists());

        assert!(inspect_pre_start_db(&db_path).is_err());
        assert!(!db_path.exists());

        assert!(durable_state_snapshot(&db_path).is_err());
        assert!(!db_path.exists());
    }
}
