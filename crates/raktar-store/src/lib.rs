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
mod edits;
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
pub use migrations::{MigrationEvent, MigrationStep};
pub use types::{
    CommandRecord, CommandStatus, CommitRequest, CommitResult, EventFilter, NewEvent,
    ReadModelChange, ReadModelRow, ReadModelRowSnapshot, ReadModelRowsSnapshot, StoreOptions,
    StoredEdit, StoredEvent, TargetKind,
};

/// One open connection to the state database.
#[derive(Debug)]
pub struct Store {
    connection: Connection,
    schema_version: i64,
    state_home: std::path::PathBuf,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::migrations;
    use rusqlite::Connection;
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
            migrations::run_with_events(&mut raw, &migrations::MIGRATIONS[..1], |_| {})
                .expect("old schema");
            raw.execute(
                "INSERT INTO events (event_id, stream, stream_position, \"type\", occurred_at, payload, schema_version) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                rusqlite::params!["old-event", "t1", 1, "created", 11, "old payload", 1],
            )
            .expect("old event");
        }
        {
            let store = Store::open(&path).expect("run pending migration");
            assert_eq!(store.schema_version(), 5);
            let events = store
                .read_events(&EventFilter::default())
                .expect("old events");
            assert_eq!(events.len(), 1);
            assert_eq!(events[0].event_id, "old-event");
            assert_eq!(events[0].payload, "old payload");
        }
        assert_eq!(Store::open(&path).expect("reopen").schema_version(), 5);
        let raw = Connection::open(&path).expect("raw open");
        let versions: Vec<i64> = {
            let mut statement = raw
                .prepare("SELECT version FROM schema_migrations ORDER BY version ASC")
                .expect("prepare");
            let rows = statement.query_map([], |row| row.get(0)).expect("query");
            rows.collect::<Result<Vec<_>, _>>().expect("rows")
        };
        assert_eq!(versions, vec![1, 2, 3, 4, 5]);
        let _ = fs::remove_dir_all(&folder);
    }

    #[test]
    fn migration_events_report_pending_steps_and_finish() {
        let folder = temp_folder("hook");
        let path = folder.join("state.db");
        let first_events = std::cell::RefCell::new(Vec::new());
        {
            let store = Store::open_with_migration_events(&path, |event| {
                first_events.borrow_mut().push(event);
            })
            .expect("first open");
            assert_eq!(store.schema_version(), 5);
        }
        assert_eq!(
            *first_events.borrow(),
            vec![
                MigrationEvent::Started { new_database: true },
                MigrationEvent::Step(MigrationStep {
                    step_number: 1,
                    step_count: 5,
                    long_step: false,
                }),
                MigrationEvent::Step(MigrationStep {
                    step_number: 2,
                    step_count: 5,
                    long_step: false,
                }),
                MigrationEvent::Step(MigrationStep {
                    step_number: 3,
                    step_count: 5,
                    long_step: false,
                }),
                MigrationEvent::Step(MigrationStep {
                    step_number: 4,
                    step_count: 5,
                    long_step: false,
                }),
                MigrationEvent::Step(MigrationStep {
                    step_number: 5,
                    step_count: 5,
                    long_step: false,
                }),
                MigrationEvent::Finished,
            ]
        );
        let reopen_events = std::cell::RefCell::new(Vec::new());
        {
            let store = Store::open_with_migration_events(&path, |event| {
                reopen_events.borrow_mut().push(event);
            })
            .expect("reopen");
            assert_eq!(store.schema_version(), 5);
        }
        assert!(reopen_events.borrow().is_empty());
        let _ = fs::remove_dir_all(&folder);
    }

    #[test]
    fn migration_adds_thread_place_and_keeps_old_rows() {
        let folder = temp_folder("schema-four-rows");
        let path = folder.join("state.db");
        {
            let mut raw = Connection::open(&path).expect("raw open");
            migrations::run_with_events(&mut raw, &migrations::MIGRATIONS[..4], |_| {})
                .expect("old schema");
            raw.execute(
                "INSERT INTO read_models (kind, \"key\", record_text) VALUES (?1, ?2, ?3)",
                rusqlite::params!["thread", "old", "old-text"],
            )
            .expect("old row");
        }
        let store = Store::open(&path).expect("run step");
        assert_eq!(store.schema_version(), 5);
        let rows = store.read_model_rows("thread").expect("rows");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].key, "old");
        assert_eq!(rows[0].record_text, "old-text");
        assert_eq!(rows[0].thread_id, None);
        assert_eq!(rows[0].place, None);
        let snapshot = store
            .read_model_row_snapshot("thread", "old")
            .expect("snapshot");
        assert_eq!(snapshot.row.expect("row").record_text, "old-text");
        let ordered = store
            .read_model_thread_rows_snapshot("thread", "thread-1", None, 10)
            .expect("ordered empty");
        assert!(ordered.rows.is_empty());
        let _ = fs::remove_dir_all(&folder);
    }

    #[test]
    fn migration_events_use_the_step_long_flag() {
        let folder = temp_folder("long-step");
        let path = folder.join("state.db");
        let mut raw = Connection::open(&path).expect("raw open");
        let custom = [
            migrations::Migration {
                version: 10,
                name: "short step",
                sql: "CREATE TABLE short_step (id INTEGER);",
                long_step: false,
            },
            migrations::Migration {
                version: 11,
                name: "long step",
                sql: "CREATE TABLE long_step (id INTEGER);",
                long_step: true,
            },
        ];
        let mut events = Vec::new();
        let version = migrations::run_with_events(&mut raw, &custom, |event| events.push(event))
            .expect("run custom migrations");
        assert_eq!(version, 11);
        assert_eq!(
            events,
            vec![
                MigrationEvent::Started { new_database: true },
                MigrationEvent::Step(MigrationStep {
                    step_number: 1,
                    step_count: 2,
                    long_step: false,
                }),
                MigrationEvent::Step(MigrationStep {
                    step_number: 2,
                    step_count: 2,
                    long_step: true,
                }),
                MigrationEvent::Finished,
            ]
        );
        let _ = fs::remove_dir_all(&folder);
    }
}
