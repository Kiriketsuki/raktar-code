//! Helpers shared by server and app tests.

use std::path::Path;

use rusqlite::Connection;

use crate::error::StoreError;

const SCHEMA_MIGRATIONS_TABLE: &str = "CREATE TABLE IF NOT EXISTS schema_migrations (version INTEGER PRIMARY KEY, name TEXT NOT NULL);";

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
