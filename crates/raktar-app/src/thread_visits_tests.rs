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
    assert_eq!(visit, Some(at(10)));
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
