mod support;

use support::composer::*;

use std::sync::Arc;
use std::time::Duration;

use gpui::{
    AnyWindowHandle, Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext, point, px,
};
use raktar_app::catalog_data::{CatalogData, PresentedRunRow, ProjectRow, ThreadRow};
use raktar_app::notice_copy_rule::{
    COPIED_REASON_LABEL, COPY_REASON_LABEL, NOTICE_COPIED_DURATION,
};
use raktar_app::notice_view::{NoticeHost, StandingNoticeView};
use raktar_app::notices::{Notice, NoticeKind};
use raktar_app::route_view::ThreadData;
use raktar_app::run_failure_notice::{PresentedRunRef, RunFailureNoticeModel};
use raktar_app::run_failure_texts as rf_texts;
use raktar_app::shortcuts::{GPUI_PRIMARY_MACOS, GPUI_PRIMARY_OTHER, Platform};
use raktar_client::ThreadPhase;
use serde_json::{Value, json};

const SECRET_REASON: &str = "secret-path-/private/key";
const RUN_ID: &str = "r1";

fn push(host: &Entity<NoticeHost>, cx: &mut VisualTestContext, notice: Notice) {
    host.update_in(cx, |host, window, cx| host.push(notice, window, cx));
}

fn count(host: &Entity<NoticeHost>, cx: &VisualTestContext) -> usize {
    host.read_with(cx, |host, _| host.notices().len())
}

fn advance(cx: &mut VisualTestContext, duration: Duration) {
    cx.executor().advance_clock(duration);
    cx.run_until_parked();
}

/// Read the already-painted a11y tree without forcing a manual draw.
fn current_a11y_tree(cx: &mut VisualTestContext) -> String {
    cx.update(|window, _| window.debug_a11y_tree_json())
        .unwrap_or_default()
}

fn primary_copy_key() -> String {
    match Platform::current() {
        Platform::MacOs => format!("{GPUI_PRIMARY_MACOS}-c"),
        Platform::Other => format!("{GPUI_PRIMARY_OTHER}-c"),
    }
}

fn drag_select_middle(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx.debug_bounds(selector).expect("selectable text bounds");
    let line_y = bounds.origin.y + px(8.0);
    let start = point(bounds.origin.x + px(24.0), line_y);
    let end = point(bounds.origin.x + px(140.0), line_y);
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
    support::draw(cx);
}

fn run_failure_catalog(run_id: &str, status: &str) -> CatalogData {
    let mut thread = ThreadRow::plain(THREAD_ID, PROJECT_ID, "Release plan");
    thread.presented_run = Some(PresentedRunRow {
        run_id: run_id.to_string(),
        status: status.to_string(),
        ..PresentedRunRow::default()
    });
    CatalogData {
        phase: raktar_client::CatalogPhase::Live,
        projects: vec![ProjectRow {
            project_id: PROJECT_ID.to_string(),
            title: "Harbor".to_string(),
            workspace_root: String::new(),
            updated_at: None,
        }]
        .into(),
        threads: vec![thread].into(),
    }
}

fn apply_failure_projection(visual: &mut VisualTestContext, window: AnyWindowHandle, value: Value) {
    let data = ThreadData {
        environment_id: Some(ENVIRONMENT_ID.to_string()),
        thread_id: THREAD_ID.to_string(),
        revision: 2,
        phase: ThreadPhase::Live,
        has_projection: true,
        failure: None,
        absent: false,
        title: Some("Release plan".to_string()),
        note: None,
        projection: Some(Arc::new(value)),
        item_overrides: None,
    };
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_thread_data(Some(data), cx)
    });
    support::draw(visual);
}

#[gpui::test]
fn a38_b72_error_notice_copies_reason_only_and_reverts_label(cx: &mut TestAppContext) {
    let (host, cx) = cx.add_window_view(NoticeHost::new);
    support::activate(cx);
    let reason = "disk full on target";
    let notice = Notice::timed("err-1", NoticeKind::Error, format!("Save failed: {reason}"))
        .with_reason(reason);
    push(&host, cx, notice);
    support::draw(cx);
    assert!(cx.debug_bounds("notice-copy-0").is_none());
    let copy = cx
        .debug_bounds("notice-reason-copy-0")
        .expect("reason copy button");
    let before_tree = support::a11y_tree(cx);
    assert!(before_tree.contains(COPY_REASON_LABEL));
    cx.simulate_click(copy.center(), Modifiers::none());
    support::draw(cx);
    assert_eq!(
        cx.read_from_clipboard().and_then(|item| item.text()),
        Some(reason.to_string())
    );
    assert!(support::a11y_tree(cx).contains(COPIED_REASON_LABEL));
    advance(cx, NOTICE_COPIED_DURATION);
    assert!(!current_a11y_tree(cx).contains(COPIED_REASON_LABEL));
}

#[gpui::test]
fn a38_b72_drag_selects_notice_text_and_copies_substring(cx: &mut TestAppContext) {
    let (host, cx) = cx.add_window_view(NoticeHost::new);
    support::activate(cx);
    let full = "Rename failed because the branch name already exists";
    push(&host, cx, Notice::timed("sel-1", NoticeKind::Error, full));
    support::draw(cx);
    drag_select_middle(cx, "notice-text-0");
    cx.simulate_keystrokes(&primary_copy_key());
    let copied = cx
        .read_from_clipboard()
        .and_then(|item| item.text())
        .expect("copied substring");
    assert!(!copied.is_empty());
    assert!(full.contains(&copied));
    assert_ne!(copied, full);
}

#[gpui::test]
fn a38_b72_standing_notice_text_is_selectable_and_copyable(cx: &mut TestAppContext) {
    let full = "Connection lost while waiting for the local server";
    let (_view, cx) =
        cx.add_window_view(|_window, _cx| StandingNoticeView::new(NoticeKind::Warning, full));
    support::activate(cx);
    support::draw(cx);
    drag_select_middle(cx, "standing-notice-text");
    cx.simulate_keystrokes(&primary_copy_key());
    let copied = cx
        .read_from_clipboard()
        .and_then(|item| item.text())
        .expect("copied standing substring");
    assert!(!copied.is_empty());
    assert!(full.contains(&copied));
    assert_ne!(copied, full);
}

#[gpui::test]
fn a38_b72_b25_notice_keeps_own_copy_and_no_second_button(cx: &mut TestAppContext) {
    let (host, cx) = cx.add_window_view(NoticeHost::new);
    support::activate(cx);
    let first = Notice::until_removed("m1", NoticeKind::Error, "Not sent: refused")
        .with_reason("refused")
        .with_copy("unsent draft text");
    push(&host, cx, first);
    support::draw(cx);
    assert!(cx.debug_bounds("notice-copy-0").is_some());
    assert!(cx.debug_bounds("notice-reason-copy-0").is_none());
    let copy = cx.debug_bounds("notice-copy-0").expect("message copy");
    cx.simulate_click(copy.center(), Modifiers::none());
    support::draw(cx);
    assert_eq!(
        cx.read_from_clipboard().and_then(|item| item.text()),
        Some("unsent draft text".to_string())
    );
    let second = Notice::until_removed("m2", NoticeKind::Error, "Not sent: offline")
        .with_copy("second unsent")
        .with_reason("offline");
    push(&host, cx, second);
    support::draw(cx);
    assert!(cx.debug_bounds("notice-copy-0").is_some());
    assert!(cx.debug_bounds("notice-reason-copy-0").is_none());
}

#[gpui::test]
fn b72_error_without_reason_and_other_kinds_have_no_copy_control(cx: &mut TestAppContext) {
    let (host, cx) = cx.add_window_view(NoticeHost::new);
    support::activate(cx);
    push(&host, cx, Notice::timed("e1", NoticeKind::Error, "Failed"));
    push(
        &host,
        cx,
        Notice::timed("i1", NoticeKind::Info, "Saved").with_reason("ignored"),
    );
    push(
        &host,
        cx,
        Notice::timed("w1", NoticeKind::Warning, "Careful").with_reason("ignored"),
    );
    support::draw(cx);
    for index in 0..3 {
        let copy_id = Box::leak(format!("notice-copy-{index}").into_boxed_str());
        let reason_id = Box::leak(format!("notice-reason-copy-{index}").into_boxed_str());
        assert!(cx.debug_bounds(copy_id).is_none());
        assert!(cx.debug_bounds(reason_id).is_none());
    }
}

#[gpui::test]
fn b50_error_notice_pauses_on_hover_copy_focus_and_text_focus(cx: &mut TestAppContext) {
    let (host, cx) = cx.add_window_view(NoticeHost::new);
    support::activate(cx);
    let notice = Notice::timed("p1", NoticeKind::Error, "Failed: timeout").with_reason("timeout");
    push(&host, cx, notice);
    support::draw(cx);
    let row = cx.debug_bounds("notice-item-0").expect("row");
    cx.simulate_mouse_move(row.center(), None::<MouseButton>, Modifiers::none());
    advance(cx, Duration::from_secs(10));
    assert_eq!(count(&host, cx), 1);
    cx.simulate_mouse_move(
        point(px(1.0), px(1.0)),
        None::<MouseButton>,
        Modifiers::none(),
    );
    support::draw(cx);
    cx.update(|window, cx| window.focus_next(cx));
    support::draw(cx);
    advance(cx, Duration::from_secs(10));
    assert_eq!(count(&host, cx), 1);
    let text_bounds = cx.debug_bounds("notice-text-0").expect("text");
    cx.simulate_mouse_down(
        point(text_bounds.origin.x + px(4.0), text_bounds.center().y),
        MouseButton::Left,
        Modifiers::none(),
    );
    cx.simulate_mouse_up(
        point(text_bounds.origin.x + px(4.0), text_bounds.center().y),
        MouseButton::Left,
        Modifiers::none(),
    );
    // Move the pointer off the notice so text focus alone holds the timer.
    cx.simulate_mouse_move(
        point(px(1.0), px(1.0)),
        None::<MouseButton>,
        Modifiers::none(),
    );
    support::draw(cx);
    advance(cx, Duration::from_secs(10));
    assert_eq!(count(&host, cx), 1);
    cx.update(|window, cx| window.blur(cx));
    support::draw(cx);
    advance(cx, Duration::from_secs(5));
    assert_eq!(count(&host, cx), 0);
}

#[gpui::test]
fn b47_run_failure_notice_copies_reason_reverts_and_selects_text(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "rf-copy-select", |_| {});
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(connected_snapshot(), Duration::ZERO, cx);
        view.poll_at(Duration::ZERO, cx);
        view.apply_catalog_data(run_failure_catalog(RUN_ID, "failed"), cx);
    });
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_route(thread_route(THREAD_ID), window, cx);
    });
    support::draw(&mut visual);
    assert!(visual.debug_bounds(rf_texts::COPY_ID).is_none());
    apply_failure_projection(
        &mut visual,
        window,
        json!({
            "thread": {"thread_id": THREAD_ID, "title": "Release plan"},
            "runs": [{"run_id": RUN_ID, "ordinal": 1, "status": "failed"}],
            "pending_requests": [],
            "items": [{
                "item_id": "r1-error",
                "run_id": RUN_ID,
                "type": "error",
                "status": "failed",
                "body": {"tag": "agent-error", "message": "model refused the request"}
            }]
        }),
    );
    let copy = visual.debug_bounds(rf_texts::COPY_ID).expect("copy button");
    visual.simulate_click(copy.center(), Modifiers::none());
    support::draw(&mut visual);
    assert_eq!(
        visual.read_from_clipboard().and_then(|item| item.text()),
        Some("Agent error: model refused the request".to_string())
    );
    assert!(support::a11y_tree(&mut visual).contains(COPIED_REASON_LABEL));
    advance(&mut visual, NOTICE_COPIED_DURATION);
    assert!(!current_a11y_tree(&mut visual).contains(COPIED_REASON_LABEL));
    drag_select_middle(&mut visual, rf_texts::TEXT_ID);
    visual.simulate_keystrokes(&primary_copy_key());
    let selected = visual
        .read_from_clipboard()
        .and_then(|item| item.text())
        .expect("selected substring");
    assert!(!selected.is_empty());
    assert!("The run failed: Agent error: model refused the request".contains(&selected));
}

#[test]
fn b72_debug_output_redacts_notice_reason_and_text() {
    let notice = Notice::timed("n1", NoticeKind::Error, format!("Oops: {SECRET_REASON}"))
        .with_reason(SECRET_REASON)
        .with_copy("secret-copy-payload");
    let debug = format!("{notice:?}");
    assert!(!debug.contains(SECRET_REASON));
    assert!(!debug.contains("secret-copy-payload"));
    let mut model = RunFailureNoticeModel::new();
    let projection = json!({
        "runs": [{"run_id": RUN_ID, "ordinal": 1, "status": "failed"}],
        "items": [{
            "item_id": "err",
            "run_id": RUN_ID,
            "type": "error",
            "status": "failed",
            "body": {"tag": "agent-error", "message": SECRET_REASON}
        }]
    });
    let rf = model
        .notice(
            THREAD_ID,
            1,
            Some(PresentedRunRef {
                run_id: RUN_ID,
                status: "failed",
            }),
            Some(&projection),
        )
        .expect("run failure notice");
    let rf_debug = format!("{rf:?}");
    assert!(!rf_debug.contains(SECRET_REASON));
}

#[gpui::test]
fn g6_reused_id_clears_selection(cx: &mut TestAppContext) {
    let (host, cx) = cx.add_window_view(NoticeHost::new);
    support::activate(cx);
    push(
        &host,
        cx,
        Notice::timed("same-id", NoticeKind::Error, "Alpha beta gamma delta"),
    );
    support::draw(cx);
    drag_select_middle(cx, "notice-text-0");
    cx.simulate_keystrokes(&primary_copy_key());
    let first_copy = cx
        .read_from_clipboard()
        .and_then(|item| item.text())
        .expect("first selection");
    assert!(!first_copy.is_empty());

    push(
        &host,
        cx,
        Notice::timed("same-id", NoticeKind::Error, "One two three four"),
    );
    support::draw(cx);
    cx.write_to_clipboard(gpui::ClipboardItem::new_string(
        "sentinel-before-copy".to_string(),
    ));
    cx.simulate_keystrokes(&primary_copy_key());
    assert_eq!(
        cx.read_from_clipboard().and_then(|item| item.text()),
        Some("sentinel-before-copy".to_string())
    );
}

#[gpui::test]
fn g6_outside_release_ends_drag(cx: &mut TestAppContext) {
    let (host, cx) = cx.add_window_view(NoticeHost::new);
    support::activate(cx);
    push(
        &host,
        cx,
        Notice::timed("drag-id", NoticeKind::Error, "One two three four five"),
    );
    support::draw(cx);
    let bounds = cx.debug_bounds("notice-text-0").expect("text bounds");
    let start = point(bounds.origin.x + px(8.0), bounds.origin.y + px(8.0));
    let mid = point(bounds.origin.x + px(64.0), bounds.origin.y + px(8.0));
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(mid, Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(
        point(px(2.0), px(2.0)),
        MouseButton::Left,
        Modifiers::none(),
    );
    support::draw(cx);
    cx.simulate_keystrokes(&primary_copy_key());
    let before_reenter = cx
        .read_from_clipboard()
        .and_then(|item| item.text())
        .expect("before reenter");
    cx.simulate_mouse_move(
        point(bounds.origin.x + px(130.0), bounds.origin.y + px(8.0)),
        Some(MouseButton::Left),
        Modifiers::none(),
    );
    support::draw(cx);
    cx.simulate_keystrokes(&primary_copy_key());
    assert_eq!(
        cx.read_from_clipboard().and_then(|item| item.text()),
        Some(before_reenter)
    );
}

#[gpui::test]
fn g11_label_role_and_repush_dropping_focused_copy_clears_pause(cx: &mut TestAppContext) {
    let (host, cx) = cx.add_window_view(NoticeHost::new);
    support::activate(cx);
    let with_reason =
        Notice::timed("rep-1", NoticeKind::Error, "Failed: reason").with_reason("reason");
    push(&host, cx, with_reason);
    support::draw(cx);

    let tree = support::a11y_tree(cx);
    assert!(
        tree.contains("\"role\": \"Label\""),
        "selectable notice text must expose Role::Label: {tree}"
    );

    // Focus the reason copy button, then replace the same ID with a notice that has no reason.
    cx.update(|window, cx| window.focus_next(cx));
    support::draw(cx);
    advance(cx, Duration::from_secs(10));
    assert_eq!(count(&host, cx), 1);

    push(
        &host,
        cx,
        Notice::timed("rep-1", NoticeKind::Info, "Plain info notice"),
    );
    support::draw(cx);
    advance(cx, Duration::from_secs(6));
    assert_eq!(
        count(&host, cx),
        0,
        "dropped focused copy handle must not keep notice paused"
    );
}
