//! Helpers shared by server and app tests.

use std::path::Path;

use rusqlite::{Connection, Error as SqliteError, ffi};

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
