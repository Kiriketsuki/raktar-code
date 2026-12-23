use raktar_app::notices::{NOTICE_DURATION, Notice, NoticeKind, NoticeList, NoticePause};
use std::time::Duration;

fn timed(id: &str, text: &str) -> Notice {
    Notice::timed(id, NoticeKind::Info, text)
}

fn pause() -> NoticePause {
    NoticePause::active()
}

fn pause_with(pointer: Option<&str>, focus: Option<&str>, active: bool) -> NoticePause {
    NoticePause {
        pointer_on: pointer.map(str::to_string),
        focus_on: focus.map(str::to_string),
        window_active: active,
    }
}

fn advance(
    list: NoticeList,
    now_seconds: u64,
    pointer: Option<&str>,
    focus: Option<&str>,
    active: bool,
) -> NoticeList {
    list.advance(
        Duration::from_secs(now_seconds),
        &pause_with(pointer, focus, active),
    )
}

fn ids(list: &NoticeList) -> Vec<&str> {
    list.notices()
        .iter()
        .map(|notice| notice.id.as_str())
        .collect()
}

#[test]
fn b49_notice_list_keeps_three_newest_and_drops_the_oldest() {
    let mut list = NoticeList::new();
    for (id, text) in [
        ("n1", "one"),
        ("n2", "two"),
        ("n3", "three"),
        ("n4", "four"),
    ] {
        list = list.push(timed(id, text), Duration::ZERO, &pause());
    }
    assert_eq!(ids(&list), ["n4", "n3", "n2"]);
}

#[test]
fn b49_timed_notice_ends_after_five_seconds_and_until_removed_stays() {
    let list = NoticeList::new()
        .push(timed("timed", "five seconds"), Duration::ZERO, &pause())
        .push(
            Notice::until_removed("stay", NoticeKind::Warning, "cause"),
            Duration::ZERO,
            &pause(),
        );
    let list = list.advance(NOTICE_DURATION - Duration::from_millis(1), &pause());
    assert_eq!(list.notices().len(), 2);
    let list = list.advance(NOTICE_DURATION, &pause());
    assert_eq!(ids(&list), ["stay"]);
    assert!(list.remove("stay").notices().is_empty());
}

#[test]
fn b49_fourth_notice_drops_oldest_unheld_timed_notice() {
    let held = pause_with(Some("held"), None, true);
    let list = NoticeList::new()
        .push(
            Notice::until_removed("stay", NoticeKind::Warning, "cause"),
            Duration::ZERO,
            &pause(),
        )
        .push(timed("old", "old"), Duration::ZERO, &pause())
        .push(timed("held", "held"), Duration::ZERO, &pause())
        .push(timed("new", "new"), Duration::ZERO, &held);
    assert_eq!(ids(&list), ["new", "held", "stay"]);
}

#[test]
fn b49_fourth_notice_drops_oldest_held_timed_notice_when_rest_stay() {
    let held = pause_with(None, Some("held"), true);
    let list = NoticeList::new()
        .push(
            Notice::until_removed("stay1", NoticeKind::Warning, "cause"),
            Duration::ZERO,
            &pause(),
        )
        .push(timed("held", "held"), Duration::ZERO, &pause())
        .push(
            Notice::until_removed("stay2", NoticeKind::Warning, "cause"),
            Duration::ZERO,
            &pause(),
        )
        .push(timed("new", "new"), Duration::ZERO, &held);
    assert_eq!(ids(&list), ["new", "stay2", "stay1"]);
}

#[test]
fn b49_fourth_notice_drops_oldest_stay_when_no_timed_exist() {
    let mut list = NoticeList::new();
    for id in ["stay1", "stay2", "stay3"] {
        list = list.push(
            Notice::until_removed(id, NoticeKind::Warning, "cause"),
            Duration::ZERO,
            &pause(),
        );
    }
    let list = list.push(timed("new", "new"), Duration::ZERO, &pause());
    assert_eq!(ids(&list), ["new", "stay3", "stay2"]);
}

#[test]
fn b49_new_notice_with_same_id_replaces_it_moves_top_and_gets_full_time() {
    let list = NoticeList::new()
        .push(timed("a", "first"), Duration::ZERO, &pause())
        .push(timed("b", "second"), Duration::ZERO, &pause());
    let list = advance(list, 2, None, None, true);
    let list = list.push(timed("a", "replaced"), Duration::from_secs(2), &pause());
    assert_eq!(ids(&list), ["a", "b"]);
    assert_eq!(
        list.notices()
            .first()
            .map(|notice| (notice.text.as_str(), notice.remaining)),
        Some(("replaced", NOTICE_DURATION))
    );
    assert_eq!(
        list.notices().get(1).map(|notice| notice.remaining),
        Some(NOTICE_DURATION - Duration::from_secs(2))
    );
}

#[test]
fn b50_pointer_focus_and_inactive_window_pause_rules() {
    let list = NoticeList::new()
        .push(timed("a", "first"), Duration::ZERO, &pause())
        .push(timed("b", "second"), Duration::ZERO, &pause());
    let list = advance(list, 10, Some("a"), None, true);
    assert_eq!(list.notices().len(), 1);
    let list = advance(list, 20, None, Some("a"), true);
    let list = advance(list, 30, None, None, false);
    assert_eq!(
        list.notices().first().map(|n| n.remaining),
        Some(NOTICE_DURATION)
    );
    assert!(advance(list, 35, None, None, true).notices().is_empty());
}

#[test]
fn b50_two_pause_causes_hold_until_both_end() {
    let hold = pause_with(Some("a"), Some("a"), true);
    let list = NoticeList::new().push(timed("a", "first"), Duration::ZERO, &pause());
    let list = list.advance(Duration::from_secs(4), &hold);
    let list = advance(list, 10, None, Some("a"), true);
    assert_eq!(
        list.notices().first().map(|n| n.remaining),
        Some(NOTICE_DURATION)
    );
    assert!(advance(list, 15, None, None, true).notices().is_empty());
}

#[test]
fn b49_paused_notice_gives_no_expiry() {
    let list = NoticeList::new().push(timed("a", "first"), Duration::ZERO, &pause());
    let list = advance(list, 4, None, None, true);
    let pointer = pause_with(Some("a"), None, true);
    let inactive = pause_with(None, None, false);
    assert_eq!(list.next_expiry(&pointer), None);
    assert_eq!(list.next_expiry(&inactive), None);
    assert_eq!(list.next_expiry(&pause()), Some(Duration::from_secs(1)));
}
