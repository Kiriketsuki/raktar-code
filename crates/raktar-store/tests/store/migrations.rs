use raktar_store::{ErrorKind, Store};

use crate::common::TempFolder;

#[test]
fn a17_migrations_refuse_newer_and_gapped_history() {
    let newer_folder = TempFolder::new("a17-newer");
    let newer_path = newer_folder.db_path();
    assert_eq!(Store::open(&newer_path).expect("open").schema_version(), 3);
    {
        let raw = rusqlite::Connection::open(&newer_path).expect("raw open");
        raw.execute(
            "INSERT INTO schema_migrations (version, name) VALUES (?1, ?2)",
            rusqlite::params![4, "future"],
        )
        .expect("insert future");
    }
    let error = Store::open(&newer_path).expect_err("newer");
    assert_eq!(error.kind(), ErrorKind::IncompatibleSchema);

    let gapped_folder = TempFolder::new("a17-gapped");
    let gapped_path = gapped_folder.db_path();
    assert_eq!(Store::open(&gapped_path).expect("open").schema_version(), 3);
    {
        let raw = rusqlite::Connection::open(&gapped_path).expect("raw open");
        raw.execute("DELETE FROM schema_migrations WHERE version = ?1", [1])
            .expect("gap");
    }
    let error = Store::open(&gapped_path).expect_err("gapped");
    assert_eq!(error.kind(), ErrorKind::IncompatibleSchema);
}
