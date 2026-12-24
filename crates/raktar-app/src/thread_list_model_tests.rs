use super::*;
use crate::catalog_data::{PendingRequestRow, PresentedRunRow};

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
        ..Default::default()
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
    build_thread_list(ThreadListInput {
        rows,
        project_id: Some("p1"),
        connection,
        open_thread: open,
        saved_visits: saved,
        now: at(now),
    })
}

#[test]
fn b1_active_project_and_a1_active_rows_only() {
    let mut hidden = row("other", "p2");
    hidden.created_at = Some(at(900));
    let mut retired = row("retired", "p1");
    retired.retired = true;
    retired.created_at = Some(at(800));
    let active = row("active", "p1");
    let saved = BTreeMap::new();
    let result = list(
        &[active, hidden, retired],
        ConnectionState::Connected,
        None,
        &saved,
        100,
    );
    assert_eq!(result.rows.len(), 1);
    assert_eq!(result.rows[0].thread_id, "active");
    let empty = build_thread_list(ThreadListInput {
        rows: &[],
        project_id: None,
        connection: ConnectionState::Connected,
        open_thread: None,
        saved_visits: &saved,
        now: at(100),
    });
    assert!(empty.rows.is_empty());
}

#[test]
fn b3_b36_a2_sort_uses_later_of_creation_and_revival_then_id() {
    let mut old = row("t2", "p1");
    old.created_at = Some(at(100));
    old.revived_at = Some(at(500));
    let mut new = row("t3", "p1");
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
    assert_eq!(ids, ["t2", "a", "b", "t3"]);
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
fn b8_b9_a6_a7_pending_done_failed_and_unread_rules() {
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

    let mut done = row("done", "p1");
    done.presented_run = Some(run(STATUS_COMPLETED, Some(100), Some(200)));
    let mut failed = row("failed", "p1");
    failed.presented_run = Some(run(STATUS_FAILED, Some(100), Some(200)));
    let mut visits = BTreeMap::new();
    visits.insert("done".to_string(), at(150).as_millisecond());
    visits.insert("failed".to_string(), at(150).as_millisecond());
    let result = list(
        &[done.clone(), failed.clone()],
        ConnectionState::Connected,
        None,
        &visits,
        300,
    );
    assert_eq!(result.rows[0].label.as_deref(), Some("Failed"));
    assert_eq!(result.rows[1].label.as_deref(), Some("Done"));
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
fn b10_b11_b12_a8_activity_time_sources_relative_text_and_unknown_status() {
    let saved = BTreeMap::new();
    let mut row = row("t1", "p1");
    row.last_person_message_at = Some(at(100));
    row.updated_at = Some(at(110));
    row.presented_run = Some(run(STATUS_COMPLETED, Some(120), Some(130)));
    let result = list(
        &[row.clone()],
        ConnectionState::Connected,
        None,
        &saved,
        190,
    );
    assert_eq!(result.rows[0].time_text.as_deref(), Some("1m"));
    row.presented_run = None;
    let fallback = list(
        &[row.clone()],
        ConnectionState::Connected,
        None,
        &saved,
        100,
    );
    assert_eq!(fallback.rows[0].time_text.as_deref(), Some("now"));
    let minutes = list(
        &[row.clone()],
        ConnectionState::Connected,
        None,
        &saved,
        250,
    );
    assert_eq!(minutes.rows[0].time_text.as_deref(), Some("2m"));
    let hours = list(
        &[row.clone()],
        ConnectionState::Connected,
        None,
        &saved,
        7300,
    );
    assert_eq!(hours.rows[0].time_text.as_deref(), Some("2h"));
    let days = list(
        &[row.clone()],
        ConnectionState::Connected,
        None,
        &saved,
        100 + 2 * 86400,
    );
    assert_eq!(days.rows[0].time_text.as_deref(), Some("2d"));
    let future = list(&[row.clone()], ConnectionState::Connected, None, &saved, 0);
    assert_eq!(future.rows[0].time_text.as_deref(), Some("now"));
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

#[test]
fn label_order_table_follows_connection_pending_active_unread_activity() {
    let saved = BTreeMap::new();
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
    let mut visits = BTreeMap::new();
    visits.insert("failed".to_string(), at(150).as_millisecond());
    visits.insert("done".to_string(), at(150).as_millisecond());
    let rows = [
        active_away,
        pending_row,
        preparing,
        running,
        failed,
        done,
        activity,
    ];
    let result = list(&rows, ConnectionState::Reconnecting, None, &visits, 112);
    let by_id = |id: &str| {
        result
            .rows
            .iter()
            .find(|row| row.thread_id == id)
            .expect("row")
    };
    let away = by_id("away");
    assert_eq!(away.label.as_deref(), Some("Reconnecting"));
    assert_eq!(away.time_text, None);
    assert!(away.mark.pending_request);
    let pending = by_id("pending");
    assert_eq!(
        (pending.label.as_deref(), pending.time_text.as_deref()),
        (None, None)
    );
    assert!(pending.mark.pending_request);
    let prep = by_id("preparing");
    assert_eq!(
        (prep.label.as_deref(), prep.time_text.as_deref()),
        (Some("Setting up"), None)
    );
    let work = by_id("running");
    assert_eq!(
        (work.label.as_deref(), work.time_text.as_deref()),
        (Some("Working"), Some("12s"))
    );
    assert_eq!(by_id("failed").label.as_deref(), Some("Failed"));
    assert_eq!(by_id("done").label.as_deref(), Some("Done"));
    let time = by_id("activity");
    assert_eq!(
        (time.label.as_deref(), time.time_text.as_deref()),
        (None, Some("now"))
    );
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
    visits.insert("done".to_string(), at(120).as_millisecond());
    let result = list(&[finished], ConnectionState::Connected, None, &visits, 130);
    assert!(matches!(result.rows[0].label.as_deref(), Some("Done")));
    let mut done = row("done", "p1");
    done.presented_run = Some(run(STATUS_COMPLETED, Some(100), Some(110)));
    let result = list(&[done], ConnectionState::Connected, None, &saved, 130);
    assert_eq!(result.rows[0].label, None);
    let mut active = row("active", "p1");
    active.presented_run = Some(run(STATUS_RUNNING, Some(100), None));
    let result = list(&[active], ConnectionState::Connected, None, &saved, 130);
    assert_eq!(result.tick, ThreadListTick::EverySecond);
}
