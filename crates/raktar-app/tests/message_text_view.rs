mod support;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use gpui::{Bounds, Modifiers, MouseButton, Pixels, TestAppContext, VisualTestContext, point, px};
use raktar_app::message_text_model::{COPY_CONFIRMATION_DURATION, PARSE_MIN_INTERVAL};
use raktar_app::message_text_view::MessageTextView;
use raktar_app::shortcuts::{GPUI_PRIMARY_MACOS, GPUI_PRIMARY_OTHER, Platform};

fn table_view<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
) -> (gpui::Entity<MessageTextView>, &'a mut VisualTestContext) {
    let (view, visual) = cx.add_window_view(|_, cx| MessageTextView::new(text, false, cx));
    support::activate(visual);
    support::draw(visual);
    (view, visual)
}

fn table_cell(cx: &mut VisualTestContext, row: usize, cell: usize) -> Bounds<Pixels> {
    let selector: &'static str =
        Box::leak(format!("message-text-table-cell-0-{row}-{cell}").into_boxed_str());
    cx.debug_bounds(selector).expect("table cell")
}

fn assert_columns_aligned(cx: &mut VisualTestContext, rows: usize, cols: usize) {
    for col in 0..cols {
        let first_left = table_cell(cx, 0, col).origin.x.as_f32();
        let first_width = table_cell(cx, 0, col).size.width.as_f32();
        let first_right = table_cell(cx, 0, col).right().as_f32();
        for row in 1..rows {
            let next = table_cell(cx, row, col);
            assert!((next.origin.x.as_f32() - first_left).abs() < 0.1);
            assert!((next.size.width.as_f32() - first_width).abs() < 0.1);
        }
        if col + 1 < cols {
            let next_left = table_cell(cx, 0, col + 1).origin.x.as_f32();
            assert!((first_right - next_left).abs() < 0.1);
        }
        for row in 0..rows {
            let text_id = 1 + row * cols + col;
            let text_selector: &'static str =
                Box::leak(format!("message-text-selectable-{text_id}").into_boxed_str());
            if let Some(text) = cx.debug_bounds(text_selector) {
                let cell_right = table_cell(cx, row, col).right().as_f32();
                assert!(
                    text.right().as_f32() <= cell_right + 0.1,
                    "text leaves cell"
                );
            }
        }
    }
}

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
fn b48_a14_picture_with_web_address_starts_no_network_request(cx: &mut TestAppContext) {
    let requests = Arc::new(AtomicUsize::new(0));
    let count = requests.clone();
    let client: Arc<dyn gpui::http_client::HttpClient> =
        gpui::http_client::FakeHttpClient::create(move |_request| {
            count.fetch_add(1, Ordering::SeqCst);
            async move { Err(std::io::Error::other("the test blocks the network").into()) }
        });
    cx.update(|cx| cx.set_http_client(client));
    let text = "Look at this answer.\n\n![invented diagram](https://example.com/pic.png)";
    let (_view, cx) = cx.add_window_view(|_, cx| MessageTextView::new(text, false, cx));
    support::activate(cx);
    let tree = support::a11y_tree(cx);
    assert_eq!(requests.load(Ordering::SeqCst), 0);
    assert!(tree.contains("invented diagram"));
    assert!(!tree.contains("example.com"));
}

#[gpui::test]
fn b48_task_list_marks_show_open_and_done(cx: &mut TestAppContext) {
    let text = "- [x] finished task\n- [ ] remaining task";
    let (_view, cx) = cx.add_window_view(|_, cx| MessageTextView::new(text, false, cx));
    support::activate(cx);
    let tree = support::a11y_tree(cx);
    assert!(tree.contains("☑ finished task"));
    assert!(tree.contains("☐ remaining task"));
}

#[gpui::test]
fn b49_b68_b69_a20_code_head_shows_language_or_path(cx: &mut TestAppContext) {
    let text = "```rust title=src/main.rs\nfn main() {}\n```\n\n```rust lib.rs file=src/main.rs\nfn main() {}\n```\n\n```rust ./src/lib.rs\nfn main() {}\n```\n\n```rust /src/lib.rs\nfn main() {}\n```\n\n```src/main.rs\nfn main() {}\n```\n\n```\nplain\n```";
    let (_view, cx) = cx.add_window_view(|_, cx| MessageTextView::new(text, false, cx));
    support::activate(cx);
    let tree = support::a11y_tree(cx);
    assert!(tree.contains("\"role\": \"Code\""));
    for label in ["src/main.rs", "./src/lib.rs", "rust", "text"] {
        assert!(
            tree.contains(&format!("\"label\": \"{label}\"")),
            "missing {label}"
        );
    }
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
    assert_columns_aligned(cx, 2, 2);
    assert!(support::a11y_tree(cx).contains("\"role\": \"Table\""));
}

#[gpui::test]
fn b48_a14_table_columns_share_one_width_per_column(cx: &mut TestAppContext) {
    let text = "| Head | State |\n| - | - |\n| one | longer text |\n| much longer | x |";
    let (_view, cx) = table_view(cx, text);
    assert_columns_aligned(cx, 3, 2);
}

#[gpui::test]
fn b48_a14_table_row_with_fewer_cells_gets_empty_cells(cx: &mut TestAppContext) {
    let text = "| First | Second |\n| - | - |\n| only |\n";
    let (_view, cx) = table_view(cx, text);
    assert_columns_aligned(cx, 2, 2);
    assert!(table_cell(cx, 1, 1).size.height.as_f32() > 0.0);
    let tree = support::a11y_tree(cx);
    assert!(tree.contains("\"role\": \"ColumnHeader\""));
}

#[gpui::test]
fn b48_a14_table_row_with_more_cells_keeps_text(cx: &mut TestAppContext) {
    let text = "| First |\n| - |\n| one | two | three |\n";
    let (_view, cx) = table_view(cx, text);
    assert_columns_aligned(cx, 2, 3);
    let tree = support::a11y_tree(cx);
    assert!(tree.contains("three") && tree.contains("\"role\": \"Cell\""));
}

#[gpui::test]
fn b48_a14_table_bold_and_code_columns_align(cx: &mut TestAppContext) {
    let text =
        "| Head | Other |\n| - | - |\n| **bold text** | `code` |\n| plain | longer words |\n";
    let (_view, cx) = table_view(cx, text);
    assert_columns_aligned(cx, 3, 2);
}

fn select_text(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx.debug_bounds(selector).expect("selectable cell");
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
}

#[gpui::test]
fn b62_a14_selection_over_two_table_cells(cx: &mut TestAppContext) {
    let text = "| First | Second |\n| - | - |\n| alpha beta | gamma delta |\n";
    let (view, cx) = table_view(cx, text);
    select_text(cx, "message-text-selectable-3");
    let first = view
        .read_with(cx, |view, _| {
            view.model().selected_text().map(str::to_string)
        })
        .expect("first cell selection");
    assert!(!first.is_empty() && first.contains("alpha"));
    select_text(cx, "message-text-selectable-4");
    let second = view
        .read_with(cx, |view, _| {
            view.model().selected_text().map(str::to_string)
        })
        .expect("second cell selection");
    assert!(!second.is_empty() && second.contains("gamma"));
    cx.simulate_keystrokes("secondary-c");
    let clipboard = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(clipboard, Some(second));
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
