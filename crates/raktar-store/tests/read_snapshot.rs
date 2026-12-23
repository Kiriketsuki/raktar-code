use raktar_store::{CommandStatus, CommitRequest, NewEvent, ReadModelChange, Store, TargetKind};

fn temp_db(name: &str) -> (std::path::PathBuf, std::path::PathBuf) {
    let folder = std::env::temp_dir().join(format!("raktar-store-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).expect("create temp folder");
    let path = folder.join("state.db");
    (folder, path)
}

fn commit_thread_row(
    store: &mut Store,
    command_id: &str,
    kind: &str,
    key: &str,
    record_text: &str,
) -> i64 {
    store
        .commit(CommitRequest {
            command_id: command_id.to_string(),
            target_kind: TargetKind::Thread,
            target: "thread-1".to_string(),
            target_stream: "thread:thread-1".to_string(),
            command_name: "create-thread".to_string(),
            accepted_at: 1,
            status: CommandStatus::Accepted,
            error: None,
            reply_text: None,
            events: vec![NewEvent {
                event_id: "evt-1".to_string(),
                stream: "thread:thread-1".to_string(),
                stream_position: 1,
                event_type: "thread.created".to_string(),
                occurred_at: 1,
                run_id: None,
                turn_step_id: None,
                payload: "rkm1 1 \"x\"".to_string(),
                schema_version: 1,
            }],
            read_model_changes: vec![ReadModelChange::Put {
                kind: kind.to_string(),
                key: key.to_string(),
                record_text: record_text.to_string(),
                thread_id: None,
                place: None,
            }],
            queued_actions: Vec::new(),
        })
        .expect("commit thread row")
        .outcome_sequence
}

#[test]
fn read_model_row_snapshot_reads_one_row_and_projection_position_together() {
    let (folder, path) = temp_db("snapshot");
    let mut store = Store::open(&path).expect("open store");
    let empty = store
        .read_model_row_snapshot("thread", "thread-1")
        .expect("empty snapshot");
    assert!(empty.row.is_none());
    assert_eq!(empty.position, 0);
    let outcome = commit_thread_row(
        &mut store,
        "cmd-1",
        "thread",
        "thread-1",
        "rkm1 1 \"record\"",
    );
    assert_eq!(outcome, 1);
    let snapshot = store
        .read_model_row_snapshot("thread", "thread-1")
        .expect("snapshot");
    assert_eq!(snapshot.position, 1);
    let row = snapshot.row.expect("row");
    assert_eq!(row.kind, "thread");
    assert_eq!(row.key, "thread-1");
    assert_eq!(row.record_text, "rkm1 1 \"record\"");
    assert_eq!(row.thread_id, None);
    assert_eq!(row.place, None);
    let other_key = store
        .read_model_row_snapshot("thread", "thread-2")
        .expect("other key snapshot");
    assert!(other_key.row.is_none());
    assert_eq!(other_key.position, 1);
    let other_kind = store
        .read_model_row_snapshot("request", "thread-1")
        .expect("other kind snapshot");
    assert!(other_kind.row.is_none());
    assert_eq!(other_kind.position, 1);
    let _ = std::fs::remove_dir_all(&folder);
}

fn commit_row(store: &mut Store, command_id: &str, kind: &str, key: &str, record_text: &str) {
    store
        .commit(CommitRequest {
            command_id: command_id.to_string(),
            target_kind: TargetKind::Project,
            target: key.to_string(),
            target_stream: "project:seed".to_string(),
            command_name: "seed".to_string(),
            accepted_at: 1,
            status: CommandStatus::Accepted,
            error: None,
            reply_text: None,
            events: vec![NewEvent {
                event_id: format!("evt-{command_id}"),
                stream: "project:seed".to_string(),
                stream_position: 1,
                event_type: "seed".to_string(),
                occurred_at: 1,
                run_id: None,
                turn_step_id: None,
                payload: "rkm1 1 \"x\"".to_string(),
                schema_version: 1,
            }],
            read_model_changes: vec![ReadModelChange::Put {
                kind: kind.to_string(),
                key: key.to_string(),
                record_text: record_text.to_string(),
                thread_id: None,
                place: None,
            }],
            queued_actions: Vec::new(),
        })
        .expect("commit row");
}

fn put(
    kind: &str,
    key: &str,
    record_text: &str,
    thread_id: Option<&str>,
    place: Option<i64>,
) -> ReadModelChange {
    ReadModelChange::Put {
        kind: kind.to_string(),
        key: key.to_string(),
        record_text: record_text.to_string(),
        thread_id: thread_id.map(str::to_string),
        place,
    }
}

fn thread_part_changes() -> Vec<ReadModelChange> {
    vec![
        put("thread", "thread-1", "thread-one", None, None),
        put("run", "run-1", "run-one", Some("thread-1"), Some(1)),
        put(
            "attempt",
            "attempt-1",
            "attempt-one",
            Some("thread-1"),
            Some(1),
        ),
        put(
            "activity_item",
            "item-1",
            "item-one",
            Some("thread-1"),
            Some(1),
        ),
        put(
            "pending_request_mark",
            "thread-1",
            "mark-one",
            Some("thread-1"),
            Some(0),
        ),
        put("run", "run-2", "run-two", Some("thread-2"), Some(1)),
        put(
            "activity_item",
            "item-2",
            "item-two",
            Some("thread-2"),
            Some(1),
        ),
    ]
}

fn commit_thread_parts(store: &mut Store) -> i64 {
    store
        .commit(CommitRequest {
            command_id: "cmd-thread-parts".to_string(),
            target_kind: TargetKind::Thread,
            target: "thread-1".to_string(),
            target_stream: "thread:thread-1".to_string(),
            command_name: "seed".to_string(),
            accepted_at: 1,
            status: CommandStatus::Accepted,
            error: None,
            reply_text: None,
            events: vec![NewEvent {
                event_id: "evt-thread-parts".to_string(),
                stream: "thread:thread-1".to_string(),
                stream_position: 1,
                event_type: "thread.created".to_string(),
                occurred_at: 1,
                run_id: None,
                turn_step_id: None,
                payload: "rkm1 1 \"x\"".to_string(),
                schema_version: 1,
            }],
            read_model_changes: thread_part_changes(),
            queued_actions: Vec::new(),
        })
        .expect("commit thread parts")
        .outcome_sequence
}

#[test]
fn read_model_rows_snapshot_reads_selected_kinds_and_latest_sequence() {
    let (folder, path) = temp_db("rows-snapshot");
    let mut store = Store::open(&path).expect("open store");
    let empty = store
        .read_model_rows_snapshot(&["project", "thread"])
        .expect("empty snapshot");
    assert!(empty.rows.is_empty());
    assert_eq!(empty.latest_sequence, 0);
    commit_row(&mut store, "cmd-1", "project", "project-1", "rkm1 project");
    commit_row(&mut store, "cmd-2", "thread", "thread-1", "rkm1 thread");
    commit_row(&mut store, "cmd-3", "other", "other-1", "rkm1 other");
    let snapshot = store
        .read_model_rows_snapshot(&["project", "thread"])
        .expect("rows snapshot");
    assert_eq!(snapshot.latest_sequence, 3);
    assert_eq!(snapshot.rows.len(), 2);
    assert_eq!(snapshot.rows[0].kind, "project");
    assert_eq!(snapshot.rows[1].kind, "thread");
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn read_model_thread_snapshot_reads_one_thread_parts_and_position() {
    let (folder, path) = temp_db("thread-parts-snapshot");
    let mut store = Store::open(&path).expect("open store");
    let position = commit_thread_parts(&mut store);
    assert_eq!(position, 1);
    let part_kinds = ["run", "attempt", "activity_item", "pending_request_mark"];
    let snapshot = store
        .read_model_thread_snapshot("thread", "thread-1", "thread-1", &part_kinds)
        .expect("thread snapshot");
    assert_eq!(snapshot.position, position);
    assert_eq!(snapshot.row.expect("thread row").key, "thread-1");
    let mut keys: Vec<&str> = snapshot.parts.iter().map(|row| row.key.as_str()).collect();
    keys.sort_unstable();
    assert_eq!(keys, vec!["attempt-1", "item-1", "run-1", "thread-1"]);
    assert!(
        snapshot
            .parts
            .iter()
            .all(|row| row.thread_id.as_deref() == Some("thread-1"))
    );
    let missing = store
        .read_model_thread_snapshot("thread", "missing", "missing", &part_kinds)
        .expect("missing snapshot");
    assert!(missing.row.is_none());
    assert!(missing.parts.is_empty());
    assert_eq!(missing.position, position);
    let _ = std::fs::remove_dir_all(&folder);
}
