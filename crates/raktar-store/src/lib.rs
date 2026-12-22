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
mod command_records;
mod commit;
mod error;
mod events;
mod migrations;
mod open;
mod read_models;
#[cfg(feature = "test-support")]
pub mod test_support;
mod types;

use rusqlite::Connection;

pub use actions::{ActionRecord, ActionStatus};
pub use error::{ErrorKind, StoreError};
pub use types::{
    CommandRecord, CommandStatus, CommitRequest, CommitResult, EventFilter, NewEvent,
    ReadModelChange, ReadModelRow, StoreOptions, StoredEvent, TargetKind,
};

/// One open connection to the state database.
#[derive(Debug)]
pub struct Store {
    connection: Connection,
    schema_version: i64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::migrations;
    use rusqlite::Connection;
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
