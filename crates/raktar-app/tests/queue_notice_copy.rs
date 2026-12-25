//! Window tests for shared copy control, text selection, wrapping, activation and B73
//! focus recovery on the standing queue edit notice. Spec 13 E19 and 08 B72, B73.

mod support;

use std::sync::Arc;
use std::time::Duration;

use gpui::{
    AnyWindowHandle, Bounds, Modifiers, MouseButton, Pixels, TestAppContext, VisualTestContext,
    point, px, size,
};
use raktar_app::notice_copy_rule::{COPIED_REASON_LABEL, NOTICE_COPIED_DURATION};
use raktar_app::queue_texts;
use raktar_app::shell_runner::ShellEvent;
use raktar_app::shortcuts::{GPUI_PRIMARY_MACOS, GPUI_PRIMARY_OTHER, Platform};
use raktar_wire::ErrorTag;
use serde_json::Value;
use support::composer::*;
use support::queue::*;
use support::stop::{apply_catalog, catalog, draw_settled};

const SMALL_WIDTH: f32 = 400.0;
const SMALL_HEIGHT: f32 = 360.0;
const MIN_READABLE_TEXT_WIDTH: f32 = 160.0;
const OVERLAP_TOLERANCE: f32 = 0.5;
const COMPOSER_SEND_ID: &str = "composer-send";
const EDIT_Q1_ID: &str = "queue-edit-q1";
const ROLE_BUTTON: &str = "Button";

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

fn open_queue_window(
    cx: &mut TestAppContext,
    name: &str,
) -> (
    TempDir,
    AnyWindowHandle,
    VisualTestContext,
    Arc<RecordingQueueCall>,
) {
    let (dir, window, mut visual) = open_window(cx, name, |_| {});
    setup_thread(&mut visual, window, two_queued(TEXT_1, TEXT_2));
    let queue = Arc::new(RecordingQueueCall::default());
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_environment_data(live_environment(), cx);
        view.set_queue_call(queue.clone());
    });
    apply_catalog(&mut visual, window, catalog(ACTIVE_RUN, "running"));
    draw_settled(&mut visual);
    (dir, window, visual, queue)
}

fn trigger_refused_queue_edit(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    queue: &RecordingQueueCall,
    reason: &str,
) {
    let edit_btn = visual.debug_bounds(EDIT_Q1_ID).expect("edit button");
    visual.simulate_click(edit_btn.center(), Modifiers::none());
    draw_settled(visual);
    set_composer_text(visual, window, "updated queued text");
    let save_btn = visual.debug_bounds(COMPOSER_SEND_ID).expect("save button");
    visual.simulate_click(save_btn.center(), Modifiers::none());
    draw_settled(visual);
    let edits = queue.edits();
    let (cmd_id, attempt_id, _) = edits.last().expect("edit command").clone();
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_shell_event(
            ShellEvent::EditQueuedMessage {
                command_id: cmd_id,
                attempt_id,
                result: Err(server_error(ErrorTag::InvalidRequest, reason)),
            },
            Duration::ZERO,
            cx,
        );
    });
    draw_settled(visual);
}

fn count_button_labels(tree: &str, expected: &str) -> usize {
    let Ok(root) = serde_json::from_str::<Value>(tree) else {
        return 0;
    };
    let Some(nodes) = root.get("nodes").and_then(Value::as_object) else {
        return 0;
    };
    nodes
        .values()
        .filter(|node| {
            let aria = node.get("aria");
            aria.and_then(|a| a.get("role")).and_then(Value::as_str) == Some(ROLE_BUTTON)
                && aria.and_then(|a| a.get("label")).and_then(Value::as_str) == Some(expected)
        })
        .count()
}

fn rects_overlap(a: Bounds<Pixels>, b: Bounds<Pixels>) -> bool {
    a.origin.x.as_f32() + OVERLAP_TOLERANCE < b.right().as_f32()
        && b.origin.x.as_f32() + OVERLAP_TOLERANCE < a.right().as_f32()
        && a.origin.y.as_f32() + OVERLAP_TOLERANCE < b.bottom().as_f32()
        && b.origin.y.as_f32() + OVERLAP_TOLERANCE < a.bottom().as_f32()
}

fn assert_queue_notice_fits_small_window(visual: &mut VisualTestContext, label: &str) {
    let selectors = [
        queue_texts::EDIT_NOTICE_TEXT_ID,
        queue_texts::EDIT_NOTICE_COPY_ID,
        queue_texts::EDIT_NOTICE_CLOSE_ID,
    ];
    let text = visual
        .debug_bounds(queue_texts::EDIT_NOTICE_TEXT_ID)
        .expect("queue notice text");
    assert!(
        text.size.width.as_f32() >= MIN_READABLE_TEXT_WIDTH,
        "{label}: text too narrow: {text:?}"
    );
    let rects: Vec<(&str, Bounds<Pixels>)> = selectors
        .iter()
        .map(|sel| {
            let b = visual
                .debug_bounds(sel)
                .unwrap_or_else(|| panic!("{label}: missing {sel}"));
            assert!(
                b.origin.x.as_f32() >= -OVERLAP_TOLERANCE
                    && b.right().as_f32() <= SMALL_WIDTH + OVERLAP_TOLERANCE
                    && b.origin.y.as_f32() >= -OVERLAP_TOLERANCE
                    && b.bottom().as_f32() <= SMALL_HEIGHT + OVERLAP_TOLERANCE,
                "{label}: {sel} out of {SMALL_WIDTH}x{SMALL_HEIGHT}: {b:?}"
            );
            (*sel, b)
        })
        .collect();
    for i in 0..rects.len() {
        for j in (i + 1)..rects.len() {
            assert!(
                !rects_overlap(rects[i].1, rects[j].1),
                "{label}: {} overlaps {}",
                rects[i].0,
                rects[j].0
            );
        }
    }
}

#[gpui::test]
fn queue_notice_copies_reason_only_shows_copied_briefly_and_has_no_second_copy_button(
    cx: &mut TestAppContext,
) {
    let (_dir, window, mut visual, queue) = open_queue_window(cx, "queue-notice-copy");
    let reason = "queue lock held by another worker";
    trigger_refused_queue_edit(&mut visual, window, &queue, reason);

    let tree = support::a11y_tree(&mut visual);
    assert_eq!(
        count_button_labels(&tree, queue_texts::EDIT_NOTICE_COPY_ARIA_LABEL),
        1
    );
    assert!(visual.debug_bounds("notice-copy-0").is_none());
    assert!(visual.debug_bounds("notice-reason-copy-0").is_none());

    let copy = visual
        .debug_bounds(queue_texts::EDIT_NOTICE_COPY_ID)
        .expect("queue notice copy button");
    visual.simulate_click(copy.center(), Modifiers::none());
    draw_settled(&mut visual);
    assert_eq!(
        visual.read_from_clipboard().and_then(|item| item.text()),
        Some(reason.to_string())
    );
    assert!(support::a11y_tree(&mut visual).contains(COPIED_REASON_LABEL));
    advance(&mut visual, NOTICE_COPIED_DURATION);
    assert!(!current_a11y_tree(&mut visual).contains(COPIED_REASON_LABEL));
}

#[gpui::test]
fn queue_notice_text_is_selectable_and_wraps_cleanly_at_400x360(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, queue) = open_queue_window(cx, "queue-notice-select-wrap");
    let reason = "queue update refused due to stale revision";
    trigger_refused_queue_edit(&mut visual, window, &queue, reason);

    let bounds = visual
        .debug_bounds(queue_texts::EDIT_NOTICE_TEXT_ID)
        .expect("queue notice text bounds");
    let line_y = bounds.origin.y + px(8.0);
    let start = point(bounds.origin.x + px(16.0), line_y);
    let end = point(bounds.origin.x + px(120.0), line_y);
    visual.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    visual.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::none());
    visual.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
    draw_settled(&mut visual);
    visual.simulate_keystrokes(&primary_copy_key());
    let selected = visual
        .read_from_clipboard()
        .and_then(|item| item.text())
        .expect("selected queue notice text");
    assert!(!selected.is_empty());
    assert!(queue_texts::edit_refused_text(reason).contains(&selected));

    visual.simulate_resize(size(px(SMALL_WIDTH), px(SMALL_HEIGHT)));
    draw_settled(&mut visual);
    assert_queue_notice_fits_small_window(&mut visual, "Queue+Copy");
    let copy = visual
        .debug_bounds(queue_texts::EDIT_NOTICE_COPY_ID)
        .expect("copy button");
    visual.simulate_click(copy.center(), Modifiers::none());
    draw_settled(&mut visual);
    assert_queue_notice_fits_small_window(&mut visual, "Queue+Copied");
}

#[gpui::test]
fn queue_notice_text_focus_survives_activation_and_recovers_to_composer_on_close(
    cx: &mut TestAppContext,
) {
    let (_dir, window, mut visual, queue) = open_queue_window(cx, "queue-notice-focus");
    trigger_refused_queue_edit(&mut visual, window, &queue, "stale state");

    let text = visual
        .debug_bounds(queue_texts::EDIT_NOTICE_TEXT_ID)
        .expect("queue notice text");
    visual.simulate_click(text.center(), Modifiers::none());
    draw_settled(&mut visual);
    let notice_focus = visual
        .update(|w, cx| w.focused(cx))
        .expect("queue notice text focus");
    assert!(!composer_focused(&mut visual, window));

    visual.deactivate_window();
    draw_settled(&mut visual);
    support::activate(&mut visual);
    draw_settled(&mut visual);
    assert_eq!(
        visual.update(|w, cx| w.focused(cx)),
        Some(notice_focus),
        "window reactivation must leave focus in queue notice text"
    );
    assert!(!composer_focused(&mut visual, window));

    with_main_view(&mut visual, window, |view, _window, cx| {
        view.close_queue_edit_notice(cx);
    });
    draw_settled(&mut visual);
    assert!(
        composer_focused(&mut visual, window),
        "B73 must recover focus to composer when queue notice disappears"
    );
}
