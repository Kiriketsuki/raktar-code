//! Group B stop line, emergency stop, and file preview tests for issue #477.

mod support;

use std::time::Duration;

use gpui::{AnyWindowHandle, Background, Bounds, Pixels, TestAppContext, VisualTestContext, rgb};
use jiff::Timestamp;
use raktar_app::file_preview_view::{
    FILE_PREVIEW_LINE_NUMBER_ID, FILE_PREVIEW_LINE_TEXT_ID, FILE_PREVIEW_LINES_ID,
};
use raktar_app::local_time::PresentTime;
use raktar_app::shell_runner::ShellEvent;
use raktar_app::stop_texts;
use raktar_app::system_clock::AppClock;
use raktar_app::theme::Theme;
use raktar_client::{ClientError, EmergencyStopOutcome, EmergencyStopReply};
use serde_json::Value;
use support::composer::{THREAD_ID, with_main_view};
use support::file_preview::{apply_result, open_panel, open_preview, text_result};
use support::stop::{
    RUN_ID, advance_stop_clock, apply_projection, click_selector, open_running_thread,
    run_projection,
};

const WORK_FOLDER: &str = "/work";
const SAMPLE_RUST_PATH: &str = "src/sample.rs";
const SAMPLE_RUST_SOURCE: &str = "fn compute() -> i32 {\n    let answer = 42;\n    let label = \"ok\";\n    // note\n    answer\n}\n";
const SAMPLE_RUST_LINES: [&str; 6] = [
    "fn compute() -> i32 {",
    "let answer = 42;",
    "let label = \"ok\";",
    "// note",
    "answer",
    "}",
];
const PIXEL_TOLERANCE: f32 = 1.0;
const WIDTH_CHANGE_MIN: f32 = 0.5;
const COMPOSER_STOP_SELECTOR: &str = "composer-stop";
const STOP_LINE_SELECTOR: &str = "stop-line";
const STOP_LINE_TEXT_SELECTOR: &str = "stop-line-text";
const EMERGENCY_STOP_SELECTOR: &str = "stop-line-emergency-stop";
const NOTICE_ITEM_ZERO_SELECTOR: &str = "notice-item-0";
const STOP_STEP_THREE_SECS: u64 = 3;
const STOP_STEP_SIX_SECS: u64 = 6;
const STOP_STEP_ONE_SEC: u64 = 1;
const STOP_STEP_TWO_SECS: u64 = 2;
const STOP_TIMEOUT_SECS: u64 = 10;
const FIXED_NOW_UNIX_SECONDS: i64 = 1_766_512_803;
const OTHER_CLIENT_ELAPSED_SECS: i64 = 3;
const REFUSED_EMERGENCY_REASON: &str = "agent worker refused kill";
const DISABLED_DESCRIPTION_WORD: &str = "Disabled";

fn assert_positive(label: &str, bounds: Bounds<Pixels>) {
    assert!(
        bounds.size.width.as_f32() > 0.0 && bounds.size.height.as_f32() > 0.0,
        "{label} must have positive bounds, got {bounds:?}"
    );
}

fn collect_ordered_labels(tree: &str) -> Vec<String> {
    let root: Value = serde_json::from_str(tree).expect("parse a11y tree");
    let mut out = Vec::new();
    let Some(nodes) = root.get("nodes").and_then(Value::as_object) else {
        return out;
    };
    let Some(root_id) = root.get("root").and_then(Value::as_str) else {
        return out;
    };
    walk_a11y_labels(nodes, root_id, &mut out);
    out
}

fn walk_a11y_labels(nodes: &serde_json::Map<String, Value>, node_id: &str, out: &mut Vec<String>) {
    let Some(node) = nodes.get(node_id) else {
        return;
    };
    if let Some(label) = node.pointer("/aria/label").and_then(Value::as_str) {
        out.push(label.to_string());
    }
    if let Some(children) = node.get("children").and_then(Value::as_array) {
        for child in children.iter().filter_map(Value::as_str) {
            walk_a11y_labels(nodes, child, out);
        }
    }
}

fn parse_nodes(tree: &str) -> Vec<Value> {
    let root: Value = serde_json::from_str(tree).expect("parse a11y tree");
    root.get("nodes")
        .and_then(Value::as_object)
        .into_iter()
        .flat_map(|nodes| nodes.values().cloned())
        .collect()
}

fn has_role_and_label(nodes: &[Value], role: &str, label: &str) -> bool {
    nodes.iter().any(|node| {
        node.pointer("/aria/role").and_then(Value::as_str) == Some(role)
            && node.pointer("/aria/label").and_then(Value::as_str) == Some(label)
    })
}

fn preview_row_quad_count(
    visual: &mut VisualTestContext,
    lines_bounds: Bounds<Pixels>,
    color: u32,
) -> usize {
    let (quads, scale) = visual.update(|window, _| (window.painted_quads(), window.scale_factor()));
    let expected_bg = Background::from(rgb(color));
    quads
        .iter()
        .filter(|quad| {
            let left = quad.bounds.origin.x.as_f32() / scale;
            let top = quad.bounds.origin.y.as_f32() / scale;
            let width = quad.bounds.size.width.as_f32() / scale;
            let height = quad.bounds.size.height.as_f32() / scale;
            quad.background == expected_bg
                && left >= lines_bounds.origin.x.as_f32() - PIXEL_TOLERANCE
                && left + width <= lines_bounds.right().as_f32() + PIXEL_TOLERANCE
                && top >= lines_bounds.origin.y.as_f32() - PIXEL_TOLERANCE
                && top + height <= lines_bounds.bottom().as_f32() + PIXEL_TOLERANCE
                && width > 0.0
                && height > 0.0
        })
        .count()
}

fn trigger_emergency_stop(
    visual: &mut VisualTestContext,
    calls: &support::stop::RecordingStopCall,
) -> (String, raktar_client::EmergencyStopInput) {
    click_selector(visual, COMPOSER_STOP_SELECTOR);
    advance_stop_clock(visual, STOP_TIMEOUT_SECS);
    assert!(visual.debug_bounds(EMERGENCY_STOP_SELECTOR).is_some());
    click_selector(visual, EMERGENCY_STOP_SELECTOR);
    calls
        .emergencies()
        .into_iter()
        .next()
        .expect("emergency stop command")
}

fn deliver_emergency_result(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    command_id: String,
    input: raktar_client::EmergencyStopInput,
    result: Result<EmergencyStopReply, ClientError>,
) {
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_shell_event(
            ShellEvent::EmergencyStop {
                command_id,
                input,
                result,
            },
            Duration::ZERO,
            cx,
        );
    });
    support::draw(visual);
}

fn assert_stop_line_step(
    visual: &mut VisualTestContext,
    expected_aria: &str,
    expect_emergency: bool,
) -> f32 {
    assert_positive(
        "stop line",
        visual
            .debug_bounds(STOP_LINE_SELECTOR)
            .expect("stop line bounds"),
    );
    let text_bounds = visual
        .debug_bounds(STOP_LINE_TEXT_SELECTOR)
        .expect("stop line text bounds");
    assert_positive("stop line text", text_bounds);
    assert_eq!(
        visual.debug_bounds(EMERGENCY_STOP_SELECTOR).is_some(),
        expect_emergency
    );
    let nodes = parse_nodes(&support::a11y_tree(visual));
    assert!(
        has_role_and_label(&nodes, "Status", expected_aria),
        "missing Status node with {expected_aria:?}"
    );
    if expect_emergency {
        assert!(
            has_role_and_label(&nodes, "Button", stop_texts::EMERGENCY_STOP_ARIA_LABEL),
            "missing emergency stop Button node"
        );
    }
    text_bounds.size.width.as_f32()
}

fn assert_ordered_preview_lines(visual: &mut VisualTestContext, expected_lines: &[&str]) {
    let labels = collect_ordered_labels(&support::a11y_tree(visual));
    let mut search_from = 0usize;
    for expected in expected_lines {
        let found = labels[search_from..]
            .iter()
            .position(|label| label.trim() == *expected)
            .unwrap_or_else(|| panic!("missing ordered line {expected:?} in preview tree"));
        search_from += found + 1;
    }
}

fn assert_theme_row_quads(
    visual: &mut VisualTestContext,
    lines_bounds: Bounds<Pixels>,
    min_rows: usize,
) {
    let light_bg = visual.update(|_window, cx| {
        cx.try_global::<Theme>()
            .copied()
            .unwrap_or_else(Theme::light)
            .palette
            .code_background
    });
    let dark_bg = Theme::dark().palette.code_background;
    assert_ne!(
        light_bg, dark_bg,
        "light and dark code backgrounds must differ"
    );
    assert!(
        preview_row_quad_count(visual, lines_bounds, light_bg) >= min_rows,
        "missing light theme row background quads"
    );
    visual.update(|_window, cx| cx.set_global(Theme::dark()));
    support::draw(visual);
    assert!(
        preview_row_quad_count(visual, lines_bounds, dark_bg) >= min_rows,
        "missing dark theme row background quads after theme switch"
    );
}

// Row 94: Spec 16 A3, B18. File preview draws gutter, ordered lines, and theme row quads.
// Note: render_line_number draws digits without an aria_label, and GPUI TestWindow does not expose Scene monochrome_sprites or painted glyph foreground colors.
#[gpui::test]
fn spec16_a3_b18_file_preview_shows_line_numbers_and_distinct_code_colors(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_panel(cx, "spec16-a3-b18-preview", WORK_FOLDER);
    let read = open_preview(&mut visual, window, SAMPLE_RUST_PATH, None);
    apply_result(
        &mut visual,
        window,
        read,
        Ok(text_result(SAMPLE_RUST_PATH, SAMPLE_RUST_SOURCE, false)),
    );
    let lines_bounds = visual
        .debug_bounds(FILE_PREVIEW_LINES_ID)
        .expect("preview lines bounds");
    let number_bounds = visual
        .debug_bounds(FILE_PREVIEW_LINE_NUMBER_ID)
        .expect("line number bounds");
    let text_bounds = visual
        .debug_bounds(FILE_PREVIEW_LINE_TEXT_ID)
        .expect("line text bounds");
    assert_positive("preview lines", lines_bounds);
    assert_positive("preview line number", number_bounds);
    assert_positive("preview line text", text_bounds);
    assert!(
        number_bounds.right().as_f32() <= text_bounds.origin.x.as_f32() + PIXEL_TOLERANCE,
        "line number gutter must draw left of code text"
    );
    assert_ordered_preview_lines(&mut visual, &SAMPLE_RUST_LINES);
    assert_theme_row_quads(&mut visual, lines_bounds, SAMPLE_RUST_LINES.len());
}

// Row 103: Spec 13 A14, B46. Stop line switches to unanswered with emergency stop after ten seconds.
// Note: stop-line-text has no aria_label, so GPUI TestWindow cannot read its exact rendered seconds digits.
#[gpui::test]
fn spec13_a14_b46_stop_line_shows_elapsed_time_and_counts_on(cx: &mut TestAppContext) {
    let (_dir, _window, mut visual, _calls) = open_running_thread(cx, "spec13-a14-count");
    // Advance past MainWindow clock_start so monotonic deltas stay exact to the second.
    advance_stop_clock(&mut visual, STOP_STEP_ONE_SEC);
    click_selector(&mut visual, COMPOSER_STOP_SELECTOR);
    assert_stop_line_step(&mut visual, stop_texts::STOP_LINE_PENDING_ARIA, false);
    advance_stop_clock(&mut visual, STOP_STEP_THREE_SECS);
    assert_stop_line_step(&mut visual, stop_texts::STOP_LINE_PENDING_ARIA, false);
    advance_stop_clock(&mut visual, STOP_STEP_SIX_SECS);
    let width_9s = assert_stop_line_step(&mut visual, stop_texts::STOP_LINE_PENDING_ARIA, false);
    advance_stop_clock(&mut visual, STOP_STEP_ONE_SEC);
    let width_10s = assert_stop_line_step(&mut visual, stop_texts::STOP_LINE_UNANSWERED_ARIA, true);
    assert!(
        (width_10s - width_9s).abs() > WIDTH_CHANGE_MIN,
        "stop line text width must change at 10s: width_9s={width_9s}, width_10s={width_10s}"
    );
    advance_stop_clock(&mut visual, STOP_STEP_TWO_SECS);
    assert_stop_line_step(&mut visual, stop_texts::STOP_LINE_UNANSWERED_ARIA, true);
}

// Row 104: Spec 13 A20, B20, B46. Remote stop keeps emergency hidden at 9s and shows it at 10s.
// Note: stop-line-text has no aria_label, so GPUI TestWindow cannot read its exact rendered seconds digits.
#[gpui::test]
fn spec13_a20_b20_b46_other_client_stop_shows_line_and_emergency_after_ten_seconds(
    cx: &mut TestAppContext,
) {
    let (_dir, window, mut visual, calls) = open_running_thread(cx, "spec13-a20-other-client");
    // Advance past MainWindow clock_start so monotonic deltas stay exact to the second.
    advance_stop_clock(&mut visual, STOP_STEP_ONE_SEC);
    visual.update(|_window, cx| {
        cx.set_global(AppClock(PresentTime::from_unix_seconds(
            FIXED_NOW_UNIX_SECONDS,
        )));
    });
    let stop_at = Timestamp::from_second(FIXED_NOW_UNIX_SECONDS - OTHER_CLIENT_ELAPSED_SECS)
        .expect("stop timestamp")
        .to_string();
    apply_projection(
        &mut visual,
        window,
        run_projection(RUN_ID, "running", Some(&stop_at), false, Vec::new()),
    );
    assert!(calls.stops().is_empty());
    assert_stop_line_step(&mut visual, stop_texts::STOP_LINE_PENDING_ARIA, false);
    advance_stop_clock(&mut visual, STOP_STEP_SIX_SECS + STOP_STEP_ONE_SEC);
    assert!(calls.stops().is_empty());
    assert_stop_line_step(&mut visual, stop_texts::STOP_LINE_PENDING_ARIA, false);
    advance_stop_clock(&mut visual, STOP_STEP_TWO_SECS);
    assert!(calls.stops().is_empty());
    let width_9s = assert_stop_line_step(&mut visual, stop_texts::STOP_LINE_PENDING_ARIA, false);
    advance_stop_clock(&mut visual, STOP_STEP_ONE_SEC);
    assert!(calls.stops().is_empty());
    let width_10s = assert_stop_line_step(&mut visual, stop_texts::STOP_LINE_UNANSWERED_ARIA, true);
    assert!(
        (width_10s - width_9s).abs() > WIDTH_CHANGE_MIN,
        "remote stop line text width must change at 10s: width_9s={width_9s}, width_10s={width_10s}"
    );
}

// Row 105: Spec 13 A6, B26. Releasing outcome shows the still shutting down notice.
#[gpui::test]
fn spec13_a6_b26_emergency_stop_releasing_shows_still_shutting_down_notice(
    cx: &mut TestAppContext,
) {
    let (_dir, window, mut visual, calls) = open_running_thread(cx, "spec13-a6-releasing");
    let (command_id, input) = trigger_emergency_stop(&mut visual, &calls);
    assert_eq!(input.thread_id, THREAD_ID);
    let reply = EmergencyStopReply {
        cursor: 1,
        outcome: EmergencyStopOutcome::Releasing,
        shared_thread_ids: Vec::new(),
    };
    deliver_emergency_result(&mut visual, window, command_id, input, Ok(reply));
    assert_positive(
        "releasing notice",
        visual
            .debug_bounds(NOTICE_ITEM_ZERO_SELECTOR)
            .expect("notice item 0 bounds"),
    );
    let tree = support::a11y_tree(&mut visual);
    assert!(
        tree.contains(stop_texts::EMERGENCY_RELEASING_TEXT),
        "missing releasing notice text"
    );
}

// Row 106: Spec 13 A6, B24. Refused emergency stop shows notice with reason and stays clickable.
#[gpui::test]
fn spec13_a6_b24_refused_emergency_stop_shows_notice_with_reason(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, calls) = open_running_thread(cx, "spec13-a6-refused");
    let (command_id, input) = trigger_emergency_stop(&mut visual, &calls);
    deliver_emergency_result(
        &mut visual,
        window,
        command_id,
        input,
        Err(ClientError::runtime(REFUSED_EMERGENCY_REASON)),
    );
    assert_positive(
        "refused notice",
        visual
            .debug_bounds(NOTICE_ITEM_ZERO_SELECTOR)
            .expect("notice item 0 bounds"),
    );
    let expected = stop_texts::emergency_failed_notice_text(REFUSED_EMERGENCY_REASON);
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(&expected), "missing {expected:?}");
    assert!(
        tree.contains(REFUSED_EMERGENCY_REASON),
        "missing reason text"
    );
    assert!(visual.debug_bounds(EMERGENCY_STOP_SELECTOR).is_some());
    let nodes = parse_nodes(&tree);
    let emergency_node = nodes
        .iter()
        .find(|node| {
            node.pointer("/aria/role").and_then(Value::as_str) == Some("Button")
                && node.pointer("/aria/label").and_then(Value::as_str)
                    == Some(stop_texts::EMERGENCY_STOP_ARIA_LABEL)
        })
        .expect("emergency stop button node");
    let description = emergency_node
        .pointer("/aria/description")
        .and_then(Value::as_str)
        .unwrap_or("");
    assert!(
        !description.contains(DISABLED_DESCRIPTION_WORD),
        "emergency stop must not be disabled, got description {description:?}"
    );
    click_selector(&mut visual, EMERGENCY_STOP_SELECTOR);
    assert_eq!(
        calls.emergencies().len(),
        2,
        "clicking emergency stop again must send a second emergency stop command"
    );
}
