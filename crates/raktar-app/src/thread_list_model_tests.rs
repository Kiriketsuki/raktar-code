use super::*;
use crate::catalog_data::{PendingRequestRow, PresentedRunRow, ServerVisitTime};

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_second(1_800_000_000 + seconds).expect("timestamp")
}

fn row(id: &str, project: &str) -> ThreadRow {
    ThreadRow {
        thread_id: id.to_string(),
        project_id: project.to_string(),
        title: id.to_string(),
        created_at: Some(at(100)),
        updated_at: Some(at(100)),
        ..Default::default()
    }
}

fn run(status: &str, started: Option<i64>, completed: Option<i64>) -> PresentedRunRow {
    PresentedRunRow {
        run_id: format!("run-{status}"),
        status: status.to_string(),
        requested_at: Some(at(90)),
        started_at: started.map(at),
        completed_at: completed.map(at),
    }
}

fn pending() -> PendingRequestRow {
    PendingRequestRow {
        request_id: "r1".to_string(),
        kind: "command".to_string(),
        created_at: Some(at(110)),
    }
}

fn list(
    rows: &[ThreadRow],
    connection: ConnectionState,
    open: Option<&str>,
    saved: &BTreeMap<String, i64>,
    now: i64,
) -> ThreadList {
    let empty_drafts = BTreeSet::new();
    build_thread_list(ThreadListInput {
        rows,
        connection,
        open_thread: open,
        saved_visits: saved,
        draft_threads: &empty_drafts,
        now: at(now),
    })
}

#[test]
fn v3_b1_a1_active_threads_of_every_project_and_no_retired() {
    let mut retired = row("retired", "p1");
    retired.retired = true;
    retired.created_at = Some(at(800));
    let active = row("active", "p1");
    let saved = BTreeMap::new();
    let result = list(
        &[active.clone(), retired],
        ConnectionState::Connected,
        None,
        &saved,
        100,
    );
    assert_eq!(result.rows.len(), 1);
    assert_eq!(result.rows[0].thread_id, "active");
    let other = row("other", "p2");
    let result = list(
        &[active, other],
        ConnectionState::Connected,
        None,
        &saved,
        100,
    );
    assert_eq!(result.rows.len(), 2);
    let empty_drafts = BTreeSet::new();
    let empty = build_thread_list(ThreadListInput {
        rows: &[],
        connection: ConnectionState::Connected,
        open_thread: None,
        saved_visits: &saved,
        draft_threads: &empty_drafts,
        now: at(100),
    });
    assert!(empty.rows.is_empty());
}

#[test]
fn v4_thread_list_key_changes_for_each_input() {
    let rows = Arc::new(vec![row("t1", "p1")]);
    let base = ThreadListKey {
        rows: Arc::clone(&rows),
        connection: ConnectionState::Connected,
        open_thread: Some("t1".to_string()),
        visits_revision: 1,
        tick_revision: 1,
        drafts_revision: 1,
        thread_texts_revision: 1,
    };
    assert_eq!(base, base.clone());
    let mut changed = base.clone();
    changed.rows = Arc::new(rows.as_ref().clone());
    assert_ne!(base, changed);
    let mut changed = base.clone();
    changed.connection = ConnectionState::Reconnecting;
    assert_ne!(base, changed);
    let mut changed = base.clone();
    changed.open_thread = Some("t2".to_string());
    assert_ne!(base, changed);
    let mut changed = base.clone();
    changed.visits_revision = 2;
    assert_ne!(base, changed);
    let changed = ThreadListKey {
        tick_revision: 2,
        ..base.clone()
    };
    assert_ne!(base, changed);
    let changed = ThreadListKey {
        drafts_revision: 2,
        ..base.clone()
    };
    assert_ne!(base, changed);
    let changed = ThreadListKey {
        thread_texts_revision: 2,
        ..base.clone()
    };
    assert_ne!(base, changed);
}

#[test]
fn server_visit_time_goes_back_and_row_is_unread() {
    let mut row = row("newest", "p1");
    row.presented_run = Some(run(STATUS_FAILED, Some(100), Some(160)));
    let mut saved = BTreeMap::new();
    saved.insert("newest".to_string(), at(200).as_millisecond());
    row.last_visited_at = ServerVisitTime::Value(Some(at(170)));
    let last_visit = effective_last_visit(&row, &saved);
    assert_eq!(last_visit, Some(at(170)));
    assert_eq!(
        unread_state(row.presented_run.as_ref(), last_visit),
        UnreadState::None
    );
    row.last_visited_at = ServerVisitTime::Value(Some(at(150)));
    let last_visit = effective_last_visit(&row, &saved);
    assert_eq!(last_visit, Some(at(150)));
    assert_eq!(
        unread_state(row.presented_run.as_ref(), last_visit),
        UnreadState::Failure
    );
}

#[test]
fn server_null_visit_time_has_no_saved_fallback() {
    let mut row = row("newest", "p1");
    row.presented_run = Some(run(STATUS_FAILED, Some(100), Some(160)));
    let mut saved = BTreeMap::new();
    saved.insert("newest".to_string(), at(200).as_millisecond());
    row.last_visited_at = ServerVisitTime::Value(None);
    let last_visit = effective_last_visit(&row, &saved);
    assert_eq!(last_visit, None);
    assert_eq!(
        unread_state(row.presented_run.as_ref(), last_visit),
        UnreadState::Failure
    );
    row.last_visited_at = ServerVisitTime::Absent;
    let last_visit = effective_last_visit(&row, &saved);
    assert_eq!(last_visit, Some(at(200)));
}

#[test]
fn b3_b36_a2_sort_uses_later_of_creation_and_revival_then_id() {
    let mut old = row("t2", "p1");
    old.created_at = Some(at(100));
    old.revived_at = Some(at(500));
    let mut new = row("newest", "p1");
    new.created_at = Some(at(400));
    let mut tie_b = row("b", "p1");
    tie_b.created_at = Some(at(400));
    let tie_a = {
        let mut value = row("a", "p1");
        value.created_at = Some(at(400));
        value
    };
    let saved = BTreeMap::new();
    let result = list(
        &[old, new, tie_b, tie_a],
        ConnectionState::Connected,
        None,
        &saved,
        600,
    );
    let ids: Vec<&str> = result
        .rows
        .iter()
        .map(|row| row.thread_id.as_str())
        .collect();
    assert_eq!(ids, ["t2", "a", "b", "newest"]);
}

#[test]
fn b4_b14_a3_title_and_update_time_change_only_activity_fallback() {
    let mut first = row("t1", "p1");
    first.title = "Alpha".to_string();
    first.last_person_message_at = Some(at(300));
    first.updated_at = Some(at(100));
    let mut second = row("t2", "p1");
    second.updated_at = Some(at(250));
    second.created_at = Some(at(250));
    let saved = BTreeMap::new();
    let before = list(
        &[first.clone(), second.clone()],
        ConnectionState::Connected,
        None,
        &saved,
        400,
    );
    assert_eq!(before.rows[0].thread_id, "t2");
    first.title = "Renamed".to_string();
    first.updated_at = Some(at(390));
    let after = list(
        &[first, second],
        ConnectionState::Connected,
        None,
        &saved,
        400,
    );
    assert_eq!(after.rows[1].title, "Renamed");
    assert_eq!(after.rows[1].time_text.as_deref(), Some("1m"));
    assert_eq!(after.rows[0].thread_id, "t2");
}

#[test]
fn b5_b6_a4_active_statuses_show_setting_up_or_working() {
    let saved = BTreeMap::new();
    for (status, expected) in [
        (STATUS_QUEUED, "Working"),
        (STATUS_PREPARING, "Setting up"),
        (STATUS_STARTING, "Working"),
        (STATUS_RUNNING, "Working"),
    ] {
        let mut value = row("t1", "p1");
        value.presented_run = Some(run(status, None, None));
        let result = list(&[value], ConnectionState::Connected, None, &saved, 100);
        assert_eq!(result.rows[0].label.as_deref(), Some(expected), "{status}");
        assert_eq!(result.rows[0].time_text, None, "{status}");
    }
}

#[test]
fn b7_a5_work_time_formats_seconds_minutes_hours_and_clock_ahead() {
    assert_eq!(format_work_time(at(112), at(100)), "12s");
    assert_eq!(format_work_time(at(160), at(100)), "1m");
    assert_eq!(format_work_time(at(100 + 3660), at(100)), "1h 1m");
    assert_eq!(format_work_time(at(90), at(100)), "0s");
}

#[test]
fn b8_a6_pending_request_mark_takes_the_place_of_label_and_time() {
    let mut pending_row = row("t1", "p1");
    pending_row.presented_run = Some(run(STATUS_RUNNING, Some(100), None));
    pending_row.pending_request = Some(pending());
    let saved = BTreeMap::new();
    let result = list(
        &[pending_row.clone()],
        ConnectionState::Connected,
        None,
        &saved,
        120,
    );
    assert_eq!(result.rows[0].label, None);
    assert_eq!(result.rows[0].time_text, None);
    assert!(result.rows[0].mark.pending_request);
    pending_row.pending_request = None;
    let result = list(
        &[pending_row],
        ConnectionState::Connected,
        None,
        &saved,
        120,
    );
    assert_eq!(result.rows[0].label.as_deref(), Some("Working"));
}

#[test]
fn b9_a7_done_and_failed_unread_labels_clear_on_visit() {
    let mut visits = BTreeMap::new();
    let mut done = row("done", "p1");
    done.presented_run = Some(run(STATUS_COMPLETED, Some(100), Some(200)));
    let mut failed = row("failed", "p1");
    failed.presented_run = Some(run(STATUS_FAILED, Some(100), Some(200)));
    visits.insert("done".to_string(), at(150).as_millisecond());
    visits.insert("failed".to_string(), at(150).as_millisecond());
    let result = list(
        &[done.clone(), failed.clone()],
        ConnectionState::Connected,
        None,
        &visits,
        300,
    );
    assert_eq!(result.rows[0].label.as_deref(), Some("Done"));
    assert_eq!(result.rows[1].label.as_deref(), Some("Failed"));
    visits.insert("done".to_string(), at(200).as_millisecond());
    visits.insert("failed".to_string(), at(200).as_millisecond());
    let result = list(
        &[done, failed],
        ConnectionState::Connected,
        None,
        &visits,
        300,
    );
    assert_eq!(result.rows[0].label, None);
    assert_eq!(result.rows[1].label, None);
}

#[test]
fn b37_b38_a8_unread_function_covers_completion_failure_and_missing_visit() {
    let completed = run(STATUS_COMPLETED, Some(100), Some(200));
    let failed = run(STATUS_FAILED, Some(100), Some(200));
    assert_eq!(unread_state(Some(&completed), None), UnreadState::None);
    assert_eq!(unread_state(Some(&failed), None), UnreadState::Failure);
    assert_eq!(
        unread_state(Some(&completed), Some(at(199))),
        UnreadState::Completion
    );
    assert_eq!(
        unread_state(Some(&completed), Some(at(200))),
        UnreadState::None
    );
    assert_eq!(
        unread_state(Some(&failed), Some(at(201))),
        UnreadState::None
    );
    assert_eq!(unread_state(None, None), UnreadState::None);
}

#[test]
fn b10_b11_b12_a8_activity_time_sources_and_relative_text() {
    let saved = BTreeMap::new();
    let mut row = row("t1", "p1");
    row.last_person_message_at = Some(at(100));
    row.updated_at = Some(at(110));
    row.presented_run = Some(run(STATUS_COMPLETED, Some(120), Some(130)));
    let at_now = |value: &ThreadRow, now: i64| {
        list(
            std::slice::from_ref(value),
            ConnectionState::Connected,
            None,
            &saved,
            now,
        )
    };
    assert_eq!(at_now(&row, 190).rows[0].time_text.as_deref(), Some("1m"));
    row.presented_run = None;
    assert_eq!(at_now(&row, 100).rows[0].time_text.as_deref(), Some("now"));
    assert_eq!(at_now(&row, 250).rows[0].time_text.as_deref(), Some("2m"));
    assert_eq!(at_now(&row, 7300).rows[0].time_text.as_deref(), Some("2h"));
    assert_eq!(
        at_now(&row, 100 + 2 * 86400).rows[0].time_text.as_deref(),
        Some("2d")
    );
    assert_eq!(at_now(&row, 0).rows[0].time_text.as_deref(), Some("now"));
}

#[test]
fn b10_b12_a8_unknown_status_and_clock_ahead_show_activity_time() {
    let saved = BTreeMap::new();
    let mut row = row("t1", "p1");
    row.last_person_message_at = Some(at(100));
    row.updated_at = Some(at(110));
    let mut unknown = row;
    unknown.presented_run = Some(PresentedRunRow {
        status: "from-a-newer-server".to_string(),
        requested_at: Some(at(100)),
        ..Default::default()
    });
    let result = list(&[unknown], ConnectionState::Connected, None, &saved, 130);
    assert_eq!(result.rows.len(), 1);
    assert_eq!(result.rows[0].label, None);
    assert_eq!(result.rows[0].time_text.as_deref(), Some("now"));
}

#[test]
fn b15_e14_a10_connection_state_replaces_active_status_only() {
    let saved = BTreeMap::new();
    let mut active = row("active", "p1");
    active.presented_run = Some(run(STATUS_RUNNING, Some(100), None));
    let idle = row("idle", "p1");
    for (state, expected) in [
        (ConnectionState::Connecting, "Connecting"),
        (ConnectionState::Reconnecting, "Reconnecting"),
        (ConnectionState::Failed, "Offline"),
    ] {
        let result = list(&[active.clone(), idle.clone()], state, None, &saved, 120);
        assert_eq!(result.rows[0].label.as_deref(), Some(expected));
        assert_eq!(result.rows[0].time_text, None);
        assert_eq!(result.rows[1].label, None);
        assert_eq!(result.rows[1].time_text.as_deref(), Some("now"));
    }
}

#[test]
fn b13_a9_open_thread_has_mark_and_screen_reader_state() {
    let mut open_row = row("t1", "p1");
    open_row.title = "Alpha".to_string();
    open_row.presented_run = Some(run(STATUS_RUNNING, Some(100), None));
    let saved = BTreeMap::new();
    let result = list(
        &[open_row],
        ConnectionState::Connected,
        Some("t1"),
        &saved,
        112,
    );
    let finished = &result.rows[0];
    assert!(finished.mark.open);
    assert_eq!(finished.screen_reader_name, "Alpha, Working, 12s, Open");
}

fn row_by_id<'a>(result: &'a ThreadList, id: &str) -> &'a ThreadListRow {
    result
        .rows
        .iter()
        .find(|row| row.thread_id == id)
        .expect("row")
}

fn check_label(result: &ThreadList, id: &str, expected: (Option<&str>, Option<&str>)) {
    let found = row_by_id(result, id);
    assert_eq!(
        (found.label.as_deref(), found.time_text.as_deref()),
        expected
    );
}

#[test]
fn label_order_table_follows_connection_pending_active_unread_activity() {
    let rows = label_order_rows();
    let mut visits = BTreeMap::new();
    visits.insert("failed".to_string(), at(150).as_millisecond());
    visits.insert("done".to_string(), at(150).as_millisecond());
    let away = list(&rows, ConnectionState::Reconnecting, None, &visits, 112);
    let ready = list(&rows, ConnectionState::Connected, None, &visits, 112);
    check_label(&away, "away", (Some("Reconnecting"), None));
    let away_row = row_by_id(&away, "away");
    assert!(!away_row.mark.pending_request);
    assert_eq!(away_row.screen_reader_name, "away, Reconnecting");
    check_label(&away, "pending", (Some("Reconnecting"), None));
    let pending_away = row_by_id(&away, "pending");
    assert!(!pending_away.mark.pending_request);
    assert_eq!(pending_away.screen_reader_name, "pending, Reconnecting");
    check_label(&ready, "pending", (None, None));
    let pending = row_by_id(&ready, "pending");
    assert!(pending.mark.pending_request);
    assert_eq!(pending.screen_reader_name, "pending, Pending approval");
    check_label(&ready, "preparing", (Some("Setting up"), None));
    check_label(&ready, "running", (Some("Working"), Some("12s")));
    check_label(&ready, "failed", (Some("Failed"), None));
    check_label(&ready, "done", (Some("Done"), None));
    check_label(&ready, "activity", (None, Some("now")));
}

fn label_order_rows() -> Vec<ThreadRow> {
    let mut active_away = row("away", "p1");
    active_away.presented_run = Some(run(STATUS_RUNNING, Some(100), None));
    active_away.pending_request = Some(pending());
    let mut pending_row = row("pending", "p1");
    pending_row.pending_request = Some(pending());
    let mut preparing = row("preparing", "p1");
    preparing.presented_run = Some(run(STATUS_PREPARING, None, None));
    let mut running = row("running", "p1");
    running.presented_run = Some(run(STATUS_RUNNING, Some(100), None));
    let mut failed = row("failed", "p1");
    failed.presented_run = Some(run(STATUS_FAILED, Some(100), Some(200)));
    let mut done = row("done", "p1");
    done.presented_run = Some(run(STATUS_COMPLETED, Some(100), Some(200)));
    done.presented_run.as_mut().expect("run").requested_at = Some(at(200));
    let activity = row("activity", "p1");
    vec![
        active_away,
        pending_row,
        preparing,
        running,
        failed,
        done,
        activity,
    ]
}

#[test]
fn tick_is_second_only_for_work_time_and_minute_for_activity() {
    let saved = BTreeMap::new();
    let idle = row("idle", "p1");
    let result = list(&[idle], ConnectionState::Connected, None, &saved, 100);
    assert!(matches!(result.tick, ThreadListTick::Minute { .. }));
    assert_ne!(result.tick, ThreadListTick::EverySecond);
    let idle_tick = match result.tick {
        ThreadListTick::Minute { due_ms } => due_ms,
        _ => 0,
    };
    assert_eq!(idle_tick, at(100).as_millisecond() + 60_000);
    let finished = {
        let mut value = row("done", "p1");
        value.presented_run = Some(run(STATUS_COMPLETED, Some(100), Some(110)));
        value
    };
    let mut visits = BTreeMap::new();
    visits.insert("done".to_string(), at(100).as_millisecond());
    let result = list(&[finished], ConnectionState::Connected, None, &visits, 130);
    assert!(matches!(result.rows[0].label.as_deref(), Some("Done")));
    assert_eq!(result.tick, ThreadListTick::None);
    let mut done = row("done", "p1");
    done.presented_run = Some(run(STATUS_COMPLETED, Some(100), Some(110)));
    let result = list(&[done], ConnectionState::Connected, None, &saved, 130);
    assert_eq!(result.rows[0].label, None);
    let mut active = row("active", "p1");
    active.presented_run = Some(run(STATUS_RUNNING, Some(100), None));
    let result = list(&[active], ConnectionState::Connected, None, &saved, 130);
    assert_eq!(result.tick, ThreadListTick::EverySecond);
}

#[test]
fn b72_draft_mark_shows_for_closed_thread_and_hides_for_open_thread() {
    let saved = BTreeMap::new();
    let mut draft_threads = BTreeSet::new();
    draft_threads.insert("t1".to_string());
    draft_threads.insert("t2".to_string());
    let rows = [row("t1", "p1"), row("t2", "p1")];
    let result = build_thread_list(ThreadListInput {
        rows: &rows,
        connection: ConnectionState::Connected,
        open_thread: Some("t1"),
        saved_visits: &saved,
        draft_threads: &draft_threads,
        now: at(100),
    });
    let open = row_by_id(&result, "t1");
    let closed = row_by_id(&result, "t2");
    assert!(open.mark.open);
    assert!(!open.mark.has_draft);
    assert!(!open.screen_reader_name.contains("Draft"));
    assert!(!closed.mark.open);
    assert!(closed.mark.has_draft);
    assert!(closed.screen_reader_name.contains("Draft"));
}
