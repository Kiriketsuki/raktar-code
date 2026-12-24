use super::*;

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_second(1_800_000_000 + seconds).expect("timestamp")
}

fn secs(value: u64) -> Duration {
    Duration::from_secs(value)
}

#[test]
fn b53_a19_visit_sends_on_open_and_at_most_once_each_sixty_seconds() {
    let (machine, visit) = ThreadVisits::new().opened(secs(0), Some(at(10)), None, true);
    assert_eq!(visit, Some(at(10)));
    let (machine, visit) = machine.record_changed(secs(30), Some(at(11)), Some(at(10)));
    assert_eq!(visit, None);
    let (machine, visit) = machine.record_changed(secs(59), Some(at(12)), Some(at(10)));
    assert_eq!(visit, None);
    let (_machine, visit) = machine.record_changed(secs(60), Some(at(13)), Some(at(10)));
    assert_eq!(visit, Some(at(13)));
}

#[test]
fn b53_a19_run_end_goes_out_at_once_and_same_change_never_twice() {
    let (machine, visit) = ThreadVisits::new().opened(secs(0), Some(at(10)), None, true);
    assert_eq!(visit, Some(at(10)));
    let (machine, visit) = machine.run_ended(secs(5), Some(at(15)), Some(at(15)), Some(at(10)));
    assert_eq!(visit, Some(at(15)));
    let (_machine, visit) = machine.record_changed(secs(6), Some(at(15)), Some(at(15)));
    assert_eq!(visit, None);
}

#[test]
fn b53_a19_change_without_focus_goes_out_on_focus_gain() {
    let (machine, visit) = ThreadVisits::new().opened(secs(0), Some(at(10)), None, true);
    assert_eq!(visit, Some(at(10)));
    let machine = machine.focus_lost();
    let (machine, visit) = machine.record_changed(secs(5), Some(at(11)), Some(at(10)));
    assert_eq!(visit, None);
    let (_machine, visit) = machine.focus_gained(secs(10), Some(at(10)));
    assert_eq!(visit, Some(at(11)));
}

#[test]
fn b53_a19_opening_without_focus_waits_for_focus() {
    let (machine, visit) = ThreadVisits::new().opened(secs(0), Some(at(10)), None, false);
    assert_eq!(visit, None);
    let (_machine, visit) = machine.focus_gained(secs(5), None);
    assert_eq!(visit, Some(at(10)));
}

#[test]
fn b53_a19_covered_change_sends_none_and_mark_unread_stays_until_next_change() {
    let (machine, visit) = ThreadVisits::new().opened(secs(0), Some(at(10)), Some(at(10)), true);
    assert_eq!(visit, None);
    let (machine, visit) = machine.record_changed(secs(5), Some(at(10)), Some(at(5)));
    assert_eq!(visit, None);
    let machine = machine.focus_lost();
    let (machine, visit) = machine.focus_gained(secs(10), Some(at(5)));
    assert_eq!(visit, None);
    let (_machine, visit) = machine.record_changed(secs(70), Some(at(20)), Some(at(5)));
    assert_eq!(visit, Some(at(20)));
}

#[test]
fn b53_run_end_covered_by_last_visit_sends_none() {
    let (machine, _visit) = ThreadVisits::new().opened(secs(0), Some(at(10)), None, true);
    let (_machine, visit) = machine.run_ended(secs(5), Some(at(15)), Some(at(15)), Some(at(15)));
    assert_eq!(visit, None);
}

#[test]
fn b53_marker_detects_a_new_terminal_presented_run() {
    let mut previous_row = ThreadRow {
        thread_id: "t1".to_string(),
        ..Default::default()
    };
    previous_row.presented_run = Some(crate::catalog_data::PresentedRunRow {
        run_id: "r1".to_string(),
        status: "running".to_string(),
        ..Default::default()
    });
    let mut next_row = previous_row.clone();
    if let Some(run) = next_row.presented_run.as_mut() {
        run.status = "completed".to_string();
        run.completed_at = Some(at(20));
    }
    let previous = ThreadVisitMarker::from_row(&previous_row);
    let next = ThreadVisitMarker::from_row(&next_row);
    assert!(ThreadVisitMarker::run_ended(Some(&previous), &next));
    assert!(!ThreadVisitMarker::run_ended(Some(&next), &next));
}

#[test]
fn v1_newest_row_time_carries_a_run_end_with_the_same_updated_at() {
    let mut row = ThreadRow {
        thread_id: "t1".to_string(),
        updated_at: Some(at(10)),
        ..Default::default()
    };
    row.presented_run = Some(crate::catalog_data::PresentedRunRow {
        run_id: "r1".to_string(),
        status: "running".to_string(),
        requested_at: Some(at(11)),
        started_at: Some(at(12)),
        completed_at: None,
    });
    let running = ThreadVisitMarker::from_row(&row);
    assert_eq!(running.change_time, Some(at(12)));
    let (machine, visit) =
        ThreadVisits::new().opened(Duration::ZERO, running.change_time, None, true);
    assert_eq!(visit, Some(at(12)));
    let run = row.presented_run.as_mut().expect("run");
    run.status = "completed".to_string();
    run.completed_at = Some(at(20));
    let completed = ThreadVisitMarker::from_row(&row);
    assert_eq!(completed.change_time, Some(at(20)));
    assert!(ThreadVisitMarker::run_ended(Some(&running), &completed));
    let (_machine, visit) =
        machine.run_ended(secs(5), completed.change_time, Some(at(20)), Some(at(12)));
    assert_eq!(visit, Some(at(20)));
}

#[test]
fn v2_saved_visit_rounds_a_sub_millisecond_finish_up() {
    let finish: Timestamp = "2026-12-24T12:00:00.1234567Z".parse().expect("time");
    let saved = visit_millis_ceil(finish);
    let saved_time = Timestamp::from_millisecond(saved).expect("saved time");
    assert_eq!(
        saved_time,
        "2026-12-24T12:00:00.124Z"
            .parse::<Timestamp>()
            .expect("expected")
    );
    assert!(saved_time >= finish);
    let completed = crate::catalog_data::PresentedRunRow {
        status: "completed".to_string(),
        completed_at: Some(finish),
        ..Default::default()
    };
    assert_eq!(
        crate::thread_list_model::unread_state(Some(&completed), Some(saved_time)),
        crate::thread_list_model::UnreadState::None
    );
}

#[test]
fn v6_pending_visit_goes_out_when_the_minute_ends() {
    let (machine, visit) = ThreadVisits::new().opened(secs(0), Some(at(10)), None, true);
    assert_eq!(visit, Some(at(10)));
    let (machine, visit) = machine.record_changed(secs(30), Some(at(11)), Some(at(10)));
    assert_eq!(visit, None);
    assert_eq!(machine.pending_deadline(), Some(secs(60)));
    let (machine, visit) = machine.clone().tick(secs(59), Some(at(10)));
    assert_eq!(visit, None);
    let (machine, visit) = machine.tick(secs(60), Some(at(10)));
    assert_eq!(visit, Some(at(11)));
    let (_machine, visit) = machine.tick(secs(61), Some(at(11)));
    assert_eq!(visit, None);
}

#[test]
fn v8_opened_sends_none_when_last_visit_covers_change() {
    let (machine, visit) = ThreadVisits::new().opened(secs(0), Some(at(10)), Some(at(10)), true);
    assert_eq!(visit, None);
    let (_, visit) = machine.record_changed(secs(5), Some(at(10)), Some(at(10)));
    assert_eq!(visit, None);
    let (machine, visit) = ThreadVisits::new().opened(secs(0), Some(at(10)), Some(at(15)), false);
    assert_eq!(visit, None);
    let (_, visit) = machine.focus_gained(secs(5), Some(at(15)));
    assert_eq!(visit, None);
}

fn expect_send(delivery: VisitDelivery) -> PendingVisit {
    match delivery {
        VisitDelivery::Send(visit) => visit,
        other => panic!("expected send delivery, got {other:?}"),
    }
}

#[test]
fn visit_call_one_visit_gives_one_call_and_nothing_new_gives_none() {
    let mut outbox = VisitOutbox::new();
    let visit = expect_send(outbox.deliver(true, "t1", 100, secs(0)));
    assert_eq!(
        visit,
        PendingVisit {
            thread_id: "t1".to_string(),
            visit_ms: 100,
        }
    );
    assert!(outbox.take_pending(true, secs(0)).is_empty());
    outbox.started("c1".to_string(), visit, secs(0));
    assert_eq!(outbox.finished("c1", None), None);
    assert_eq!(
        outbox.deliver(true, "t1", 100, secs(1)),
        VisitDelivery::Duplicate
    );
    let mut row = ThreadRow::plain("t1", "p1", "Title");
    row.updated_at = Some(at(100));
    assert_eq!(
        ThreadVisitMarker::from_row(&row),
        ThreadVisitMarker::from_row(&row.clone())
    );
    assert!(outbox.in_flight.is_empty());
    assert_eq!(
        expect_send(outbox.deliver(true, "t1", 101, secs(1))).visit_ms,
        101
    );
}

#[test]
fn b53_same_connection_never_retries_after_refusal_even_after_ten_seconds() {
    let mut outbox = VisitOutbox::new();
    let visit = expect_send(outbox.deliver(true, "t1", 100, secs(0)));
    outbox.started("c1".to_string(), visit, secs(0));
    let failure = outbox
        .finished("c1", Some("scope-denied"))
        .expect("failure log");
    assert_eq!(
        failure,
        VisitFailure {
            thread_id: "t1".to_string(),
            error: "scope-denied",
        }
    );
    assert!(outbox.in_flight.is_empty());
    assert!(outbox.take_pending(true, secs(20)).is_empty());
    assert_eq!(
        outbox.deliver(true, "t1", 100, secs(5)),
        VisitDelivery::Blocked
    );
    assert_eq!(
        outbox.deliver(true, "t1", 200, secs(10)),
        VisitDelivery::Blocked
    );
    assert_eq!(
        outbox.deliver(true, "t1", 300, secs(120)),
        VisitDelivery::Blocked
    );
    assert_eq!(
        outbox.retry_state("t1"),
        VisitRetryState::BlockedOnConnection
    );
}

#[test]
fn b53_reopening_thread_sends_at_once_inside_ten_seconds_on_same_connection() {
    let mut outbox = VisitOutbox::new();
    let visit = expect_send(outbox.deliver(true, "t1", 100, secs(0)));
    outbox.started("c1".to_string(), visit, secs(0));
    let _ = outbox
        .finished("c1", Some("scope-denied"))
        .expect("failure log");
    assert_eq!(
        outbox.deliver(true, "t1", 100, secs(3)),
        VisitDelivery::Blocked
    );
    outbox.reopen_thread("t1");
    let reopened = expect_send(outbox.deliver(true, "t1", 100, secs(3)));
    assert_eq!(reopened.visit_ms, 100);
    assert_eq!(
        outbox.deliver(true, "t1", 100, secs(3)),
        VisitDelivery::Duplicate
    );
}

#[test]
fn b53_ten_second_wait_starts_at_send_time_not_refusal_time() {
    let mut outbox = VisitOutbox::new();
    let first = expect_send(outbox.deliver(true, "t1", 100, secs(2)));
    outbox.started("c1".to_string(), first, secs(2));
    // The refusal arrives four seconds later, at t = 6s.
    let _ = outbox.finished("c1", Some("refused")).expect("failure log");
    outbox.on_new_connection();
    assert_eq!(
        outbox.deliver(true, "t1", 100, secs(11)),
        VisitDelivery::RetryAt(secs(12))
    );
    let retry = expect_send(outbox.deliver(true, "t1", 100, secs(12)));
    assert_eq!(retry.visit_ms, 100);
}

#[test]
fn b53_reopen_try_resets_the_ten_second_clock() {
    let mut outbox = VisitOutbox::new();
    let first = expect_send(outbox.deliver(true, "t1", 100, secs(0)));
    outbox.started("c1".to_string(), first, secs(0));
    let _ = outbox.finished("c1", Some("refused")).expect("failure log");
    outbox.reopen_thread("t1");
    let second = expect_send(outbox.deliver(true, "t1", 100, secs(6)));
    outbox.started("c2".to_string(), second, secs(6));
    let _ = outbox.finished("c2", Some("refused")).expect("failure log");
    outbox.on_new_connection();
    assert_eq!(
        outbox.deliver(true, "t1", 100, secs(15)),
        VisitDelivery::RetryAt(secs(16))
    );
    let retry = expect_send(outbox.deliver(true, "t1", 100, secs(16)));
    assert_eq!(retry.visit_ms, 100);
}

#[test]
fn visit_call_waits_for_connection_and_goes_out_once() {
    let mut outbox = VisitOutbox::new();
    assert_eq!(
        outbox.deliver(false, "t1", 100, secs(0)),
        VisitDelivery::QueuedOffline
    );
    assert!(outbox.in_flight.is_empty());
    assert!(outbox.take_pending(false, secs(0)).is_empty());
    let pending = outbox.take_pending(true, secs(1));
    assert_eq!(
        pending,
        vec![PendingVisit {
            thread_id: "t1".to_string(),
            visit_ms: 100,
        }]
    );
    assert!(outbox.take_pending(true, secs(1)).is_empty());
    outbox.started("c1".to_string(), pending[0].clone(), secs(1));
    let failure = outbox
        .finished("c1", Some("transport"))
        .expect("lost call log");
    assert_eq!(failure.error, "transport");
    assert_eq!(
        outbox.deliver(true, "t1", 100, secs(2)),
        VisitDelivery::Blocked
    );
    assert!(outbox.take_pending(true, secs(20)).is_empty());
}

#[test]
fn visit_call_reply_after_a_thread_change_keeps_the_newer_visit() {
    let mut outbox = VisitOutbox::new();
    let first = expect_send(outbox.deliver(true, "t1", 100, secs(0)));
    outbox.started("c1".to_string(), first, secs(0));
    let second = expect_send(outbox.deliver(true, "t1", 200, secs(1)));
    outbox.started("c2".to_string(), second, secs(1));
    let failure = outbox
        .finished("c1", Some("transport"))
        .expect("old reply log");
    assert_eq!(failure.thread_id, "t1");
    assert!(outbox.in_flight.contains_key("c2"));
    assert_eq!(outbox.finished("c2", None), None);
    assert!(outbox.pending.is_empty());
}

#[test]
fn b53_lost_call_waits_ten_seconds_across_reconnect_and_broken_reconnect() {
    let mut outbox = VisitOutbox::new();
    let first = expect_send(outbox.deliver(true, "t1", 100, secs(0)));
    outbox.started("c1".to_string(), first, secs(0));
    let failure = outbox
        .finished("c1", Some("transport"))
        .expect("lost call log");
    assert_eq!(failure.error, "transport");
    assert_eq!(
        outbox.deliver(true, "t1", 100, secs(2)),
        VisitDelivery::Blocked
    );
    outbox.on_new_connection();
    assert_eq!(
        outbox.deliver(true, "t1", 100, secs(3)),
        VisitDelivery::RetryAt(secs(10))
    );
    // A second reconnect before ten seconds keeps the same deadline.
    outbox.on_new_connection();
    assert_eq!(
        outbox.deliver(true, "t1", 100, secs(9)),
        VisitDelivery::RetryAt(secs(10))
    );
    let retry = expect_send(outbox.deliver(true, "t1", 200, secs(10)));
    assert_eq!(retry.visit_ms, 200);
    outbox.started("c2".to_string(), retry, secs(10));
    assert_eq!(outbox.finished("c2", None), None);
}

#[test]
fn b53_in_flight_lost_call_across_reconnect_waits_ten_seconds() {
    let mut outbox = VisitOutbox::new();
    let first = expect_send(outbox.deliver(true, "t1", 100, secs(0)));
    outbox.started("c1".to_string(), first, secs(0));
    outbox.on_new_connection();
    assert_eq!(
        outbox.deliver(true, "t1", 100, secs(3)),
        VisitDelivery::RetryAt(secs(10))
    );
    let failure = outbox
        .finished("c1", Some("transport"))
        .expect("late lost call");
    assert_eq!(failure.error, "transport");
    assert_eq!(outbox.retry_state("t1"), VisitRetryState::RetryAt(secs(10)));
    assert_eq!(
        outbox.deliver(true, "t1", 100, secs(9)),
        VisitDelivery::RetryAt(secs(10))
    );
    let retry = expect_send(outbox.deliver(true, "t1", 100, secs(10)));
    assert_eq!(retry.visit_ms, 100);
}

#[test]
fn b53_server_visit_at_or_after_refused_ends_block_while_older_does_not() {
    let mut outbox = VisitOutbox::new();
    let refused_time = at(10);
    let refused_ms = visit_millis_ceil(refused_time);
    let first = expect_send(outbox.deliver(true, "t1", refused_ms, secs(0)));
    outbox.started("c1".to_string(), first, secs(0));
    let _ = outbox.finished("c1", Some("refused")).expect("failure log");
    assert!(!outbox.observe_server_visit("t1", at(9)));
    assert_eq!(
        outbox.deliver(true, "t1", refused_ms + 1_000, secs(2)),
        VisitDelivery::Blocked
    );
    assert!(outbox.observe_server_visit("t1", refused_time));
    assert_eq!(outbox.retry_state("t1"), VisitRetryState::Ready);
    let next = expect_send(outbox.deliver(true, "t1", refused_ms + 1_000, secs(3)));
    assert_eq!(next.visit_ms, refused_ms + 1_000);
}

#[test]
fn b53_block_of_one_thread_does_not_hold_another_thread() {
    let mut outbox = VisitOutbox::new();
    let first = expect_send(outbox.deliver(true, "t1", 100, secs(0)));
    outbox.started("c1".to_string(), first, secs(0));
    let _ = outbox.finished("c1", Some("refused")).expect("failure log");
    assert_eq!(
        outbox.deliver(true, "t1", 200, secs(2)),
        VisitDelivery::Blocked
    );
    let other = expect_send(outbox.deliver(true, "t2", 100, secs(2)));
    assert_eq!(other.thread_id, "t2");
    assert_eq!(other.visit_ms, 100);
    assert!(!outbox.observe_server_visit("t2", at(100)));
    assert_eq!(
        outbox.retry_state("t1"),
        VisitRetryState::BlockedOnConnection
    );
}

#[test]
fn b53_deadline_requires_connected_open_focused_and_uncovered() {
    let mut outbox = VisitOutbox::new();
    let first = expect_send(outbox.deliver(true, "t1", 100, secs(0)));
    outbox.started("c1".to_string(), first, secs(0));
    let _ = outbox.finished("c1", Some("refused")).expect("failure log");
    let (machine, emitted) = ThreadVisits::new().opened(secs(0), Some(at(10)), None, true);
    assert_eq!(emitted, Some(at(10)));
    let prior = machine.clear_reported_change();
    let (next, emitted) = prior.clone().record_changed(secs(3), Some(at(10)), None);
    assert_eq!(emitted, Some(at(10)));
    let deferred = next.defer_unsent(&prior, at(10));
    assert_eq!(
        next_visit_deadline(&deferred, &outbox, Some("t1"), true),
        None
    );
    outbox.on_new_connection();
    assert_eq!(
        next_visit_deadline(&deferred, &outbox, Some("t1"), false),
        None
    );
    assert_eq!(
        next_visit_deadline(&deferred, &outbox, Some("t1"), true),
        Some(secs(10))
    );
    let unfocused = deferred.clone().focus_lost();
    assert_eq!(
        next_visit_deadline(&unfocused, &outbox, Some("t1"), true),
        None
    );
    let (covered, emitted) = deferred.clone().tick(secs(10), Some(at(10)));
    assert_eq!(emitted, None);
    assert_eq!(
        next_visit_deadline(&covered, &outbox, Some("t1"), true),
        None
    );
    let (_sent, emitted) = deferred.tick(secs(10), Some(at(5)));
    assert_eq!(emitted, Some(at(10)));
}

#[test]
fn visit_call_late_error_after_newer_good_call_does_not_block() {
    let mut outbox = VisitOutbox::new();
    let first = expect_send(outbox.deliver(true, "t1", 100, secs(0)));
    outbox.started("c1".to_string(), first, secs(0));
    let second = expect_send(outbox.deliver(true, "t1", 200, secs(1)));
    outbox.started("c2".to_string(), second, secs(1));
    assert_eq!(outbox.finished("c2", None), None);
    let failure = outbox
        .finished("c1", Some("transport"))
        .expect("late error log");
    assert_eq!(failure.thread_id, "t1");
    assert_eq!(
        expect_send(outbox.deliver(true, "t1", 300, secs(2))).visit_ms,
        300
    );
}

#[test]
fn visit_time_text_keeps_the_saved_millisecond() {
    let millis = at(10).as_millisecond() + 123;
    let text = visit_time_text(millis).expect("visit time text");
    let parsed: Timestamp = text.parse().expect("parse visit time");
    assert_eq!(parsed.as_millisecond(), millis);
}

#[test]
fn visit_outbox_keeps_only_the_newest_visit_for_each_thread() {
    let mut outbox = VisitOutbox::new();
    assert_eq!(
        outbox.deliver(false, "t1", 100, secs(0)),
        VisitDelivery::QueuedOffline
    );
    assert_eq!(
        outbox.deliver(false, "t1", 200, secs(1)),
        VisitDelivery::QueuedOffline
    );
    assert_eq!(
        outbox.deliver(false, "t2", 300, secs(2)),
        VisitDelivery::QueuedOffline
    );
    assert_eq!(
        outbox.take_pending(true, secs(3)),
        vec![
            PendingVisit {
                thread_id: "t1".to_string(),
                visit_ms: 200,
            },
            PendingVisit {
                thread_id: "t2".to_string(),
                visit_ms: 300,
            },
        ]
    );
    assert!(outbox.take_pending(true, secs(4)).is_empty());
}
