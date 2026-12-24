use std::time::Duration;

use super::{APPROVAL_HOLD_DELAY, ApprovalHold};

fn ms(value: u64) -> Duration {
    Duration::from_millis(value)
}

fn ids(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| (*value).to_string()).collect()
}

fn focused_hold(now: Duration) -> ApprovalHold {
    let mut hold = ApprovalHold::new();
    let _ = hold.on_composer_focus_changed(true, now);
    hold
}

#[test]
fn holds_request_when_focused_and_recently_typed() {
    let mut hold = focused_hold(ms(0));
    hold.on_text_changed(ms(1_000));

    let changed = hold.observe_pending(&ids(&["req-1"]), ms(1_500));

    assert!(changed);
    assert!(hold.is_hold_active(ms(1_500)));
    assert!(hold.is_held("req-1"));
    assert_eq!(hold.held_ids().len(), 1);
    assert!(hold.held_ids().contains("req-1"));
}

#[test]
fn repeated_key_presses_extend_deadline() {
    let mut hold = focused_hold(ms(0));
    hold.on_text_changed(ms(1_000));
    assert!(hold.observe_pending(&ids(&["req-1"]), ms(1_200)));
    assert_eq!(hold.next_deadline(), Some(ms(1_000) + APPROVAL_HOLD_DELAY));

    hold.on_text_changed(ms(2_000));
    assert!(!hold.on_tick(ms(2_600)));
    assert!(hold.is_held("req-1"));
    assert_eq!(hold.next_deadline(), Some(ms(2_000) + APPROVAL_HOLD_DELAY));

    hold.on_text_changed(ms(3_000));
    assert!(!hold.on_tick(ms(4_499)));
    assert!(hold.is_held("req-1"));
    assert_eq!(hold.next_deadline(), Some(ms(3_000) + APPROVAL_HOLD_DELAY));
}

#[test]
fn tick_reveals_at_exact_delay_boundary() {
    let mut hold = focused_hold(ms(0));
    hold.on_text_changed(ms(1_000));
    assert!(hold.observe_pending(&ids(&["req-1"]), ms(1_100)));

    assert!(!hold.on_tick(ms(2_499)));
    assert!(hold.is_held("req-1"));

    assert!(hold.on_tick(ms(2_500)));
    assert!(!hold.is_held("req-1"));
    assert!(hold.held_ids().is_empty());
    assert!(!hold.is_hold_active(ms(2_500)));
    assert!(!hold.on_tick(ms(2_600)));
}

#[test]
fn next_deadline_is_none_when_empty_or_unfocused() {
    let mut hold = ApprovalHold::new();
    assert_eq!(hold.next_deadline(), None);

    let _ = hold.on_composer_focus_changed(true, ms(0));
    hold.on_text_changed(ms(500));
    assert_eq!(hold.next_deadline(), None);

    assert!(hold.observe_pending(&ids(&["req-1"]), ms(600)));
    assert_eq!(hold.next_deadline(), Some(ms(2_000)));

    assert!(hold.on_composer_focus_changed(false, ms(700)));
    assert_eq!(hold.next_deadline(), None);

    let mut second = focused_hold(ms(0));
    second.on_text_changed(ms(500));
    assert!(second.observe_pending(&ids(&["req-2"]), ms(600)));
    assert!(second.on_tick(ms(2_000)));
    assert_eq!(second.next_deadline(), None);
}

#[test]
fn blur_releases_held_cards_at_once() {
    let mut hold = focused_hold(ms(0));
    hold.on_text_changed(ms(1_000));
    assert!(hold.observe_pending(&ids(&["req-1", "req-2"]), ms(1_100)));

    assert!(hold.on_composer_focus_changed(false, ms(1_200)));
    assert!(!hold.composer_focused());
    assert!(hold.held_ids().is_empty());
    assert!(!hold.is_held("req-1"));
    assert!(!hold.is_held("req-2"));
    assert!(!hold.is_hold_active(ms(1_200)));

    assert!(!hold.on_composer_focus_changed(false, ms(1_300)));
}

#[test]
fn focus_regain_returns_false_when_nothing_held() {
    let mut hold = ApprovalHold::new();
    hold.on_text_changed(ms(1_000));

    assert!(!hold.on_composer_focus_changed(true, ms(1_200)));
    assert!(hold.composer_focused());
    assert!(hold.is_hold_active(ms(1_200)));
}

#[test]
fn send_started_releases_held_cards_at_once() {
    let mut hold = focused_hold(ms(0));
    hold.on_text_changed(ms(1_000));
    assert!(hold.observe_pending(&ids(&["req-1"]), ms(1_100)));

    assert!(hold.on_send_started());
    assert!(!hold.is_held("req-1"));
    assert!(hold.held_ids().is_empty());
    assert!(!hold.is_hold_active(ms(1_200)));
    assert!(!hold.on_send_started());
}

#[test]
fn shown_card_never_hides_when_typing_resumes() {
    let mut hold = focused_hold(ms(0));
    assert!(!hold.observe_pending(&ids(&["req-1"]), ms(100)));
    assert!(!hold.is_held("req-1"));

    hold.on_text_changed(ms(200));
    assert!(!hold.observe_pending(&ids(&["req-1"]), ms(300)));
    assert!(!hold.is_held("req-1"));
    assert!(hold.held_ids().is_empty());
}

#[test]
fn a15_flow_holds_second_request_until_send() {
    let mut hold = focused_hold(ms(0));
    hold.on_text_changed(ms(1_000));
    assert!(hold.observe_pending(&ids(&["req-1"]), ms(1_200)));
    assert!(hold.is_held("req-1"));

    assert!(hold.on_tick(ms(2_500)));
    assert!(!hold.is_held("req-1"));

    hold.on_text_changed(ms(3_000));
    assert!(hold.observe_pending(&ids(&["req-1", "req-2"]), ms(3_300)));
    assert!(!hold.is_held("req-1"));
    assert!(hold.is_held("req-2"));

    assert!(hold.on_send_started());
    assert!(!hold.is_held("req-1"));
    assert!(!hold.is_held("req-2"));
}

#[test]
fn request_arriving_while_unfocused_shows_at_once() {
    let mut hold = ApprovalHold::new();
    hold.on_text_changed(ms(1_000));

    assert!(!hold.observe_pending(&ids(&["req-1"]), ms(1_100)));
    assert!(!hold.is_held("req-1"));
    assert!(hold.held_ids().is_empty());
    assert!(!hold.is_hold_active(ms(1_100)));
}

#[test]
fn request_pending_on_thread_open_shows_at_once() {
    let mut hold = focused_hold(ms(0));
    hold.on_text_changed(ms(1_000));
    assert!(hold.observe_pending(&ids(&["old-req"]), ms(1_100)));

    hold.on_thread_opened();

    assert!(hold.composer_focused());
    assert!(hold.held_ids().is_empty());
    assert!(!hold.is_hold_active(ms(1_200)));
    assert!(!hold.observe_pending(&ids(&["existing-req"]), ms(1_200)));
    assert!(!hold.is_held("existing-req"));
}

#[test]
fn thread_open_preserves_unfocused_state() {
    let mut hold = ApprovalHold::new();
    hold.on_text_changed(ms(1_000));

    hold.on_thread_opened();

    assert!(!hold.composer_focused());
    assert!(!hold.is_hold_active(ms(1_100)));
}

#[test]
fn ended_pending_requests_are_removed_from_held_and_shown() {
    let mut hold = focused_hold(ms(0));
    assert!(!hold.observe_pending(&ids(&["shown-req"]), ms(100)));

    hold.on_text_changed(ms(200));
    assert!(hold.observe_pending(&ids(&["shown-req", "held-req"]), ms(300)));
    assert!(hold.is_held("held-req"));

    assert!(hold.observe_pending(&ids(&[]), ms(400)));
    assert!(hold.held_ids().is_empty());

    assert!(hold.observe_pending(&ids(&["shown-req"]), ms(500)));
    assert!(hold.is_held("shown-req"));
}

#[test]
fn observe_pending_returns_false_when_held_set_unchanged() {
    let mut hold = focused_hold(ms(0));
    hold.on_text_changed(ms(1_000));

    assert!(hold.observe_pending(&ids(&["req-1"]), ms(1_100)));
    assert!(!hold.observe_pending(&ids(&["req-1"]), ms(1_200)));
}

#[test]
fn observe_pending_releases_expired_held_request() {
    let mut hold = focused_hold(ms(0));
    hold.on_text_changed(ms(1_000));
    assert!(hold.observe_pending(&ids(&["req-1"]), ms(1_100)));

    assert!(hold.observe_pending(&ids(&["req-1"]), ms(2_500)));
    assert!(!hold.is_held("req-1"));
    assert!(hold.held_ids().is_empty());
}

#[test]
fn hold_stays_active_when_now_precedes_last_text_change() {
    let mut hold = focused_hold(ms(0));
    hold.on_text_changed(ms(2_000));

    assert!(hold.is_hold_active(ms(1_000)));
}
