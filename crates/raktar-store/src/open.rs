use std::path::Path;

use rusqlite::Connection;

use crate::Store;
use crate::error::StoreError;
use crate::migrations::{self, Migration, MigrationEvent};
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

    /// Open the database file and report each pending migration event.
    pub fn open_with_migration_events<F>(
        path: impl AsRef<Path>,
        on_event: F,
    ) -> Result<Self, StoreError>
    where
        F: FnMut(MigrationEvent),
    {
        Self::open_with_migrations_and_events(
            path.as_ref(),
            StoreOptions::default(),
            migrations::MIGRATIONS,
            on_event,
        )
    }

    fn open_with_migrations(
        path: &Path,
        options: StoreOptions,
        migrations: &[Migration],
    ) -> Result<Self, StoreError> {
        Self::open_with_migrations_and_events(path, options, migrations, |_| {})
    }

    fn open_with_migrations_and_events<F>(
        path: &Path,
        options: StoreOptions,
        migrations: &[Migration],
        on_event: F,
    ) -> Result<Self, StoreError>
    where
        F: FnMut(MigrationEvent),
    {
        let mut connection = Connection::open(path).map_err(StoreError::from_rusqlite)?;
        configure(&connection, &options)?;
        let schema_version = migrations::run_with_events(&mut connection, migrations, on_event)?;
        let state_home = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf();
        Ok(Self {
            connection,
            schema_version,
            state_home,
            #[cfg(any(test, feature = "test-support"))]
            next_commit_sqlite_code: None,
        })
    }

    /// Highest known migration version applied to the database.
    pub fn schema_version(&self) -> i64 {
        self.schema_version
    }

    /// Folder that holds the database file and the value records.
    pub fn state_home(&self) -> &Path {
        &self.state_home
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
        .execute_batch(
            "PRAGMA synchronous = NORMAL; PRAGMA foreign_keys = ON; PRAGMA secure_delete = ON;",
        )
        .map_err(StoreError::from_rusqlite)
}
