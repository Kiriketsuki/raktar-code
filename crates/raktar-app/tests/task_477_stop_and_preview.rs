//! Group B stop line, emergency stop, and file preview tests for issue #477.

mod support;

use std::collections::BTreeSet;
use std::time::Duration;

use gpui::{AnyWindowHandle, Bounds, Pixels, TestAppContext, VisualTestContext};
use jiff::Timestamp;
use raktar_app::code_tokenizer::{CodeLanguage, TokenKind};
use raktar_app::file_preview_model::{FilePreviewText, visible_text_lines};
use raktar_app::file_preview_view::{
    FILE_PREVIEW_LINE_NUMBER_ID, FILE_PREVIEW_LINE_TEXT_ID, FILE_PREVIEW_LINES_ID,
};
use raktar_app::local_time::PresentTime;
use raktar_app::shell_runner::ShellEvent;
use raktar_app::stop_texts;
use raktar_app::system_clock::AppClock;
use raktar_app::theme::{Theme, code_color};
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
const SAMPLE_RUST_LINES: [&str; 4] = [
    "fn compute() -> i32 {",
    "let answer = 42;",
    "let label = \"ok\";",
    "// note",
];
const EXPECTED_TOKEN_KINDS: [TokenKind; 5] = [
    TokenKind::Keyword,
    TokenKind::Function,
    TokenKind::Number,
    TokenKind::String,
    TokenKind::Comment,
];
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
const STOP_ELAPSED_NINE_SECS: u64 = 9;
const STOP_ELAPSED_TWELVE_SECS: u64 = 12;
const FIXED_NOW_UNIX_SECONDS: i64 = 1_766_512_803;
const OTHER_CLIENT_ELAPSED_SECS: i64 = 3;
const REFUSED_EMERGENCY_REASON: &str = "agent worker refused kill";

fn assert_positive(label: &str, bounds: Bounds<Pixels>) {
    assert!(
        bounds.size.width.as_f32() > 0.0 && bounds.size.height.as_f32() > 0.0,
        "{label} must have positive bounds, got {bounds:?}"
    );
}

fn collect_aria_labels(tree: &str) -> Vec<String> {
    let root: Value = serde_json::from_str(tree).expect("parse a11y tree");
    root.get("nodes")
        .and_then(Value::as_object)
        .into_iter()
        .flat_map(|nodes| nodes.values())
        .filter_map(|node| node.pointer("/aria/label").and_then(Value::as_str))
        .map(str::to_string)
        .collect()
}

fn stop_line_text(visual: &mut VisualTestContext, window: AnyWindowHandle) -> Option<String> {
    with_main_view(visual, window, |view, _window, _cx| {
        view.stop_line().map(|line| line.text.clone())
    })
}

fn assert_distinct_syntax_colors(theme: Theme, theme_name: &str) {
    let mut colors = BTreeSet::new();
    for kind in EXPECTED_TOKEN_KINDS {
        let color = code_color(theme.palette, kind);
        assert_ne!(
            color, theme.palette.foreground,
            "{theme_name}: {kind:?} must differ from foreground"
        );
        colors.insert(color);
    }
    assert_eq!(
        colors.len(),
        EXPECTED_TOKEN_KINDS.len(),
        "{theme_name}: syntax token kinds must map to distinct colors"
    );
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
    window: AnyWindowHandle,
    expected_text: String,
    expected_aria: &str,
    expect_emergency: bool,
) {
    assert_eq!(stop_line_text(visual, window), Some(expected_text));
    assert_positive(
        "stop line text",
        visual
            .debug_bounds(STOP_LINE_TEXT_SELECTOR)
            .expect("stop line text bounds"),
    );
    assert_eq!(
        visual.debug_bounds(EMERGENCY_STOP_SELECTOR).is_some(),
        expect_emergency
    );
    let tree = support::a11y_tree(visual);
    assert!(tree.contains(expected_aria), "missing {expected_aria:?}");
}

fn assert_preview_tokens(source: &str) {
    let text = FilePreviewText::new(source.to_string(), source.len() as u64, false);
    let lines = visible_text_lines(CodeLanguage::Rust, &text, 0, text.line_count(), None);
    for kind in EXPECTED_TOKEN_KINDS {
        assert!(
            lines
                .iter()
                .flat_map(|line| line.tokens.iter())
                .any(|token| token.kind == kind),
            "missing tokenized kind {kind:?}"
        );
    }
    assert_distinct_syntax_colors(Theme::light(), "light");
    assert_distinct_syntax_colors(Theme::dark(), "dark");
}

// Row 94: Spec 16 A3, B18. File preview renders line numbers and distinct code colors.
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
    assert_positive(
        "preview lines",
        visual
            .debug_bounds(FILE_PREVIEW_LINES_ID)
            .expect("preview lines bounds"),
    );
    assert_positive(
        "preview line number",
        visual
            .debug_bounds(FILE_PREVIEW_LINE_NUMBER_ID)
            .expect("line number bounds"),
    );
    assert_positive(
        "preview line text",
        visual
            .debug_bounds(FILE_PREVIEW_LINE_TEXT_ID)
            .expect("line text bounds"),
    );
    let labels = collect_aria_labels(&support::a11y_tree(&mut visual));
    for expected in SAMPLE_RUST_LINES {
        assert!(
            labels.iter().any(|label| label.contains(expected)),
            "missing line {expected:?} in preview a11y labels"
        );
    }
    assert_preview_tokens(SAMPLE_RUST_SOURCE);
}

// Row 103: Spec 13 A14, B46. Stop line shows elapsed time and switches after ten seconds.
#[gpui::test]
fn spec13_a14_b46_stop_line_shows_elapsed_time_and_counts_on(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, _calls) = open_running_thread(cx, "spec13-a14-count");
    click_selector(&mut visual, COMPOSER_STOP_SELECTOR);
    assert_stop_line_step(
        &mut visual,
        window,
        stop_texts::stop_line_pending_text(0),
        stop_texts::STOP_LINE_PENDING_ARIA,
        false,
    );
    advance_stop_clock(&mut visual, STOP_STEP_THREE_SECS);
    assert_stop_line_step(
        &mut visual,
        window,
        stop_texts::stop_line_pending_text(STOP_STEP_THREE_SECS),
        stop_texts::STOP_LINE_PENDING_ARIA,
        false,
    );
    advance_stop_clock(&mut visual, STOP_STEP_SIX_SECS);
    assert_stop_line_step(
        &mut visual,
        window,
        stop_texts::stop_line_pending_text(STOP_ELAPSED_NINE_SECS),
        stop_texts::STOP_LINE_PENDING_ARIA,
        false,
    );
    advance_stop_clock(&mut visual, STOP_STEP_ONE_SEC);
    assert_stop_line_step(
        &mut visual,
        window,
        stop_texts::stop_line_unanswered_text(STOP_TIMEOUT_SECS),
        stop_texts::STOP_LINE_UNANSWERED_ARIA,
        true,
    );
    advance_stop_clock(&mut visual, STOP_STEP_TWO_SECS);
    assert_stop_line_step(
        &mut visual,
        window,
        stop_texts::stop_line_unanswered_text(STOP_ELAPSED_TWELVE_SECS),
        stop_texts::STOP_LINE_UNANSWERED_ARIA,
        true,
    );
}

// Row 104: Spec 13 A20, B20, B46. Remote stop shows stop line and emergency stop after ten seconds.
#[gpui::test]
fn spec13_a20_b20_b46_other_client_stop_shows_line_and_emergency_after_ten_seconds(
    cx: &mut TestAppContext,
) {
    let (_dir, window, mut visual, calls) = open_running_thread(cx, "spec13-a20-other-client");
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
    assert_positive(
        "remote stop line",
        visual
            .debug_bounds(STOP_LINE_SELECTOR)
            .expect("stop line bounds"),
    );
    let expected_initial = u64::try_from(OTHER_CLIENT_ELAPSED_SECS).expect("positive elapsed");
    let line = with_main_view(&mut visual, window, |view, _window, _cx| {
        view.stop_line().cloned()
    })
    .expect("stop line state");
    assert!(line.seconds >= expected_initial);
    assert_eq!(
        line.text,
        stop_texts::stop_line_pending_text(expected_initial)
    );
    assert!(visual.debug_bounds(EMERGENCY_STOP_SELECTOR).is_none());
    assert!(support::a11y_tree(&mut visual).contains(stop_texts::STOP_LINE_PENDING_ARIA));
    advance_stop_clock(&mut visual, STOP_TIMEOUT_SECS);
    assert!(calls.stops().is_empty());
    assert!(visual.debug_bounds(EMERGENCY_STOP_SELECTOR).is_some());
    assert!(support::a11y_tree(&mut visual).contains(stop_texts::STOP_LINE_UNANSWERED_ARIA));
}

// Row 105: Spec 13 A6, B24. Releasing outcome shows the still shutting down notice.
#[gpui::test]
fn spec13_a6_b24_emergency_stop_releasing_shows_still_shutting_down_notice(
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

// Row 106: Spec 13 A6, B24. Refused emergency stop shows notice with reason and keeps control.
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
    let enabled = with_main_view(&mut visual, window, |view, _window, _cx| {
        view.stop_line().is_some_and(|line| line.emergency_enabled)
    });
    assert!(enabled, "emergency stop control must remain enabled");
}
