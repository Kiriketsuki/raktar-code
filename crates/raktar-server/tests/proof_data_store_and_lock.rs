mod common;

use std::fs::{File, OpenOptions};
use std::path::Path;

use common::{TempHome, WAIT_TIMEOUT, free_loopback_port, parse_logs, spawn_with_secret};
use raktar_server::error::EXIT_OWNED_STATE_HOME;
use raktar_server::state_home;
use raktar_store::{ErrorKind, EventFilter, Store};

const LOOPBACK_HOST: &str = "127.0.0.1";
const OWNED_STATE_HOME_TAG: &str = "owned-state-home";
const EXPECTED_JOURNAL_MODE: &str = "wal";
const SQLITE_SYNCHRONOUS_NORMAL: i64 = 1;
const SQLITE_FOREIGN_KEYS_ON: i64 = 1;
const BAD_FK_EVENT_ID: &str = "evt-bad-fk";
const UNKNOWN_COMMAND_ID: &str = "unknown-command-id";

fn hold_state_home_lock(state_home: &Path) -> File {
    // The server lock module is private, so lock the same file directly.
    let path = state_home::lock_file_path(state_home);
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .expect("open state home lock file");
    file.try_lock().expect("acquire state home lock");
    file
}

#[test]
fn spec01_a1_02_locked_home_refuses_server_before_creating_state_db() {
    let home = TempHome::new("proof-01-a1-02");
    let db_path = state_home::database_path(&home.path);
    let lock_file = hold_state_home_lock(&home.path);
    assert!(!db_path.exists());

    let port = free_loopback_port(LOOPBACK_HOST);
    let mut process = spawn_with_secret(&home.path, LOOPBACK_HOST, port);
    let status = process.wait_exit(WAIT_TIMEOUT).expect("server exits");
    assert_eq!(status.code(), Some(i32::from(EXIT_OWNED_STATE_HOME)));

    let output = process.finish();
    assert!(output.stdout.is_empty());
    let logs = parse_logs(&output.stderr);
    assert!(
        logs.iter()
            .any(|log| log["error_tag"] == OWNED_STATE_HOME_TAG)
    );
    assert!(!db_path.exists());
    for journal_path in state_home::database_journal_paths(&home.path) {
        assert!(!journal_path.exists());
    }
    assert!(!state_home::identity_path(&home.path).exists());
    drop(lock_file);
}

#[test]
fn spec03_a1_03_store_enables_wal_normal_sync_and_foreign_keys() {
    let home = TempHome::new("proof-03-a1-03");
    let db_path = state_home::database_path(&home.path);
    let store = Store::open(&db_path).expect("open store");

    let journal_mode = store.journal_mode_for_test().expect("read journal mode");
    assert!(journal_mode.eq_ignore_ascii_case(EXPECTED_JOURNAL_MODE));
    assert_eq!(
        store.synchronous_for_test().expect("read synchronous"),
        SQLITE_SYNCHRONOUS_NORMAL
    );
    assert_eq!(
        store.foreign_keys_for_test().expect("read foreign keys"),
        SQLITE_FOREIGN_KEYS_ON
    );

    let error = store
        .insert_event_with_command_id_for_test(BAD_FK_EVENT_ID, UNKNOWN_COMMAND_ID)
        .expect_err("foreign key check must fail");
    assert_eq!(error.kind(), ErrorKind::Conflict);
    assert!(
        store
            .read_events(&EventFilter::default())
            .expect("read events")
            .is_empty()
    );
}
