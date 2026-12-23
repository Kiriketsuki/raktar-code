use raktar_app::notices::{NOTICE_DURATION, Notice, NoticeKind, NoticeList, NoticePause};
use std::time::Duration;
fn timed(id: &str, text: &str) -> Notice {
    Notice::timed(id, NoticeKind::Info, text)
}
fn pause() -> NoticePause {
    NoticePause::active()
}
fn advance(
    list: NoticeList,
    now_seconds: u64,
    pointer: Option<&str>,
    focus: Option<&str>,
    active: bool,
) -> NoticeList {
    let pause = NoticePause {
        pointer_on: pointer.map(str::to_string),
        focus_on: focus.map(str::to_string),
        window_active: active,
    };
    list.advance(Duration::from_secs(now_seconds), &pause)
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
    let ids: Vec<&str> = list.notices().iter().map(|n| n.id.as_str()).collect();
    assert_eq!(ids, ["n4", "n3", "n2"]);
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
    assert_eq!(list.notices().len(), 1);
    assert_eq!(list.notices().first().map(|n| n.id.as_str()), Some("stay"));
    assert!(list.remove("stay").notices().is_empty());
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
