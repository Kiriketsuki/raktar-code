//! Group B timeline row, streaming growth, and Markdown rendering tests for issue #477.

mod support;

use std::time::Duration;

use gpui::{
    AnyWindowHandle, Background, Bounds, FontStyle, FontWeight, Modifiers, MouseButton, Pixels,
    TestAppContext, VisualTestContext, point, px, rgb,
};
use raktar_app::catalog_data::{CatalogData, PresentedRunRow, ProjectRow, ThreadRow};
use raktar_app::message_text_model::PARSE_MIN_INTERVAL;
use raktar_app::message_text_view::MessageTextView;
use raktar_app::route_view::ThreadData;
use raktar_app::run_failure_texts;
use raktar_app::texts;
use raktar_app::theme::{RULE_THICKNESS, STRIKETHROUGH_THICKNESS, Theme};
use raktar_app::tool_row_texts;
use raktar_client::CatalogPhase;
use serde_json::{Value, json};
use support::composer::{
    PROJECT_ID, THREAD_ID, connected_snapshot, open_window, thread_data, thread_route, user_item,
    with_main_view,
};
use support::recording_text_system::{RecordingTextSystem, test_context};

const DRAW_PASSES: usize = 3;
const PIXEL_TOLERANCE: f32 = 1.0;
const RULE_HEIGHT_TOLERANCE: f32 = 0.5;
const MIN_RULE_WIDTH: f32 = 100.0;
const DRAG_INSET: f32 = 4.0;
const RUN_ID: &str = "r1";
const PROJECT_TITLE: &str = "Harbor Notes";
const THREAD_TITLE: &str = "Timeline checks";
const TIMESTAMP: &str = "2026-12-23T18:00:00Z";
const THOUGHT_ID: &str = "th1";
const ERROR_ID: &str = "e1";
const COMMAND_ID: &str = "c1";
const COMMAND_TWO_ID: &str = "c2";
const ASSISTANT_ID: &str = "a1";
const USER_ID: &str = "u1";
const TIMELINE_BODY_SELECTOR: &str = "timeline-body";
const USER_TEXT_SELECTOR: &str = "timeline-user-text-u1";
const THOUGHT_ROW_SELECTOR: &str = "timeline-tool-row-th1";
const THOUGHT_HEADER_SELECTOR: &str = "timeline-tool-header-th1";
const THOUGHT_DETAIL_SELECTOR: &str = "timeline-tool-detail-th1";
const THOUGHT_PARAGRAPH_SELECTOR: &str = "message-text-selectable-1";
const ERROR_ROW_SELECTOR: &str = "timeline-tool-row-e1";
const ERROR_ICON_SELECTOR: &str = "timeline-tool-icon-error-e1";
const ERROR_TEXT_SELECTOR: &str = "timeline-tool-text-e1";
const COMMAND_HEADER_SELECTOR: &str = "timeline-tool-header-c1";
const COMMAND_TWO_HEADER_SELECTOR: &str = "timeline-tool-header-c2";
const COMMAND_DETAIL_SELECTOR: &str = "timeline-tool-detail-c1";
const COMMAND_DETAIL_TEXT_SELECTOR: &str = "timeline-tool-detail-text-c1";
const COMMAND_FOLD_SELECTOR: &str = "timeline-fold-row-fold:group:r1:c1";
const USER_ROW_SELECTOR: &str = "timeline-row-u1";
const ASSISTANT_ROW_SELECTOR: &str = "timeline-row-a1";
const ASSISTANT_SECOND_BLOCK_SELECTOR: &str = "timeline-row-a1-1";
const MARKDOWN_FIRST_SELECTOR: &str = "message-text-selectable-0";
const MARKDOWN_AFTER_RULE_SELECTOR: &str = "message-text-selectable-2";
const THOUGHT_MARKDOWN: &str = "# Thought heading\n\n**bold** *italic* `code`\n\n- step\n\n> note";
const THOUGHT_PARAGRAPH_EXACT: &str = "bold italic code";
const THOUGHT_FORBIDDEN_MARKS: [&str; 6] =
    ["**", "*italic*", "`code`", "# Thought", "- step", "> note"];
const ERROR_TAG: &str = "agent-error";
const ERROR_SAFE_MESSAGE: &str = "bad\u{2400}output\u{241B}[31m";
const COMMAND_CLEAN_TITLE: &str = "Run check";
const COMMAND_RAW_INPUT: &str = "\u{001B}[32mecho ok\u{001B}[0m";
const COMMAND_SAFE_INPUT: &str = "\u{241B}[32mecho ok\u{241B}[0m";
const COMMAND_CLEAN_OUTPUT: &str = "done";
const COMMAND_RAW_TITLE: &str = "\u{001B}[31mtitle-ansi\u{001B}[0m";
const COMMAND_SAFE_TITLE: &str = "\u{241B}[31mtitle-ansi\u{241B}[0m";
const COMMAND_PLAIN_INPUT: &str = "plain";
const INITIAL_THOUGHT_TEXT: &str = "First thought";
const INITIAL_ANSWER_TEXT: &str = "First answer";
const GROWN_THOUGHT_PARAGRAPHS: usize = 2;
const GROWN_ANSWER_REPEATS: usize = 8;
const MARKDOWN_SAMPLE: &str = "**bold** *slanted* ~~struck~~\n\n---\n\nafter rule";
const MARKDOWN_FIRST_EXACT: &str = "bold slanted struck";
const MARKDOWN_AFTER_EXACT: &str = "after rule";
const MARKDOWN_FORBIDDEN_MARKS: [&str; 4] = ["**", "*", "~~", "---"];
const ESC_CHAR: char = '\u{001B}';
const NUL_CHAR: char = '\u{0000}';

fn copy_shortcut() -> &'static str {
    if cfg!(target_os = "macos") {
        "cmd-c"
    } else {
        "ctrl-c"
    }
}

fn draw_settled(visual: &mut VisualTestContext) {
    (0..DRAW_PASSES).for_each(|_| support::draw(visual));
}

fn must_bounds(visual: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
    visual
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("missing bounds for {selector}"))
}

fn catalog_with_run(status: &str) -> CatalogData {
    let mut thread = ThreadRow::plain(THREAD_ID, PROJECT_ID, THREAD_TITLE);
    thread.presented_run = Some(PresentedRunRow {
        run_id: RUN_ID.to_string(),
        status: status.to_string(),
        ..PresentedRunRow::default()
    });
    CatalogData {
        phase: CatalogPhase::Live,
        projects: vec![ProjectRow {
            project_id: PROJECT_ID.into(),
            title: PROJECT_TITLE.into(),
            workspace_root: String::new(),
            updated_at: None,
        }]
        .into(),
        threads: vec![thread].into(),
    }
}

fn run_projection(status: &str, items: Vec<Value>) -> Value {
    json!({
        "thread": {"thread_id": THREAD_ID, "title": THREAD_TITLE, "status": status},
        "runs": [{"run_id": RUN_ID, "thread_id": THREAD_ID, "ordinal": 1, "user_message_id": USER_ID, "status": status, "provider": "fake", "model": "model", "requested_at": TIMESTAMP, "started_at": null, "completed_at": null, "on_hold": false}],
        "pending_requests": [], "items": items
    })
}

fn open_thread_with_items(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    run_status: &str,
    items: Vec<Value>,
) {
    let catalog = catalog_with_run(run_status);
    let data = ThreadData {
        revision: 1,
        title: Some(THREAD_TITLE.into()),
        ..thread_data(THREAD_ID, run_projection(run_status, items))
    };
    with_main_view(visual, window, |view, window, cx| {
        view.apply_shell_event(connected_snapshot(), Duration::ZERO, cx);
        view.poll_at(Duration::ZERO, cx);
        view.apply_catalog_data(catalog, cx);
        view.open_route(thread_route(THREAD_ID), window, cx);
        view.apply_thread_data(Some(data), cx);
    });
    support::activate(visual);
    draw_settled(visual);
}

fn reasoning_item(id: &str, ord: u64, status: &str, text: &str) -> Value {
    json!({"item_id": id, "thread_id": THREAD_ID, "run_id": RUN_ID, "ordinal": ord, "type": "reasoning", "status": status, "body": {"text": text, "created_at": TIMESTAMP}, "updated_at": TIMESTAMP})
}

fn error_item(id: &str, ord: u64, tag: &str, message: &str) -> Value {
    json!({"item_id": id, "thread_id": THREAD_ID, "run_id": RUN_ID, "ordinal": ord, "type": "error", "status": "failed", "body": {"tag": tag, "message": message, "created_at": TIMESTAMP}, "updated_at": TIMESTAMP})
}

fn command_item(id: &str, ord: u64, title: &str, input: &str, output: &str) -> Value {
    json!({"item_id": id, "thread_id": THREAD_ID, "run_id": RUN_ID, "ordinal": ord, "type": "command", "status": "running", "body": {"title": title, "input": input, "output": output, "created_at": TIMESTAMP}, "updated_at": TIMESTAMP})
}

fn assistant_item(id: &str, ord: u64, status: &str, text: &str) -> Value {
    json!({"item_id": id, "thread_id": THREAD_ID, "run_id": RUN_ID, "ordinal": ord, "type": "message", "status": status, "body": {"role": "assistant", "maker": "agent", "text": text, "created_at": TIMESTAMP}, "updated_at": TIMESTAMP})
}

fn click_selector(visual: &mut VisualTestContext, selector: &'static str) {
    let center = must_bounds(visual, selector).center();
    visual.simulate_click(center, Modifiers::none());
    draw_settled(visual);
}

fn drag_copy_from_user(visual: &mut VisualTestContext, end_selector: &'static str) -> String {
    let start_box = must_bounds(visual, USER_TEXT_SELECTOR);
    let end_box = must_bounds(visual, end_selector);
    let start = point(start_box.origin.x + px(DRAG_INSET), start_box.center().y);
    let end = point(
        end_box.right() - px(DRAG_INSET),
        end_box.bottom() - px(DRAG_INSET),
    );
    visual.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    visual.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::none());
    visual.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
    support::draw(visual);
    visual.simulate_keystrokes(copy_shortcut());
    support::draw(visual);
    visual
        .read_from_clipboard()
        .and_then(|item| item.text())
        .expect("copied timeline text")
}

fn contains_logical(outer: Bounds<Pixels>, (x, y, w, h): (f32, f32, f32, f32)) -> bool {
    x >= outer.origin.x.as_f32() - PIXEL_TOLERANCE
        && x + w <= outer.right().as_f32() + PIXEL_TOLERANCE
        && y >= outer.origin.y.as_f32() - PIXEL_TOLERANCE
        && y + h <= outer.bottom().as_f32() + PIXEL_TOLERANCE
}

fn assert_positive(label: &str, b: Bounds<Pixels>) {
    assert!(
        b.size.width.as_f32() > 0.0 && b.size.height.as_f32() > 0.0,
        "{label}: {b:?}"
    );
}

fn assert_inside_vertical(
    visual: &mut VisualTestContext,
    selector: &'static str,
    outer: Bounds<Pixels>,
) -> Bounds<Pixels> {
    let inner = must_bounds(visual, selector);
    assert_positive(selector, inner);
    assert!(
        inner.origin.y.as_f32() >= outer.origin.y.as_f32() - PIXEL_TOLERANCE
            && inner.bottom().as_f32() <= outer.bottom().as_f32() + PIXEL_TOLERANCE,
        "{selector}: inner={inner:?}, outer={outer:?}"
    );
    inner
}

fn collect_json_strings<'a>(value: &'a Value, out: &mut Vec<&'a str>) {
    match value {
        Value::String(text) => out.push(text.as_str()),
        Value::Array(items) => items.iter().for_each(|i| collect_json_strings(i, out)),
        Value::Object(map) => map.values().for_each(|i| collect_json_strings(i, out)),
        _ => {}
    }
}

fn parse_nodes(tree: &str) -> Vec<Value> {
    let root: Value = serde_json::from_str(tree).expect("parse a11y tree");
    root["nodes"]
        .as_object()
        .into_iter()
        .flat_map(|n| n.values().cloned())
        .collect()
}

fn node_aria_label(n: &Value) -> Option<&str> {
    n.pointer("/aria/label").and_then(Value::as_str)
}

fn node_element_id(n: &Value) -> Option<&str> {
    n["element_id"].as_str().map(support::normalize_element_id)
}

fn subtree_has_label(nodes: &serde_json::Map<String, Value>, id: &str, needle: &str) -> bool {
    let Some(node) = nodes.get(id) else {
        return false;
    };
    node_aria_label(node).is_some_and(|l| l.contains(needle))
        || node["children"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .any(|child| subtree_has_label(nodes, child, needle))
}

fn has_role_with_text(tree: &str, role: &str, needle: &str) -> bool {
    let root: Value = serde_json::from_str(tree).expect("parse a11y tree");
    let Some(nodes) = root["nodes"].as_object() else {
        return false;
    };
    nodes.iter().any(|(id, node)| {
        node.pointer("/aria/role").and_then(Value::as_str) == Some(role)
            && subtree_has_label(nodes, id, needle)
    })
}

fn assert_exact_label(nodes: &[Value], expected: &str) {
    assert!(
        nodes.iter().any(|n| node_aria_label(n) == Some(expected)),
        "expected exact label {expected:?}"
    );
}

fn assert_no_marks(tree: &str, marks: &[&str]) {
    let root: Value = serde_json::from_str(tree).expect("parse a11y tree");
    let mut strings = Vec::new();
    collect_json_strings(&root, &mut strings);
    for mark in marks {
        assert!(
            strings.iter().all(|s| !s.contains(mark)),
            "literal mark {mark:?} in tree"
        );
    }
}

fn advance_and_settle(visual: &mut VisualTestContext) {
    visual.run_until_parked();
    visual.executor().advance_clock(PARSE_MIN_INTERVAL);
    visual.run_until_parked();
    draw_settled(visual);
}

fn capture_row_triplet(
    visual: &mut VisualTestContext,
    stage: &str,
) -> (Bounds<Pixels>, Bounds<Pixels>) {
    let (u, t, a) = (
        must_bounds(visual, USER_ROW_SELECTOR),
        must_bounds(visual, THOUGHT_ROW_SELECTOR),
        must_bounds(visual, ASSISTANT_ROW_SELECTOR),
    );
    assert!(
        u.bottom().as_f32() <= t.origin.y.as_f32() + PIXEL_TOLERANCE,
        "{stage}: user above thought"
    );
    assert!(
        t.bottom().as_f32() <= a.origin.y.as_f32() + PIXEL_TOLERANCE,
        "{stage}: thought above answer"
    );
    (t, a)
}

fn assert_triplet_unique(visual: &mut VisualTestContext, stage: &str) {
    let nodes = parse_nodes(&support::a11y_tree(visual));
    assert_eq!(
        nodes
            .iter()
            .filter(|n| node_element_id(n) == Some(THOUGHT_HEADER_SELECTOR))
            .count(),
        1,
        "{stage}: thought once"
    );
    assert_eq!(
        nodes
            .iter()
            .filter(|n| node_aria_label(n) == Some(texts::APP_DISPLAY_NAME))
            .count(),
        1,
        "{stage}: answer once"
    );
    assert!(
        visual
            .debug_bounds(ASSISTANT_SECOND_BLOCK_SELECTOR)
            .is_none(),
        "{stage}: no extra answer block"
    );
}

fn scaled_rect(bounds: Bounds<gpui::ScaledPixels>, scale: f32) -> (f32, f32, f32, f32) {
    let (o, s) = (bounds.origin, bounds.size);
    (
        o.x.as_f32() / scale,
        o.y.as_f32() / scale,
        s.width.as_f32() / scale,
        s.height.as_f32() / scale,
    )
}

fn painted_theme_and_quads(visual: &mut VisualTestContext) -> (Vec<gpui::Quad>, f32, Theme) {
    visual.update(|window, cx| {
        let theme = cx
            .try_global::<Theme>()
            .copied()
            .unwrap_or_else(Theme::light);
        (window.painted_quads(), window.scale_factor(), theme)
    })
}

fn has_inline_code_quad(visual: &mut VisualTestContext, paragraph: Bounds<Pixels>) -> bool {
    let (quads, scale, theme) = painted_theme_and_quads(visual);
    let expected_bg = Background::from(rgb(theme.palette.code_background));
    let full_width = paragraph.size.width.as_f32();
    quads.iter().any(|quad| {
        let rect = scaled_rect(quad.bounds, scale);
        quad.background == expected_bg
            && contains_logical(paragraph, rect)
            && rect.2 > 0.0
            && rect.2 < full_width - PIXEL_TOLERANCE
    })
}

fn has_strike_underline(visual: &mut VisualTestContext, paragraph: Bounds<Pixels>) -> bool {
    let (underlines, scale) =
        visual.update(|window, _| (window.painted_underlines(), window.scale_factor()));
    let full_width = paragraph.size.width.as_f32();
    underlines.iter().any(|u| {
        let rect = scaled_rect(u.bounds, scale);
        let thickness = u.thickness.as_f32() / scale;
        u.wavy == false.into()
            && contains_logical(paragraph, rect)
            && rect.2 > 0.0
            && rect.2 < full_width - PIXEL_TOLERANCE
            && (thickness - STRIKETHROUGH_THICKNESS).abs() <= RULE_HEIGHT_TOLERANCE
    })
}

fn has_rule_quad_between(visual: &mut VisualTestContext, top_y: f32, bottom_y: f32) -> bool {
    let (quads, scale, theme) = painted_theme_and_quads(visual);
    let expected_bg = Background::from(rgb(theme.palette.border));
    quads.iter().any(|quad| {
        let (_, top, w, h) = scaled_rect(quad.bounds, scale);
        quad.background == expected_bg
            && (h - RULE_THICKNESS).abs() <= RULE_HEIGHT_TOLERANCE
            && w > MIN_RULE_WIDTH
            && top >= top_y - PIXEL_TOLERANCE
            && top + h <= bottom_y + PIXEL_TOLERANCE
    })
}

fn assert_plain_has_no_underlines(cx: &mut TestAppContext) {
    let (_plain_view, plain_visual) =
        cx.add_window_view(|_, cx| MessageTextView::new(MARKDOWN_FIRST_EXACT, false, cx));
    support::activate(plain_visual);
    draw_settled(plain_visual);
    let count = plain_visual.update(|window, _| window.painted_underlines().len());
    assert_eq!(count, 0, "plain text must draw no underlines");
}

fn assert_markdown_runs(rec: &RecordingTextSystem, bold: &str, italic: &str, plain: &str) {
    assert!(rec.has_run_with_style(bold, Some(FontWeight::BOLD), Some(FontStyle::Normal)));
    assert!(rec.has_run_with_style(italic, Some(FontWeight::NORMAL), Some(FontStyle::Italic)));
    assert!(rec.has_run_with_style(plain, Some(FontWeight::NORMAL), Some(FontStyle::Normal)));
}

// Row 89: Spec 11 A5, A14. Opened thought row renders Markdown roles, bold/italic runs, and code.
#[test]
fn spec11_a5_a14_thought_row_shows_markdown_marks_when_opened() {
    let (recorder, mut cx) = test_context("spec11_a5_a14");
    let (_dir, window, mut visual) = open_window(&mut cx, "spec11-a5-a14-thought", |_| {});
    let items = vec![
        user_item(USER_ID, "Explain the plan"),
        reasoning_item(THOUGHT_ID, 2, "running", THOUGHT_MARKDOWN),
    ];
    open_thread_with_items(&mut visual, window, "running", items);
    recorder.clear();
    click_selector(&mut visual, THOUGHT_HEADER_SELECTOR);
    advance_and_settle(&mut visual);
    assert_markdown_runs(&recorder, "bold", "italic", "code");
    let timeline = must_bounds(&mut visual, TIMELINE_BODY_SELECTOR);
    let detail = assert_inside_vertical(&mut visual, THOUGHT_DETAIL_SELECTOR, timeline);
    let paragraph = assert_inside_vertical(&mut visual, THOUGHT_PARAGRAPH_SELECTOR, detail);
    let tree = support::a11y_tree(&mut visual);
    let nodes = parse_nodes(&tree);
    assert!(has_role_with_text(&tree, "Heading", "Thought heading"));
    assert!(
        nodes
            .iter()
            .any(|n| n.pointer("/aria/role").and_then(Value::as_str) == Some("List"))
    );
    assert!(has_role_with_text(&tree, "ListItem", "step"));
    assert!(has_role_with_text(&tree, "Blockquote", "note"));
    assert_exact_label(&nodes, THOUGHT_PARAGRAPH_EXACT);
    assert_no_marks(&tree, &THOUGHT_FORBIDDEN_MARKS);
    assert!(has_inline_code_quad(&mut visual, paragraph));
}

// Row 90: Spec 11 A6, 13 A15. Error item row draws label, icon, and server-cleaned safe message.
#[gpui::test]
fn spec11_a6_13_a15_error_item_row_shows_label_icon_and_safe_message(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "spec11-a6-error-row", |_| {});
    let items = vec![
        user_item(USER_ID, "Run the task"),
        error_item(ERROR_ID, 2, ERROR_TAG, ERROR_SAFE_MESSAGE),
    ];
    open_thread_with_items(&mut visual, window, "completed", items);
    assert!(
        visual.debug_bounds(run_failure_texts::NOTICE_ID).is_none(),
        "completed run must not show top-bar run failure notice"
    );
    let timeline = must_bounds(&mut visual, TIMELINE_BODY_SELECTOR);
    let row = assert_inside_vertical(&mut visual, ERROR_ROW_SELECTOR, timeline);
    assert_inside_vertical(&mut visual, ERROR_ICON_SELECTOR, row);
    assert_inside_vertical(&mut visual, ERROR_TEXT_SELECTOR, row);
    let tree = support::a11y_tree(&mut visual);
    assert!(has_role_with_text(
        &tree,
        "Group",
        tool_row_texts::ERROR_GENERAL_LABEL
    ));
    let copied = drag_copy_from_user(&mut visual, ERROR_TEXT_SELECTOR);
    assert!(copied.contains(ERROR_SAFE_MESSAGE), "got {copied:?}");
    assert!(!copied.contains(NUL_CHAR) && !copied.contains(ESC_CHAR));
}

fn assert_header_has_safe_title(visual: &mut VisualTestContext, selector: &str, expected: &str) {
    let nodes = parse_nodes(&support::a11y_tree(visual));
    let label = nodes
        .iter()
        .find(|n| node_element_id(n) == Some(selector))
        .and_then(node_aria_label)
        .expect("command header aria label");
    assert!(label.contains(expected), "got {label:?}");
    assert!(!label.contains(ESC_CHAR), "raw ESC in command title");
}

// Row 91: Spec 11 A18, B66. Command row replaces ESC with U+241B in drawn input and title.
#[gpui::test]
fn spec11_a18_command_row_shows_control_picture_for_escape_character(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "spec11-a18-command-esc", |_| {});
    let items = vec![
        user_item(USER_ID, "Run ANSI command"),
        command_item(
            COMMAND_ID,
            2,
            COMMAND_CLEAN_TITLE,
            COMMAND_RAW_INPUT,
            COMMAND_CLEAN_OUTPUT,
        ),
        command_item(
            COMMAND_TWO_ID,
            3,
            COMMAND_RAW_TITLE,
            COMMAND_PLAIN_INPUT,
            COMMAND_CLEAN_OUTPUT,
        ),
    ];
    open_thread_with_items(&mut visual, window, "running", items);
    if visual.debug_bounds(COMMAND_HEADER_SELECTOR).is_none() {
        click_selector(&mut visual, COMMAND_FOLD_SELECTOR);
    }
    click_selector(&mut visual, COMMAND_HEADER_SELECTOR);
    assert_positive("detail", must_bounds(&mut visual, COMMAND_DETAIL_SELECTOR));
    assert_positive(
        "text",
        must_bounds(&mut visual, COMMAND_DETAIL_TEXT_SELECTOR),
    );
    let copied = drag_copy_from_user(&mut visual, COMMAND_DETAIL_TEXT_SELECTOR);
    assert!(copied.contains(COMMAND_SAFE_INPUT), "got {copied:?}");
    assert!(!copied.contains(ESC_CHAR), "raw ESC in command input");
    assert_header_has_safe_title(&mut visual, COMMAND_TWO_HEADER_SELECTOR, COMMAND_SAFE_TITLE);
}

// Row 92: Spec 11 A7, B23, B24. Thought and answer text grow in place without duplicates.
#[gpui::test]
fn spec11_a7_b23_b24_answer_and_thought_text_grow_in_place(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "spec11-a7-grow-in-place", |_| {});
    let initial_items = vec![
        user_item(USER_ID, "Start question"),
        reasoning_item(THOUGHT_ID, 2, "running", INITIAL_THOUGHT_TEXT),
        assistant_item(ASSISTANT_ID, 3, "running", INITIAL_ANSWER_TEXT),
    ];
    open_thread_with_items(&mut visual, window, "running", initial_items);
    click_selector(&mut visual, THOUGHT_HEADER_SELECTOR);
    advance_and_settle(&mut visual);
    let (thought_before, answer_before) = capture_row_triplet(&mut visual, "before");
    assert_triplet_unique(&mut visual, "before");
    let grown_thought = (1..=GROWN_THOUGHT_PARAGRAPHS)
        .map(|i| format!("Expanded thought paragraph {i} with extra reasoning text."))
        .collect::<Vec<_>>()
        .join("\n\n");
    let grown_answer = "Streaming answer growth words continue here. ".repeat(GROWN_ANSWER_REPEATS);
    let grown_items = vec![
        user_item(USER_ID, "Start question"),
        reasoning_item(THOUGHT_ID, 2, "running", &grown_thought),
        assistant_item(ASSISTANT_ID, 3, "running", &grown_answer),
    ];
    let updated = ThreadData {
        revision: 2,
        title: Some(THREAD_TITLE.into()),
        ..thread_data(THREAD_ID, run_projection("running", grown_items))
    };
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_thread_data(Some(updated), cx);
    });
    advance_and_settle(&mut visual);
    let (thought_after, answer_after) = capture_row_triplet(&mut visual, "after");
    assert!(thought_after.size.height.as_f32() > thought_before.size.height.as_f32());
    assert!(answer_after.size.height.as_f32() > answer_before.size.height.as_f32());
    assert_triplet_unique(&mut visual, "after");
}

// Row 117: Spec 11 A14, B48. Message view draws bold, italic, strike, and horizontal rule.
#[test]
fn spec11_a14_b48_window_draws_bold_italic_strike_and_horizontal_rule() {
    let (recorder, mut cx) = test_context("spec11_a14_b48");
    assert_plain_has_no_underlines(&mut cx);
    recorder.clear();
    let (_view, visual) =
        cx.add_window_view(|_, cx| MessageTextView::new(MARKDOWN_SAMPLE, false, cx));
    support::activate(visual);
    draw_settled(visual);
    assert_markdown_runs(&recorder, "bold", "slanted", "after rule");
    let first_para = must_bounds(visual, MARKDOWN_FIRST_SELECTOR);
    let after_para = must_bounds(visual, MARKDOWN_AFTER_RULE_SELECTOR);
    assert!(has_strike_underline(visual, first_para));
    assert!(has_rule_quad_between(
        visual,
        first_para.bottom().as_f32(),
        after_para.origin.y.as_f32()
    ));
    let tree = support::a11y_tree(visual);
    let nodes = parse_nodes(&tree);
    assert_exact_label(&nodes, MARKDOWN_FIRST_EXACT);
    assert_exact_label(&nodes, MARKDOWN_AFTER_EXACT);
    assert_no_marks(&tree, &MARKDOWN_FORBIDDEN_MARKS);
}
