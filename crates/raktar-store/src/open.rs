use std::path::Path;

use rusqlite::Connection;

use crate::Store;
use crate::error::StoreError;
use crate::migrations::{self, Migration};
use crate::types::StoreOptions;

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
            crate::error::ErrorKind::Io,
            "could not enable write-ahead journal",
        ));
    }
    connection
        .execute_batch("PRAGMA synchronous = NORMAL; PRAGMA foreign_keys = ON;")
        .map_err(StoreError::from_rusqlite)
}
