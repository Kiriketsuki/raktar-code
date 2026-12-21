use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use raktar_store::{
    ActionRecord, ActionStatus, CommandStatus, CommitRequest, ErrorKind, EventFilter, NewEvent,
    ReadModelChange, Store, StoreOptions, StoredEvent, TargetKind,
};

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

struct TempFolder {
    path: PathBuf,
}

impl TempFolder {
    fn new(name: &str) -> Self {
        let unique = format!(
            "raktar-store-test-{name}-{}-{}",
            std::process::id(),
            NEXT_ID.fetch_add(1, Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(unique);
        fs::create_dir_all(&path).expect("create temp folder");
        Self { path }
    }
    fn db_path(&self) -> PathBuf {
        self.path.join("state.db")
    }
}

impl Drop for TempFolder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn ev(id: &str, stream: &str, pos: i64, kind: &str, payload: &str) -> NewEvent {
    NewEvent {
        event_id: id.into(),
        stream: stream.into(),
        stream_position: pos,
        event_type: kind.into(),
        occurred_at: 1_000 + pos,
        run_id: None,
        node_id: None,
        payload: payload.into(),
        schema_version: 7,
    }
}

fn cmd(command_id: &str, target_kind: TargetKind, target: &str) -> CommitRequest {
    CommitRequest {
        command_id: command_id.into(),
        target_kind,
        target: target.into(),
        target_stream: target.into(),
        command_name: "test.command".into(),
        accepted_at: 42,
        status: CommandStatus::Accepted,
        error: None,
        reply_text: Some(format!("reply-{command_id}")),
        events: Vec::new(),
        read_model_changes: Vec::new(),
        queued_actions: Vec::new(),
    }
}

fn rejected(command_id: &str, target_kind: TargetKind, target: &str, error: &str) -> CommitRequest {
    let mut request = cmd(command_id, target_kind, target);
    request.status = CommandStatus::Rejected;
    request.error = Some(error.into());
    request.reply_text = None;
    request
}

fn put(kind: &str, key: &str, text: &str) -> ReadModelChange {
    ReadModelChange::Put {
        kind: kind.into(),
        key: key.into(),
        record_text: text.into(),
    }
}

fn delete(kind: &str, key: &str) -> ReadModelChange {
    ReadModelChange::Delete {
        kind: kind.into(),
        key: key.into(),
    }
}

fn queued_action(action_id: &str, command_id: &str, thread_id: &str, kind: &str) -> ActionRecord {
    ActionRecord {
        action_id: action_id.into(),
        command_id: command_id.into(),
        thread_id: thread_id.into(),
        kind: kind.into(),
        request_body: "rkm1 1 {}".into(),
        status: ActionStatus::Pending,
        attempt_count: 0,
        available_at: 1_000,
        owner: None,
        created_at: 1_000,
        updated_at: 1_000,
        completed_at: None,
        last_error: None,
    }
}

fn seqs(store: &Store, filter: &EventFilter) -> Vec<i64> {
    event_seqs(&store.read_events(filter).expect("read events"))
}

fn event_seqs(events: &[StoredEvent]) -> Vec<i64> {
    events.iter().map(|item| item.seq).collect()
}

fn ef(
    start: i64,
    end: Option<i64>,
    stream: Option<&str>,
    event_type: Option<&str>,
    command_id: Option<&str>,
    limit: Option<u32>,
) -> EventFilter {
    EventFilter {
        start,
        end,
        stream: stream.map(str::to_string),
        event_type: event_type.map(str::to_string),
        command_id: command_id.map(str::to_string),
        limit,
    }
}

fn base_commit(store: &mut Store, command_id: &str, target: &str, id: &str) {
    let mut request = cmd(command_id, TargetKind::Thread, target);
    request.events = vec![ev(id, target, 1, "created", "base")];
    store.commit(request).expect("base commit");
}

#[test]
fn a1_commit_survives_close_and_reopen() {
    let folder = TempFolder::new("a1");
    let path = folder.db_path();
    {
        let mut store = Store::open(&path).expect("open");
        assert_eq!(store.schema_version(), 3);
        let mut request = cmd("cmd-1", TargetKind::Thread, "t1");
        request.events = vec![
            ev("e1", "t1", 1, "created", "one"),
            ev("e2", "t1", 2, "renamed", "two"),
        ];
        request.read_model_changes = vec![put("threads", "t1", "record-t1")];
        let result = store.commit(request).expect("commit");
        assert!(!result.repeat);
        assert_eq!(result.result_sequence, 2);
    }
    assert_eq!(fs::read_dir(&folder.path).expect("folder").count(), 1);

    let store = Store::open(&path).expect("reopen");
    assert_eq!(store.latest_sequence().expect("latest"), 2);
    let events = store.read_events(&EventFilter::default()).expect("events");
    assert_eq!(event_seqs(&events), vec![1, 2]);
    assert_eq!(events[0].payload, "one");
    assert_eq!(events[1].payload, "two");
    assert_eq!(store.read_model_rows("threads").expect("rows").len(), 1);
    let record = store
        .command_record("cmd-1")
        .expect("record")
        .expect("stored");
    assert_eq!(record.status, CommandStatus::Accepted);
    assert_eq!(record.reply_text.as_deref(), Some("reply-cmd-1"));
    assert_eq!(store.projection_position().expect("position"), 2);
}

#[test]
fn a2_commit_failures_and_error_kinds() {
    // A failed commit leaves no row behind. A duplicate event id fails here.
    let folder = TempFolder::new("a2-failed");
    let mut store = Store::open(folder.db_path()).expect("open");
    base_commit(&mut store, "cmd-base", "t1", "e-shared");
    let mut failing = cmd("cmd-fail", TargetKind::Thread, "t1");
    failing.events = vec![
        ev("e-new", "t1", 2, "added", "new"),
        ev("e-shared", "t1", 3, "added", "dup"),
    ];
    failing.read_model_changes = vec![
        put("threads", "t2", "rollback"),
        put("runs", "r1", "rollback"),
    ];
    assert_eq!(
        store.commit(failing).expect_err("fail").kind(),
        ErrorKind::Conflict
    );
    assert_eq!(store.latest_sequence().expect("latest"), 1);
    assert_eq!(seqs(&store, &EventFilter::default()), vec![1]);
    assert_eq!(store.command_record("cmd-fail").expect("record"), None);
    assert!(
        store
            .read_model_rows("threads")
            .expect("threads")
            .is_empty()
    );
    assert!(store.read_model_rows("runs").expect("runs").is_empty());
    assert_eq!(store.projection_position().expect("position"), 1);
    let mut retry = cmd("cmd-fail", TargetKind::Thread, "t1");
    retry.events = vec![ev("e-after", "t1", 2, "added", "after")];
    assert_eq!(store.commit(retry).expect("retry").result_sequence, 2);
    drop(store);
    // A failure after events, command record and read model rows leaves no row.
    let late_folder = TempFolder::new("a2-late");
    let late_path = late_folder.db_path();
    drop(Store::open(&late_path).expect("create schema"));
    let raw = rusqlite::Connection::open(&late_path).expect("raw open");
    raw.execute_batch(
        "CREATE TRIGGER f BEFORE UPDATE ON projection_state BEGIN SELECT RAISE(ABORT,'x'); END;",
    )
    .expect("trigger");
    drop(raw);
    let mut store = Store::open(&late_path).expect("open");
    let mut late = cmd("cmd-fail-late", TargetKind::Thread, "t1");
    late.events = vec![ev("e1", "t1", 1, "created", "payload")];
    late.read_model_changes = vec![put("threads", "t1", "rollback")];
    assert_eq!(
        store.commit(late).expect_err("late").kind(),
        ErrorKind::Conflict
    );
    assert_eq!(store.latest_sequence().expect("latest"), 0);
    assert!(seqs(&store, &EventFilter::default()).is_empty());
    assert_eq!(store.command_record("cmd-fail-late").expect("record"), None);
    assert!(store.read_model_rows("threads").expect("rows").is_empty());
    assert_eq!(store.projection_position().expect("position"), 0);
    drop(store);
    // Busy wait uses the constructor option and returns busy with no state change.
    assert_eq!(StoreOptions::default().busy_timeout, Duration::from_secs(5));
    let busy_folder = TempFolder::new("a2-busy");
    let busy_path = busy_folder.db_path();
    let options = StoreOptions {
        busy_timeout: Duration::from_millis(100),
    };
    let mut store = Store::open_with_options(&busy_path, options).expect("open");
    base_commit(&mut store, "cmd-base", "t1", "e-base");
    let blocker = rusqlite::Connection::open(&busy_path).expect("blocker");
    blocker.execute_batch("BEGIN IMMEDIATE").expect("lock");
    let mut busy = cmd("cmd-busy", TargetKind::Thread, "t1");
    busy.events = vec![ev("e-busy", "t1", 2, "added", "busy")];
    busy.read_model_changes = vec![put("threads", "t9", "rollback")];
    assert_eq!(
        store.commit(busy).expect_err("busy").kind(),
        ErrorKind::Busy
    );
    blocker.execute_batch("ROLLBACK").expect("unlock");
    drop(blocker);
    assert_eq!(store.latest_sequence().expect("latest"), 1);
    assert_eq!(store.command_record("cmd-busy").expect("record"), None);
    assert!(store.read_model_rows("threads").expect("rows").is_empty());
    drop(store);
    // A read-only file fails the commit with read-only and keeps the old state.
    let ro_folder = TempFolder::new("a2-readonly");
    let ro_path = ro_folder.db_path();
    {
        let mut store = Store::open(&ro_path).expect("open");
        base_commit(&mut store, "cmd-base", "t1", "e-base");
    }
    let original = fs::metadata(&ro_path).expect("metadata").permissions();
    let mut readonly = original.clone();
    readonly.set_readonly(true);
    fs::set_permissions(&ro_path, readonly).expect("read-only");
    let mut store = Store::open(&ro_path).expect("read-only open");
    let mut blocked = cmd("cmd-readonly", TargetKind::Thread, "t1");
    blocked.events = vec![ev("e-ro", "t1", 2, "added", "ro")];
    blocked.read_model_changes = vec![put("threads", "t9", "rollback")];
    assert_eq!(
        store.commit(blocked).expect_err("read-only").kind(),
        ErrorKind::ReadOnly
    );
    drop(store);
    fs::set_permissions(&ro_path, original).expect("restore");
    let store = Store::open(&ro_path).expect("reopen");
    assert_eq!(store.latest_sequence().expect("latest"), 1);
    assert_eq!(store.command_record("cmd-readonly").expect("record"), None);
    assert!(store.read_model_rows("threads").expect("rows").is_empty());
    drop(store);
    // An unopenable path returns io. A bad stored enum value returns corrupt row.
    let io_folder = TempFolder::new("a2-io");
    let missing = io_folder.path.join("absent").join("state.db");
    assert_eq!(Store::open(missing).expect_err("io").kind(), ErrorKind::Io);
    let corrupt_folder = TempFolder::new("a2-corrupt");
    let corrupt_path = corrupt_folder.db_path();
    {
        let mut store = Store::open(&corrupt_path).expect("open");
        base_commit(&mut store, "cmd-base", "t1", "e-base");
    }
    let raw = rusqlite::Connection::open(&corrupt_path).expect("raw open");
    raw.execute_batch(
        "PRAGMA ignore_check_constraints = ON; UPDATE command_records SET status = 'x' WHERE command_id = 'cmd-base';",
    )
    .expect("corrupt status");
    drop(raw);
    let store = Store::open(&corrupt_path).expect("reopen");
    let error = store.command_record("cmd-base").expect_err("corrupt");
    assert_eq!(error.kind(), ErrorKind::CorruptRow);
}

#[test]
fn a3_event_log_order_and_fields() {
    let folder = TempFolder::new("a3");
    let mut store = Store::open(folder.db_path()).expect("open");
    let mut thread = cmd("cmd-thread", TargetKind::Thread, "t1");
    let mut first = ev("e1", "thread:t1", 1, "created", "raw payload one");
    first.run_id = Some("run-1".into());
    first.node_id = Some("node-1".into());
    first.schema_version = 3;
    let mut second = ev("e2", "thread:t1", 2, "added", "not json {{{");
    second.occurred_at = 2222;
    thread.events = vec![first, second];
    let thread_result = store.commit(thread).expect("thread commit");
    assert_eq!(event_seqs(&thread_result.events), vec![1, 2]);
    let mut project = cmd("cmd-project", TargetKind::Project, "p1");
    project.events = vec![ev("e3", "project:p1", 1, "created", "opaque project text")];
    project.read_model_changes = vec![put("projects", "p1", "opaque record")];
    let project_result = store.commit(project).expect("project commit");
    assert!(project_result.events.is_empty());
    assert_eq!(project_result.result_sequence, 3);

    let events = store.read_events(&EventFilter::default()).expect("events");
    assert_eq!(event_seqs(&events), vec![1, 2, 3]);
    let one = &events[0];
    assert_eq!(one.event_id, "e1");
    assert_eq!(one.command_id.as_deref(), Some("cmd-thread"));
    assert_eq!((one.stream.as_str(), one.stream_position), ("thread:t1", 1));
    assert_eq!(one.event_type, "created");
    assert_eq!(one.occurred_at, 1001);
    assert_eq!(one.run_id.as_deref(), Some("run-1"));
    assert_eq!(one.node_id.as_deref(), Some("node-1"));
    assert_eq!(one.payload, "raw payload one");
    assert_eq!(one.schema_version, 3);
    let two = &events[1];
    assert_eq!(
        (two.stream_position, two.payload.as_str()),
        (2, "not json {{{")
    );
    assert_eq!(
        (two.run_id.as_deref(), two.node_id.as_deref()),
        (None, None)
    );
    assert_eq!(two.occurred_at, 2222);
    let three = &events[2];
    assert_eq!(three.event_id, "e3");
    assert_eq!(three.command_id.as_deref(), Some("cmd-project"));
    assert_eq!(
        (three.stream.as_str(), three.stream_position),
        ("project:p1", 1)
    );
    assert_eq!(three.event_type, "created");
    assert_eq!(three.payload, "opaque project text");
    assert_eq!(store.latest_sequence().expect("latest"), 3);
    assert_eq!(store.latest_stream_sequence("thread:t1").expect("t1"), 2);
    assert_eq!(store.latest_stream_sequence("project:p1").expect("p1"), 3);
}

#[test]
fn a4_empty_log_filters_and_latest_sequences() {
    let folder = TempFolder::new("a4");
    let mut store = Store::open(folder.db_path()).expect("open");
    assert!(seqs(&store, &EventFilter::default()).is_empty());
    assert_eq!(store.latest_sequence().expect("latest"), 0);
    assert_eq!(store.latest_stream_sequence("t1").expect("stream"), 0);

    let mut cmd1 = cmd("cmd-1", TargetKind::Thread, "t1");
    cmd1.events = vec![
        ev("e1", "t1", 1, "created", "one"),
        ev("e2", "t1", 2, "added", "two"),
    ];
    store.commit(cmd1).expect("cmd1");
    let mut cmd2 = cmd("cmd-2", TargetKind::Thread, "t2");
    cmd2.events = vec![ev("e3", "t2", 1, "added", "three")];
    store.commit(cmd2).expect("cmd2");
    let mut cmd3 = cmd("cmd-3", TargetKind::Project, "p1");
    cmd3.events = vec![ev("e4", "p1", 1, "updated", "four")];
    store.commit(cmd3).expect("cmd3");

    assert_eq!(seqs(&store, &EventFilter::default()), vec![1, 2, 3, 4]);
    let cases = [
        (ef(0, Some(2), None, None, None, None), vec![1, 2]),
        (ef(2, None, None, None, None, None), vec![3, 4]),
        (ef(2, Some(3), None, None, None, None), vec![3]),
        (ef(0, None, Some("t1"), None, None, None), vec![1, 2]),
        (ef(0, None, None, Some("added"), None, None), vec![2, 3]),
        (ef(0, None, None, None, Some("cmd-1"), None), vec![1, 2]),
        (ef(0, None, Some("t1"), Some("added"), None, None), vec![2]),
        (ef(0, None, None, None, None, Some(2)), vec![1, 2]),
        (ef(4, None, None, None, None, None), Vec::new()),
        (ef(9, None, None, None, None, None), Vec::new()),
    ];
    for (filter, expected) in &cases {
        assert_eq!(seqs(&store, filter), *expected, "filter {filter:?}");
    }
    assert_eq!(store.latest_sequence().expect("latest"), 4);
    assert_eq!(store.latest_stream_sequence("t1").expect("t1"), 2);
    assert_eq!(store.latest_stream_sequence("t2").expect("t2"), 3);
}

#[test]
fn a7_repeat_command_returns_record_reply_and_events() {
    let folder = TempFolder::new("a7");
    let path = folder.db_path();
    let mut store = Store::open(&path).expect("open");
    let mut first = cmd("cmd-repeat", TargetKind::Thread, "t1");
    first.events = vec![
        ev("e1", "t1", 1, "created", "one"),
        ev("e2", "t1", 2, "added", "two"),
    ];
    first.read_model_changes = vec![put("threads", "t1", "record-t1")];
    first.reply_text = Some("stored reply".into());
    let original = store.commit(first.clone()).expect("first");
    let repeated = store.commit(first.clone()).expect("repeat");
    assert!(repeated.repeat);
    assert_eq!(repeated.command_record, original.command_record);
    assert_eq!(repeated.result_sequence, 2);
    assert_eq!(event_seqs(&repeated.events), vec![1, 2]);
    assert_eq!(
        repeated.command_record.reply_text.as_deref(),
        Some("stored reply")
    );
    assert_eq!(store.latest_sequence().expect("latest"), 2);
    assert_eq!(store.read_model_rows("threads").expect("rows").len(), 1);
    drop(store);

    let mut store = Store::open(&path).expect("reopen");
    let after_restart = store.commit(first).expect("repeat after restart");
    assert!(after_restart.repeat);
    assert_eq!(after_restart.command_record, original.command_record);
    assert_eq!(after_restart.events.len(), 2);
    let mut other_thread = cmd("cmd-repeat", TargetKind::Thread, "t2");
    other_thread.events = vec![ev("e3", "t2", 1, "created", "three")];
    let conflict = store.commit(other_thread).expect_err("thread conflict");
    assert_eq!(conflict.kind(), ErrorKind::Conflict);
    let mut other_kind = cmd("cmd-repeat", TargetKind::Project, "t1");
    other_kind.events = vec![ev("e4", "t1", 1, "created", "four")];
    let conflict = store.commit(other_kind).expect_err("kind conflict");
    assert_eq!(conflict.kind(), ErrorKind::Conflict);
    assert_eq!(store.latest_sequence().expect("latest"), 2);
    assert_eq!(seqs(&store, &EventFilter::default()), vec![1, 2]);
}

#[test]
fn a8_rejected_command_repeats_and_conflicts() {
    let folder = TempFolder::new("a8");
    let path = folder.db_path();
    let mut store = Store::open(&path).expect("open");
    base_commit(&mut store, "cmd-base", "t1", "e-base");
    let rejected_request = rejected("cmd-reject", TargetKind::Thread, "t1", "limit");
    let first = store
        .commit(rejected_request.clone())
        .expect("rejected commit");
    assert_eq!(first.result_sequence, 1);
    assert!(first.events.is_empty());
    assert_eq!(first.command_record.status, CommandStatus::Rejected);
    assert_eq!(first.command_record.error.as_deref(), Some("limit"));
    assert_eq!(store.latest_sequence().expect("latest"), 1);
    assert_eq!(store.projection_position().expect("position"), 1);
    let repeated = store
        .commit(rejected_request.clone())
        .expect("repeat rejection");
    assert!(repeated.repeat);
    assert_eq!(repeated.command_record, first.command_record);
    assert_eq!(repeated.result_sequence, 1);
    assert!(repeated.events.is_empty());
    drop(store);

    let mut store = Store::open(&path).expect("reopen");
    let after_restart = store
        .commit(rejected_request)
        .expect("rejection after restart");
    assert!(after_restart.repeat);
    assert_eq!(after_restart.command_record, first.command_record);
    assert_eq!(after_restart.result_sequence, 1);
    let stored = store
        .command_record("cmd-reject")
        .expect("record")
        .expect("stored");
    assert_eq!(stored.error.as_deref(), Some("limit"));
    let other_kind = rejected("cmd-reject", TargetKind::Project, "p1", "other");
    assert_eq!(
        store.commit(other_kind).expect_err("kind").kind(),
        ErrorKind::Conflict
    );
    let other_thread = rejected("cmd-reject", TargetKind::Thread, "t2", "other");
    assert_eq!(
        store.commit(other_thread).expect_err("thread").kind(),
        ErrorKind::Conflict
    );
    assert_eq!(store.latest_sequence().expect("latest"), 1);
}

#[test]
fn a16_project_commit_repeat_returns_no_events() {
    let folder = TempFolder::new("a16");
    let mut store = Store::open(folder.db_path()).expect("open");
    let mut project = cmd("cmd-project", TargetKind::Project, "p1");
    project.events = vec![ev("e1", "p1", 1, "created", "payload")];
    project.read_model_changes = vec![put("projects", "p1", "record")];
    project.reply_text = Some("reply".into());
    let original = store.commit(project.clone()).expect("project commit");
    assert!(original.events.is_empty());
    assert_eq!(original.result_sequence, 1);
    let repeated = store.commit(project).expect("repeat project commit");
    assert!(repeated.repeat);
    assert!(repeated.events.is_empty());
    assert_eq!(repeated.result_sequence, 1);
    assert_eq!(repeated.command_record, original.command_record);
    assert_eq!(repeated.command_record.reply_text.as_deref(), Some("reply"));
    assert_eq!(seqs(&store, &EventFilter::default()), vec![1]);
}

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

#[test]
fn a18_projection_position_and_read_models() {
    let folder = TempFolder::new("a18");
    let mut store = Store::open(folder.db_path()).expect("open");
    assert_eq!(store.projection_position().expect("pos"), 0);

    let mut project = cmd("cmd-project-1", TargetKind::Project, "p1");
    project.events = vec![ev("e1", "p1", 1, "created", "one")];
    project.read_model_changes = vec![put("projects", "p1", "r1")];
    store.commit(project).expect("project commit");
    assert_eq!(store.projection_position().expect("pos"), 0);
    assert_eq!(
        store.read_model_row("projects", "p1").expect("row"),
        Some("r1".into())
    );

    let mut thread = cmd("cmd-thread-1", TargetKind::Thread, "t1");
    thread.events = vec![
        ev("e2", "t1", 1, "created", "two"),
        ev("e3", "t1", 2, "added", "three"),
    ];
    thread.read_model_changes = vec![
        put("threads", "t2", "r2"),
        put("threads", "t1", "r1"),
        put("runs", "r1", "run"),
    ];
    store.commit(thread).expect("thread commit");
    assert_eq!(store.projection_position().expect("pos"), 3);
    let rows = store.read_model_rows("threads").expect("thread rows");
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].key, "t1");
    assert_eq!(rows[0].record_text, "r1");
    assert_eq!(rows[1].key, "t2");
    assert_eq!(rows[1].record_text, "r2");
    assert_eq!(
        store.read_model_row("threads", "missing").expect("row"),
        None
    );

    let mut project_two = cmd("cmd-project-2", TargetKind::Project, "p2");
    project_two.events = vec![ev("e4", "p2", 1, "created", "four")];
    project_two.read_model_changes = vec![put("projects", "p2", "r2")];
    store.commit(project_two).expect("project commit two");
    assert_eq!(store.projection_position().expect("pos"), 3);

    let mut update = cmd("cmd-thread-2", TargetKind::Thread, "t1");
    update.events = vec![ev("e5", "t1", 3, "renamed", "five")];
    update.read_model_changes = vec![
        put("threads", "t1", "r1b"),
        delete("threads", "t2"),
        delete("threads", "absent"),
    ];
    store.commit(update).expect("thread update");
    assert_eq!(store.projection_position().expect("pos"), 5);
    let rows = store.read_model_rows("threads").expect("thread rows");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].key, "t1");
    assert_eq!(rows[0].record_text, "r1b");
    assert_eq!(store.read_model_rows("runs").expect("runs").len(), 1);

    let mut no_event = cmd("cmd-thread-3", TargetKind::Thread, "t1");
    no_event.read_model_changes = vec![put("threads", "t1", "r1c")];
    let result = store.commit(no_event).expect("no-event commit");
    assert_eq!(result.result_sequence, 5);
    assert_eq!(store.projection_position().expect("pos"), 5);
    assert_eq!(
        store.read_model_row("threads", "t1").expect("row"),
        Some("r1c".into())
    );
}

#[test]
fn a9_queued_action_dedupe_and_fields_survive_restart() {
    let folder = TempFolder::new("a9-actions");
    let path = folder.db_path();
    let original = queued_action("act-1", "cmd-1", "t1", "test.kind");
    {
        let mut store = Store::open(&path).expect("open");
        let mut first = cmd("cmd-1", TargetKind::Thread, "t1");
        first.events = vec![ev("e1", "t1", 1, "created", "one")];
        first.queued_actions = vec![original.clone()];
        let queued = store.commit(first).expect("queue action");
        assert_eq!(queued.queued_actions.len(), 1);
        let duplicate = queued_action("act-1", "cmd-2", "t1", "test.other");
        let mut second = cmd("cmd-2", TargetKind::Thread, "t1");
        second.queued_actions = vec![duplicate];
        let ignored = store.commit(second).expect("duplicate action");
        assert!(ignored.queued_actions.is_empty());
        assert_eq!(store.actions().expect("actions").len(), 1);
        let mut changed = original.clone();
        changed.status = ActionStatus::Running;
        changed.attempt_count = 2;
        changed.owner = Some("worker-1".into());
        changed.updated_at = 1_200;
        changed.last_error = Some("earlier failure".into());
        store.save_action(&changed).expect("save action");
    }
    let store = Store::open(&path).expect("reopen");
    let rows = store.actions().expect("actions");
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!(row.command_id, "cmd-1");
    assert_eq!(row.kind, "test.kind");
    assert_eq!(row.status, ActionStatus::Running);
    assert_eq!(row.attempt_count, 2);
    assert_eq!(row.owner.as_deref(), Some("worker-1"));
    assert_eq!(row.last_error.as_deref(), Some("earlier failure"));
    assert_eq!(row.updated_at, 1_200);
    assert_eq!(row.created_at, 1_000);
}

#[test]
fn a10_thread_action_rows_read_back() {
    let folder = TempFolder::new("a10-actions");
    let mut store = Store::open(folder.db_path()).expect("open");
    let mut steer = queued_action("steer", "cmd-1", "t1", "test.steer");
    steer.created_at = 1_000;
    let mut other = queued_action("other", "cmd-2", "t1", "test.ordinary");
    other.created_at = 1_001;
    let mut stop = queued_action("stop", "cmd-3", "t1", "test.stop");
    stop.created_at = 1_002;
    let mut request = cmd("cmd-1", TargetKind::Thread, "t1");
    request.queued_actions = vec![steer, other, stop];
    store.commit(request).expect("queue actions");
    let other_request = cmd("cmd-2", TargetKind::Project, "p1");
    store.commit(other_request).expect("project commit");
    let rows = store.actions_for_thread("t1").expect("thread actions");
    let ids: Vec<&str> = rows.iter().map(|row| row.action_id.as_str()).collect();
    assert_eq!(ids, vec!["steer", "other", "stop"]);
    assert_eq!(store.actions_for_thread("t2").expect("empty"), Vec::new());
}

#[test]
fn a11_action_retry_and_attempt_fields_persist() {
    let folder = TempFolder::new("a11-actions");
    let path = folder.db_path();
    let mut store = Store::open(&path).expect("open");
    let mut row = queued_action("act-1", "cmd-1", "t1", "test.fail");
    let mut request = cmd("cmd-1", TargetKind::Thread, "t1");
    request.queued_actions = vec![row.clone()];
    store.commit(request).expect("queue");
    row.status = ActionStatus::Pending;
    row.attempt_count = 5;
    row.available_at = 9_000;
    row.updated_at = 8_900;
    row.last_error = Some("fifth failure".into());
    store.save_action(&row).expect("save retry");
    drop(store);
    let store = Store::open(&path).expect("reopen");
    let stored = store.action("act-1").expect("read").expect("stored");
    assert_eq!(stored.status, ActionStatus::Pending);
    assert_eq!(stored.attempt_count, 5);
    assert_eq!(stored.available_at, 9_000);
    assert_eq!(stored.last_error.as_deref(), Some("fifth failure"));
}

#[test]
fn a12_cancelled_action_fields_persist() {
    let folder = TempFolder::new("a12-actions");
    let mut store = Store::open(folder.db_path()).expect("open");
    let mut row = queued_action("act-1", "cmd-1", "t1", "test.ordinary");
    let mut request = cmd("cmd-1", TargetKind::Thread, "t1");
    request.queued_actions = vec![row.clone()];
    store.commit(request).expect("queue");
    row.status = ActionStatus::Cancelled;
    row.owner = None;
    row.completed_at = Some(2_000);
    row.updated_at = 2_000;
    row.last_error = Some("user cancelled".into());
    store.save_action(&row).expect("save cancelled");
    let stored = store.action("act-1").expect("read").expect("stored");
    assert_eq!(stored.status, ActionStatus::Cancelled);
    assert_eq!(stored.completed_at, Some(2_000));
    assert_eq!(stored.last_error.as_deref(), Some("user cancelled"));
}

#[test]
fn a13_running_action_rows_survive_restart() {
    let folder = TempFolder::new("a13-actions");
    let path = folder.db_path();
    let mut row = queued_action("act-run", "cmd-1", "t1", "test.repeatable");
    {
        let mut store = Store::open(&path).expect("open");
        let mut request = cmd("cmd-1", TargetKind::Thread, "t1");
        request.queued_actions = vec![row.clone()];
        store.commit(request).expect("queue");
        row.status = ActionStatus::Running;
        row.owner = Some("old-worker".into());
        row.attempt_count = 1;
        row.updated_at = 1_100;
        store.save_action(&row).expect("save running");
    }
    let store = Store::open(&path).expect("reopen");
    let stored = store.action("act-run").expect("read").expect("stored");
    assert_eq!(stored.status, ActionStatus::Running);
    assert_eq!(stored.owner.as_deref(), Some("old-worker"));
    assert_eq!(stored.attempt_count, 1);
}

#[test]
fn a14_unknown_action_kind_row_is_stored_as_text() {
    let folder = TempFolder::new("a14-actions");
    let mut store = Store::open(folder.db_path()).expect("open");
    let row = queued_action("act-unknown", "cmd-1", "t1", "test.unknown");
    let mut request = cmd("cmd-1", TargetKind::Thread, "t1");
    request.queued_actions = vec![row];
    store.commit(request).expect("queue unknown");
    let stored = store.action("act-unknown").expect("read").expect("stored");
    assert_eq!(stored.kind, "test.unknown");
    assert_eq!(stored.status, ActionStatus::Pending);
}

#[test]
fn failed_commit_leaves_no_action_row_and_missing_save_is_an_error() {
    let folder = TempFolder::new("action-rollback");
    let mut store = Store::open(folder.db_path()).expect("open");
    base_commit(&mut store, "cmd-base", "t1", "e-shared");
    let mut failing = cmd("cmd-fail", TargetKind::Thread, "t1");
    failing.events = vec![ev("e-shared", "t1", 2, "added", "dup")];
    failing.queued_actions = vec![queued_action("act-fail", "cmd-fail", "t1", "test.kind")];
    assert_eq!(
        store.commit(failing).expect_err("fail").kind(),
        ErrorKind::Conflict
    );
    assert_eq!(store.action("act-fail").expect("read"), None);
    let missing = queued_action("act-missing", "cmd", "t1", "test.kind");
    assert_eq!(
        store.save_action(&missing).expect_err("missing").kind(),
        ErrorKind::Conflict
    );
}
