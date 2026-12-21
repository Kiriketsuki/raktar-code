use raktar_store::{ActionStatus, ErrorKind, Store, TargetKind};

use crate::common::{TempFolder, base_commit, cmd, ev, queued_action};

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
