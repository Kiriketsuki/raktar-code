mod support;

use gpui::{Modifiers, MouseButton, TestAppContext, point, px};
use raktar_app::message_text_model::{COPY_CONFIRMATION_DURATION, PARSE_MIN_INTERVAL};
use raktar_app::message_text_view::MessageTextView;
use raktar_app::shortcuts::{GPUI_PRIMARY_MACOS, GPUI_PRIMARY_OTHER, Platform};

#[gpui::test]
fn b48_b49_a11y_roles_marks_and_no_image_load(cx: &mut TestAppContext) {
    let text = "# Head\n\n**bold** *italic* ~~strike~~ `code`\n\n- item\n\n> quote\n\n| a | b |\n| - | - |\n| 1 | 2 |\n\n![alt words](https://example.com/pic.png)\n\n```rust title=\"My file\"\nfn main() {}\n```";
    let (_view, cx) = cx.add_window_view(|_, cx| MessageTextView::new(text, false, cx));
    support::activate(cx);
    let tree = support::a11y_tree(cx);
    for role in [
        "\"role\": \"Heading\"",
        "\"role\": \"List\"",
        "\"role\": \"ListItem\"",
        "\"role\": \"Blockquote\"",
        "\"role\": \"Table\"",
        "\"role\": \"ColumnHeader\"",
        "\"role\": \"Cell\"",
        "\"role\": \"Code\"",
    ] {
        assert!(tree.contains(role), "missing {role}");
    }
    assert!(tree.contains("My file"));
    assert!(tree.contains("Line wrap"));
    assert!(tree.contains("Copy code"));
    assert!(tree.contains("alt words"));
    assert!(!tree.contains("example.com"));
}

#[gpui::test]
fn b48_a14_wide_table_scrolls_in_own_box(cx: &mut TestAppContext) {
    let long = "cell".repeat(200);
    let text = format!("| a | b |\n| - | - |\n| {long} | 2 |");
    let (_view, cx) = cx.add_window_view(|_, cx| MessageTextView::new(text, false, cx));
    support::activate(cx);
    support::draw(cx);
    let inner = cx
        .debug_bounds("message-text-table-inner-0")
        .expect("table inner");
    let outer = cx
        .debug_bounds("message-text-table-scroll-0")
        .expect("table scroll");
    assert!(inner.size.width > outer.size.width);
    assert!(support::a11y_tree(cx).contains("\"role\": \"Table\""));
}

#[gpui::test]
fn b49_b61_a14_wrap_copy_and_code_title(cx: &mut TestAppContext) {
    let line = "x".repeat(1800);
    let text = format!("```rust title=\"My file\"\n{line}\n```");
    let (view, cx) = cx.add_window_view(|_, cx| MessageTextView::new(text, false, cx));
    support::activate(cx);
    support::draw(cx);
    let tree = support::a11y_tree(cx);
    assert!(tree.contains("My file") && tree.contains("Line wrap") && tree.contains("Copy code"));
    let wrapped = cx
        .debug_bounds("message-text-selectable-0")
        .expect("code text")
        .size
        .height;
    let wrap_button = cx.debug_bounds("message-text-wrap-0").expect("wrap button");
    cx.simulate_click(wrap_button.center(), Modifiers::none());
    support::draw(cx);
    assert!(!view.read_with(cx, |view, _| view.model().wrap_enabled(0)));
    let unwrapped = cx
        .debug_bounds("message-text-selectable-0")
        .expect("code text")
        .size
        .height;
    assert!(unwrapped < wrapped);
    let copy_button = cx.debug_bounds("message-text-copy-0").expect("copy button");
    cx.simulate_click(copy_button.center(), Modifiers::none());
    support::draw(cx);
    let clipboard = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(clipboard, Some(line));
    assert!(support::a11y_tree(cx).contains("Copied"));
    cx.executor().advance_clock(COPY_CONFIRMATION_DURATION);
    cx.run_until_parked();
    support::draw(cx);
    assert!(!support::a11y_tree(cx).contains("Copied"));
}

#[gpui::test]
fn b62_a14_selection_and_copy_shortcut(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| {
        MessageTextView::new("alpha beta gamma\n\nsecond block", false, cx)
    });
    support::activate(cx);
    support::draw(cx);
    let bounds = cx
        .debug_bounds("message-text-selectable-0")
        .expect("paragraph");
    cx.simulate_mouse_down(
        point(bounds.origin.x + px(1.0), bounds.center().y),
        MouseButton::Left,
        Modifiers::none(),
    );
    cx.simulate_mouse_move(
        point(bounds.right() - px(1.0), bounds.center().y),
        Some(MouseButton::Left),
        Modifiers::none(),
    );
    cx.simulate_mouse_up(
        point(bounds.right() - px(1.0), bounds.center().y),
        MouseButton::Left,
        Modifiers::none(),
    );
    support::draw(cx);
    let selected = view
        .read_with(cx, |view, _| {
            view.model().selected_text().map(str::to_string)
        })
        .expect("selection");
    assert!(!selected.is_empty() && selected.contains("alpha") && !selected.contains("second"));
    let copy = match Platform::current() {
        Platform::MacOs => format!("{GPUI_PRIMARY_MACOS}-c"),
        Platform::Other => format!("{GPUI_PRIMARY_OTHER}-c"),
    };
    cx.simulate_keystrokes(&copy);
    let clipboard = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(clipboard, Some(selected));
}

#[gpui::test]
fn b24_512_kib_growing_text_parses_off_the_frame_path(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| MessageTextView::new("", false, cx));
    support::activate(cx);
    let line = "word ".repeat(40);
    let mut first = String::from("## Start\n\n");
    while first.len() < 512 * 1024 {
        first.push_str(&line);
        first.push_str("\n\n");
    }
    let second = format!("{first}tail mark");
    assert!(second.len() >= 512 * 1024);
    view.update_in(cx, |view, _window, cx| {
        view.set_text(first, cx);
        view.set_text(second, cx);
    });
    let before = view.read_with(cx, |view, _| {
        (view.model().generation(), view.model().applied_generation())
    });
    assert_eq!(before.0, 2);
    assert_eq!(before.1, 0);
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    let after_draw = view.read_with(cx, |view, _| view.model().applied_generation());
    assert_eq!(after_draw, 0);
    cx.run_until_parked();
    cx.executor().advance_clock(PARSE_MIN_INTERVAL);
    cx.run_until_parked();
    let after = view.read_with(cx, |view, _| {
        (view.model().generation(), view.model().applied_generation())
    });
    assert_eq!(after.0, after.1);
    assert!(!view.read_with(cx, |view, _| view.model().blocks().is_empty()));
}

#[gpui::test]
fn r1_2_m2_deep_nesting_renders_without_stack_overflow(cx: &mut TestAppContext) {
    let quotes = format!("{}x", "> ".repeat(10_000));
    let lists = format!("{}x", "- ".repeat(10_000));
    let mixed = format!("{}x", "> - ".repeat(5_000));
    let text = format!("{quotes}\n\n{lists}\n\n{mixed}\n");
    let (view, cx) = cx.add_window_view(|_, cx| MessageTextView::new(text, false, cx));
    support::activate(cx);
    support::draw(cx);
    assert!(!view.read_with(cx, |view, _| view.model().blocks().is_empty()));
}
