//! Group B timeline row, streaming growth, and Markdown rendering tests for issue #477.

mod support;

use std::sync::Arc;
use std::time::Duration;

use gpui::{
    AnyWindowHandle, Background, Bounds, Modifiers, Pixels, TestAppContext, VisualTestContext, rgb,
};
use raktar_app::catalog_data::{CatalogData, PresentedRunRow, ProjectRow, ThreadRow};
use raktar_app::message_text_model::PARSE_MIN_INTERVAL;
use raktar_app::message_text_view::MessageTextView;
use raktar_app::route_view::ThreadData;
use raktar_app::texts;
use raktar_app::theme::{RULE_THICKNESS, Theme};
use raktar_app::tool_row_texts;
use raktar_client::{CatalogPhase, ThreadPhase};
use serde_json::{Value, json};
use support::composer::{
    ENVIRONMENT_ID, PROJECT_ID, THREAD_ID, connected_snapshot, open_window, thread_route,
    user_item, with_main_view,
};

const DRAW_PASSES: usize = 3;
const PIXEL_TOLERANCE: f32 = 1.0;
const RULE_HEIGHT_TOLERANCE: f32 = 0.5;
const MIN_RULE_WIDTH: f32 = 100.0;
const RUN_ID: &str = "r1";
const PROJECT_TITLE: &str = "Harbor Notes";
const THREAD_TITLE: &str = "Timeline checks";
const TIMESTAMP: &str = "2026-12-23T18:00:00Z";
const THOUGHT_ID: &str = "th1";
const ERROR_ID: &str = "e1";
const COMMAND_ID: &str = "c1";
const ASSISTANT_ID: &str = "a1";
const USER_ID: &str = "u1";
const TIMELINE_BODY_SELECTOR: &str = "timeline-body";
const THOUGHT_ROW_SELECTOR: &str = "timeline-tool-row-th1";
const THOUGHT_HEADER_SELECTOR: &str = "timeline-tool-header-th1";
const THOUGHT_DETAIL_SELECTOR: &str = "timeline-tool-detail-th1";
const ERROR_ROW_SELECTOR: &str = "timeline-tool-row-e1";
const ERROR_ICON_SELECTOR: &str = "timeline-tool-icon-error-e1";
const ERROR_TEXT_SELECTOR: &str = "timeline-tool-text-e1";
const COMMAND_HEADER_SELECTOR: &str = "timeline-tool-header-c1";
const COMMAND_DETAIL_SELECTOR: &str = "timeline-tool-detail-c1";
const COMMAND_FOLD_SELECTOR: &str = "timeline-fold-row-fold:group:r1:c1";
const USER_ROW_SELECTOR: &str = "timeline-row-u1";
const ASSISTANT_ROW_SELECTOR: &str = "timeline-row-a1";
const ASSISTANT_SECOND_BLOCK_SELECTOR: &str = "timeline-row-a1-1";
const THOUGHT_MARKDOWN: &str = "# Thought heading\n\n**bold** *italic* `code`\n\n- step\n\n> note";
const ERROR_TAG: &str = "agent-error";
const ERROR_RAW_MESSAGE: &str = "bad\u{0000}output\u{001B}[31m";
const COMMAND_RAW_ANSI: &str = "\u{001B}[32mok\u{001B}[0m";
const INITIAL_THOUGHT_TEXT: &str = "First thought";
const INITIAL_ANSWER_TEXT: &str = "First answer";
const GROWN_THOUGHT_PARAGRAPHS: usize = 6;
const GROWN_ANSWER_REPEATS: usize = 40;
const MARKDOWN_SAMPLE: &str = "**bold** *slanted* ~~struck~~\n\n---\n\nafter rule";
const ESC_CHAR: char = '\u{001B}';
const NUL_CHAR: char = '\u{0000}';
const ESC_PICTURE: char = '\u{241B}';
const NUL_PICTURE: char = '\u{2400}';

fn draw_settled(visual: &mut VisualTestContext) {
    for _ in 0..DRAW_PASSES {
        support::draw(visual);
    }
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
            project_id: PROJECT_ID.to_string(),
            title: PROJECT_TITLE.to_string(),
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
        "runs": [{
            "run_id": RUN_ID,
            "thread_id": THREAD_ID,
            "ordinal": 1,
            "user_message_id": USER_ID,
            "status": status,
            "provider": "fake",
            "model": "model",
            "requested_at": TIMESTAMP,
            "started_at": null,
            "completed_at": null,
            "on_hold": false
        }],
        "pending_requests": [],
        "items": items
    })
}

fn thread_data_rev(revision: u64, projection: Value) -> ThreadData {
    ThreadData {
        environment_id: Some(ENVIRONMENT_ID.to_string()),
        thread_id: THREAD_ID.to_string(),
        revision,
        phase: ThreadPhase::Live,
        has_projection: true,
        failure: None,
        absent: false,
        title: Some(THREAD_TITLE.to_string()),
        note: None,
        projection: Some(Arc::new(projection)),
        item_overrides: None,
    }
}

fn open_thread_with_items(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    run_status: &str,
    items: Vec<Value>,
) {
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_shell_event(connected_snapshot(), Duration::ZERO, cx);
        view.poll_at(Duration::ZERO, cx);
    });
    support::draw(visual);
    let catalog = catalog_with_run(run_status);
    let data = thread_data_rev(1, run_projection(run_status, items));
    with_main_view(visual, window, |view, window, cx| {
        view.apply_catalog_data(catalog, cx);
        view.open_route(thread_route(THREAD_ID), window, cx);
    });
    support::draw(visual);
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_thread_data(Some(data), cx);
    });
    support::activate(visual);
    draw_settled(visual);
}

fn reasoning_item(item_id: &str, ordinal: u64, status: &str, text: &str) -> Value {
    json!({
        "item_id": item_id,
        "thread_id": THREAD_ID,
        "run_id": RUN_ID,
        "ordinal": ordinal,
        "type": "reasoning",
        "status": status,
        "body": {"text": text, "created_at": TIMESTAMP},
        "updated_at": TIMESTAMP
    })
}

fn error_item(item_id: &str, ordinal: u64, tag: &str, message: &str) -> Value {
    json!({
        "item_id": item_id,
        "thread_id": THREAD_ID,
        "run_id": RUN_ID,
        "ordinal": ordinal,
        "type": "error",
        "status": "failed",
        "body": {"tag": tag, "message": message, "created_at": TIMESTAMP},
        "updated_at": TIMESTAMP
    })
}

fn command_item(item_id: &str, ordinal: u64, title: &str, input: &str, output: &str) -> Value {
    json!({
        "item_id": item_id,
        "thread_id": THREAD_ID,
        "run_id": RUN_ID,
        "ordinal": ordinal,
        "type": "command",
        "status": "running",
        "body": {
            "title": title,
            "input": input,
            "output": output,
            "created_at": TIMESTAMP
        },
        "updated_at": TIMESTAMP
    })
}

fn assistant_item(item_id: &str, ordinal: u64, status: &str, text: &str) -> Value {
    json!({
        "item_id": item_id,
        "thread_id": THREAD_ID,
        "run_id": RUN_ID,
        "ordinal": ordinal,
        "type": "message",
        "status": status,
        "body": {
            "role": "assistant",
            "maker": "agent",
            "text": text,
            "created_at": TIMESTAMP
        },
        "updated_at": TIMESTAMP
    })
}

fn click_selector(visual: &mut VisualTestContext, selector: &'static str) {
    let bounds = visual.debug_bounds(selector).expect("control bounds");
    visual.simulate_click(bounds.center(), Modifiers::none());
    draw_settled(visual);
}

fn assert_positive(label: &str, bounds: Bounds<Pixels>) {
    assert!(
        bounds.size.width.as_f32() > 0.0 && bounds.size.height.as_f32() > 0.0,
        "{label} must have positive bounds, got {bounds:?}"
    );
}

fn assert_inside_vertical(label: &str, inner: Bounds<Pixels>, outer: Bounds<Pixels>) {
    assert_positive(label, inner);
    assert!(
        inner.origin.y.as_f32() >= outer.origin.y.as_f32() - PIXEL_TOLERANCE
            && inner.bottom().as_f32() <= outer.bottom().as_f32() + PIXEL_TOLERANCE,
        "{label} outside timeline bounds: inner={inner:?}, outer={outer:?}"
    );
}

fn collect_json_strings<'a>(value: &'a Value, out: &mut Vec<&'a str>) {
    match value {
        Value::String(text) => out.push(text.as_str()),
        Value::Array(items) => {
            for item in items {
                collect_json_strings(item, out);
            }
        }
        Value::Object(map) => {
            for item in map.values() {
                collect_json_strings(item, out);
            }
        }
        Value::Null | Value::Bool(_) | Value::Number(_) => {}
    }
}

fn count_element_id(tree: &str, expected: &str) -> usize {
    let root: Value = serde_json::from_str(tree).expect("parse a11y tree");
    root.get("nodes")
        .and_then(Value::as_object)
        .into_iter()
        .flat_map(|nodes| nodes.values())
        .filter(|node| {
            node.get("element_id")
                .and_then(Value::as_str)
                .map(support::normalize_element_id)
                == Some(expected)
        })
        .count()
}

fn count_aria_label(tree: &str, expected: &str) -> usize {
    let root: Value = serde_json::from_str(tree).expect("parse a11y tree");
    root.get("nodes")
        .and_then(Value::as_object)
        .into_iter()
        .flat_map(|nodes| nodes.values())
        .filter(|node| node.pointer("/aria/label").and_then(Value::as_str) == Some(expected))
        .count()
}

fn advance_and_settle(visual: &mut VisualTestContext) {
    visual.run_until_parked();
    visual.executor().advance_clock(PARSE_MIN_INTERVAL);
    visual.run_until_parked();
    draw_settled(visual);
}

fn grown_thought_text() -> String {
    (1..=GROWN_THOUGHT_PARAGRAPHS)
        .map(|index| format!("Expanded thought paragraph {index} with extra reasoning text."))
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn grown_answer_text() -> String {
    "Streaming answer growth words continue here. ".repeat(GROWN_ANSWER_REPEATS)
}

fn json_strings(tree: &str) -> Vec<String> {
    let root: Value = serde_json::from_str(tree).expect("parse a11y tree");
    let mut raw = Vec::new();
    collect_json_strings(&root, &mut raw);
    raw.into_iter().map(str::to_string).collect()
}

fn capture_row_triplet(
    visual: &mut VisualTestContext,
    stage: &str,
) -> (Bounds<Pixels>, Bounds<Pixels>, Bounds<Pixels>) {
    let user = visual
        .debug_bounds(USER_ROW_SELECTOR)
        .unwrap_or_else(|| panic!("{stage}: missing user row"));
    let thought = visual
        .debug_bounds(THOUGHT_ROW_SELECTOR)
        .unwrap_or_else(|| panic!("{stage}: missing thought row"));
    let answer = visual
        .debug_bounds(ASSISTANT_ROW_SELECTOR)
        .unwrap_or_else(|| panic!("{stage}: missing answer row"));
    assert_row_order(user, thought, answer, stage);
    (user, thought, answer)
}

fn assert_triplet_unique(visual: &mut VisualTestContext, stage: &str) {
    let tree = support::a11y_tree(visual);
    assert_eq!(
        count_element_id(&tree, THOUGHT_HEADER_SELECTOR),
        1,
        "{stage}: thought row must appear once"
    );
    assert_eq!(
        count_aria_label(&tree, texts::APP_DISPLAY_NAME),
        1,
        "{stage}: assistant row must appear once"
    );
    assert!(
        visual
            .debug_bounds(ASSISTANT_SECOND_BLOCK_SELECTOR)
            .is_none(),
        "{stage}: assistant row must grow in place without extra block"
    );
}

fn has_rule_quad(visual: &mut VisualTestContext) -> bool {
    let (quads, scale, palette) = visual.update(|window, cx| {
        let theme = cx
            .try_global::<Theme>()
            .copied()
            .unwrap_or_else(Theme::light);
        (window.painted_quads(), window.scale_factor(), theme.palette)
    });
    let expected_bg = Background::from(rgb(palette.border));
    quads.iter().any(|quad| {
        let height = quad.bounds.size.height.as_f32() / scale;
        let width = quad.bounds.size.width.as_f32() / scale;
        quad.background == expected_bg
            && (height - RULE_THICKNESS).abs() <= RULE_HEIGHT_TOLERANCE
            && width > MIN_RULE_WIDTH
    })
}

fn assert_row_order(
    user: Bounds<Pixels>,
    thought: Bounds<Pixels>,
    answer: Bounds<Pixels>,
    stage: &str,
) {
    assert!(
        user.bottom().as_f32() <= thought.origin.y.as_f32() + PIXEL_TOLERANCE,
        "{stage}: user bottom {} must stay above thought top {}",
        user.bottom().as_f32(),
        thought.origin.y.as_f32()
    );
    assert!(
        thought.bottom().as_f32() <= answer.origin.y.as_f32() + PIXEL_TOLERANCE,
        "{stage}: thought bottom {} must stay above answer top {}",
        thought.bottom().as_f32(),
        answer.origin.y.as_f32()
    );
}

// Row 89: Spec 11 A5, A14. Opened thought row renders Markdown roles and text.
#[gpui::test]
fn spec11_a5_a14_thought_row_shows_markdown_marks_when_opened(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "spec11-a5-a14-thought", |_| {});
    let items = vec![
        user_item(USER_ID, "Explain the plan"),
        reasoning_item(THOUGHT_ID, 2, "running", THOUGHT_MARKDOWN),
    ];
    open_thread_with_items(&mut visual, window, "running", items);
    click_selector(&mut visual, THOUGHT_HEADER_SELECTOR);
    advance_and_settle(&mut visual);
    let timeline = visual
        .debug_bounds(TIMELINE_BODY_SELECTOR)
        .expect("timeline body bounds");
    let detail = visual
        .debug_bounds(THOUGHT_DETAIL_SELECTOR)
        .expect("opened thought detail bounds");
    assert_inside_vertical("opened thought detail", detail, timeline);
    let tree = support::a11y_tree(&mut visual);
    for role in [
        "\"role\": \"Heading\"",
        "\"role\": \"List\"",
        "\"role\": \"ListItem\"",
        "\"role\": \"Blockquote\"",
    ] {
        assert!(tree.contains(role), "missing role {role} in thought tree");
    }
    for word in ["bold", "italic", "code", "step", "note"] {
        assert!(tree.contains(word), "missing word {word} in thought tree");
    }
}

// Row 90: Spec 11 A6, 13 A15. Error item row shows label, icon, and safe message.
#[gpui::test]
fn spec11_a6_13_a15_error_item_row_shows_label_icon_and_safe_message(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "spec11-a6-error-row", |_| {});
    let items = vec![
        user_item(USER_ID, "Run the task"),
        error_item(ERROR_ID, 2, ERROR_TAG, ERROR_RAW_MESSAGE),
    ];
    open_thread_with_items(&mut visual, window, "failed", items);
    let timeline = visual
        .debug_bounds(TIMELINE_BODY_SELECTOR)
        .expect("timeline body bounds");
    let row = visual
        .debug_bounds(ERROR_ROW_SELECTOR)
        .expect("error row bounds");
    let icon = visual
        .debug_bounds(ERROR_ICON_SELECTOR)
        .expect("error icon bounds");
    let text = visual
        .debug_bounds(ERROR_TEXT_SELECTOR)
        .expect("error text bounds");
    assert_inside_vertical("error row", row, timeline);
    assert_inside_vertical("error icon", icon, row);
    assert_inside_vertical("error text", text, row);
    let strings = json_strings(&support::a11y_tree(&mut visual));
    assert!(
        strings
            .iter()
            .any(|s| s.contains(tool_row_texts::ERROR_GENERAL_LABEL)),
        "missing error label in a11y tree"
    );
    assert!(
        strings.iter().any(|s| s.contains(NUL_PICTURE)),
        "missing NUL control picture in a11y tree"
    );
    assert!(
        strings.iter().any(|s| s.contains(ESC_PICTURE)),
        "missing ESC control picture in a11y tree"
    );
    assert!(
        strings.iter().all(|s| !s.contains(NUL_CHAR)),
        "raw NUL character appeared in a11y tree"
    );
    assert!(
        strings.iter().all(|s| !s.contains(ESC_CHAR)),
        "raw ESC character appeared in a11y tree"
    );
}

// Row 91: Spec 11 A18. Command row replaces ESC with U+241B in rendered text.
#[gpui::test]
fn spec11_a18_command_row_shows_control_picture_for_escape_character(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "spec11-a18-command-esc", |_| {});
    let items = vec![
        user_item(USER_ID, "Run ANSI command"),
        command_item(
            COMMAND_ID,
            2,
            COMMAND_RAW_ANSI,
            COMMAND_RAW_ANSI,
            COMMAND_RAW_ANSI,
        ),
    ];
    open_thread_with_items(&mut visual, window, "running", items);
    if visual.debug_bounds(COMMAND_HEADER_SELECTOR).is_none() {
        click_selector(&mut visual, COMMAND_FOLD_SELECTOR);
    }
    click_selector(&mut visual, COMMAND_HEADER_SELECTOR);
    let detail = visual
        .debug_bounds(COMMAND_DETAIL_SELECTOR)
        .expect("opened command detail bounds");
    assert_positive("command detail", detail);
    let strings = json_strings(&support::a11y_tree(&mut visual));
    assert!(
        strings.iter().any(|s| s.contains(ESC_PICTURE)),
        "missing ESC control picture in command a11y tree"
    );
    assert!(
        strings.iter().all(|s| !s.contains(ESC_CHAR)),
        "raw ESC character appeared in command a11y tree"
    );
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
    let (_user_before, thought_before, answer_before) = capture_row_triplet(&mut visual, "before");
    assert_triplet_unique(&mut visual, "before");

    let grown_items = vec![
        user_item(USER_ID, "Start question"),
        reasoning_item(THOUGHT_ID, 2, "running", &grown_thought_text()),
        assistant_item(ASSISTANT_ID, 3, "running", &grown_answer_text()),
    ];
    let updated = thread_data_rev(2, run_projection("running", grown_items));
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_thread_data(Some(updated), cx);
    });
    advance_and_settle(&mut visual);
    let (_user_after, thought_after, answer_after) = capture_row_triplet(&mut visual, "after");
    assert!(thought_after.size.height.as_f32() > thought_before.size.height.as_f32());
    assert!(answer_after.size.height.as_f32() > answer_before.size.height.as_f32());
    assert_triplet_unique(&mut visual, "after");
}

// Row 117: Spec 11 A14, B48. Message view draws bold, italic, strike, and horizontal rule.
#[gpui::test]
fn spec11_a14_b48_window_draws_bold_italic_strike_and_horizontal_rule(cx: &mut TestAppContext) {
    let (view, visual) =
        cx.add_window_view(|_, cx| MessageTextView::new(MARKDOWN_SAMPLE, false, cx));
    support::activate(visual);
    draw_settled(visual);
    let leaf = view
        .read_with(visual, |view, _| view.model().prepared().leaf(0).cloned())
        .expect("prepared leaf 0");
    assert!(
        leaf.runs
            .iter()
            .any(|run| leaf.text.get(run.range.clone()) == Some("bold") && run.style.bold),
        "missing bold run in leaf 0"
    );
    assert!(
        leaf.runs
            .iter()
            .any(|run| leaf.text.get(run.range.clone()) == Some("slanted") && run.style.italic),
        "missing italic run in leaf 0"
    );
    assert!(
        leaf.runs.iter().any(|run| {
            leaf.text.get(run.range.clone()) == Some("struck") && run.style.strikethrough
        }),
        "missing strikethrough run in leaf 0"
    );
    assert!(
        has_rule_quad(visual),
        "missing painted horizontal rule quad"
    );
    let tree = support::a11y_tree(visual);
    for word in ["bold", "slanted", "struck", "after rule"] {
        assert!(tree.contains(word), "missing text {word} in a11y tree");
    }
}
