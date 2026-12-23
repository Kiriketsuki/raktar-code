use raktar_store::{CommandStatus, CommitRequest, NewEvent, ReadModelChange, Store, TargetKind};

fn temp_db(name: &str) -> (std::path::PathBuf, std::path::PathBuf) {
    let folder = std::env::temp_dir().join(format!("raktar-store-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).expect("create temp folder");
    let path = folder.join("state.db");
    (folder, path)
}

#[test]
fn read_model_snapshot_reads_rows_and_projection_position_together() {
    let (folder, path) = temp_db("snapshot");
    let mut store = Store::open(&path).expect("open store");
    let empty = store
        .read_model_snapshot(&["thread"])
        .expect("empty snapshot");
    assert!(empty.rows.is_empty());
    assert_eq!(empty.position, 0);
    let first = store
        .commit(CommitRequest {
            command_id: "cmd-1".to_string(),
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
                kind: "thread".to_string(),
                key: "thread-1".to_string(),
                record_text: "rkm1 1 \"record\"".to_string(),
            }],
            queued_actions: Vec::new(),
        })
        .expect("commit first");
    assert_eq!(first.outcome_sequence, 1);
    let snapshot = store.read_model_snapshot(&["thread"]).expect("snapshot");
    assert_eq!(snapshot.position, 1);
    assert_eq!(snapshot.rows.len(), 1);
    assert_eq!(snapshot.rows[0].kind, "thread");
    assert_eq!(snapshot.rows[0].key, "thread-1");
    assert_eq!(snapshot.rows[0].record_text, "rkm1 1 \"record\"");
    let other_kind = store
        .read_model_snapshot(&["request"])
        .expect("other kind snapshot");
    assert!(other_kind.rows.is_empty());
    assert_eq!(other_kind.position, 1);
    let _ = std::fs::remove_dir_all(&folder);
}
