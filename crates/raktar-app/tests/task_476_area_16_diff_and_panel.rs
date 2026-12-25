//! Area 16 diff and work panel integration tests for issue #476.

mod support;

use std::collections::BTreeSet;
use std::time::Instant;

use gpui::{
    AnyWindowHandle, AppContext, Background, Bounds, Hsla, Modifiers, MouseButton, Pixels, Quad,
    TestAppContext, VisualTestContext, point, px, rgb,
};
use raktar_app::code_tokenizer::{CodeLanguage, TokenKind};
use raktar_app::file_diff_model::{DiffLayout, FileDiffTab, tokenize_diff_text};
use raktar_app::file_diff_parser::{DiffLineKind, ParsedPatch, parse_unified_patch};
use raktar_app::file_diff_view::{
    FILE_DIFF_BODY_TOGGLE_ID, FILE_DIFF_COPY_PATH_ID, FILE_DIFF_LAYOUT_ID, FILE_DIFF_LINES_ID,
    FILE_DIFF_WHITESPACE_ID, FILE_DIFF_WRAP_ID,
};
use raktar_app::main_window::{AppRuntime, install_quit_observer, open_main_window};
use raktar_app::route_view::Route;
use raktar_app::shell_runner::ShellHandle;
use raktar_app::storage::FileStateStore;
use raktar_app::theme::{self, Palette, Theme};
use raktar_app::window_placement::{Placement, PlacementTracker};
use raktar_app::work_panel_model::{WorkPanelPlacement, WorkPanelTab};
use raktar_app::work_panel_texts;
use raktar_app::work_panel_view::{
    WORK_PANEL_CONVERSATION_ID, WORK_PANEL_OVERLAY_DIM_ID, WORK_PANEL_OVERLAY_ID,
    WORK_PANEL_PANEL_ID, WORK_PANEL_TOGGLE_ID,
};
use raktar_client::{FileChange, FileChangeKind, FileDiffResult};
use serde_json::{Map, Value};
use support::composer::{THREAD_ID, composer_focused, composer_text, with_main_view};
use support::file_preview::{
    PANEL_WINDOW_HEIGHT, PANEL_WINDOW_WIDTH, TempDir, catalog, thread_data,
};
use support::stop::{focus_composer, open_running_thread};

const WORK_FOLDER: &str = "/work";
const OVERLAY_WINDOW_WIDTH: i32 = 950;
const PIXEL_TOLERANCE: f32 = 1.0;
const COLOR_TOLERANCE: f32 = 0.01;
const PARK_CURSOR_X: f32 = 1.0;
const PARK_CURSOR_Y: f32 = 1.0;
const ROLE_BUTTON: &str = "Button";
const DISALLOWED_ROLES: [&str; 12] = [
    "TextInput",
    "MultilineTextInput",
    "SearchInput",
    "EditableText",
    "ComboBox",
    "CheckBox",
    "RadioButton",
    "Slider",
    "SpinButton",
    "Switch",
    "Link",
    "MenuItem",
];
const EXPECTED_DIFF_PANEL_BUTTONS: [&str; 7] = [
    FILE_DIFF_BODY_TOGGLE_ID,
    FILE_DIFF_COPY_PATH_ID,
    FILE_DIFF_LAYOUT_ID,
    FILE_DIFF_WHITESPACE_ID,
    FILE_DIFF_WRAP_ID,
    "work-panel-tab-0",
    "work-panel-tab-close-0",
];
const MULTI_HUNK_RUST_PATCH: &str = "@@ -1,3 +1,3 @@\n fn alpha() {\n-    let old = 1;\n+    let new = 2;\n }\n@@ -10,3 +10,3 @@\n // note\n-    let prev = 3;\n+    let next = 4;\n fn beta() {}\n";

fn open_closed_panel_with_worker(
    cx: &mut TestAppContext,
    name: &str,
    width: i32,
    height: i32,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let dir = TempDir::new(name);
    let store = FileStateStore::new(dir.path());
    let placement = Placement {
        x: 0,
        y: 0,
        width,
        height,
        maximized: false,
    };
    cx.update(|app| {
        app.set_global(AppRuntime::new(
            None::<ShellHandle>,
            PlacementTracker::new(placement),
            Some(store),
            Instant::now(),
        ));
        install_quit_observer(app);
    });
    cx.update(open_main_window);
    cx.run_until_parked();
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    support::draw(&mut visual);
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_route(
            Route::Thread {
                environment_id: "env-1".to_string(),
                thread_id: THREAD_ID.to_string(),
            },
            window,
            cx,
        );
        view.apply_catalog_data(catalog(WORK_FOLDER), cx);
        view.apply_thread_data(Some(thread_data(THREAD_ID)), cx);
    });
    support::draw(&mut visual);
    let worker = support::spawn_unstarted_worker(dir.path());
    support::install_shell_runtime(cx, dir.path(), width, height, worker);
    (dir, window, visual)
}

fn click_and_park_pointer(visual: &mut VisualTestContext, selector: &'static str) {
    let bounds = visual.debug_bounds(selector).expect("control bounds");
    visual.simulate_click(bounds.center(), Modifiers::none());
    visual.simulate_mouse_move(
        point(px(PARK_CURSOR_X), px(PARK_CURSOR_Y)),
        None::<MouseButton>,
        Modifiers::none(),
    );
    support::draw(visual);
}

fn parse_a11y_nodes(tree: &str) -> Map<String, Value> {
    let parsed: Value = serde_json::from_str(tree).expect("parse a11y tree json");
    parsed
        .get("nodes")
        .and_then(Value::as_object)
        .cloned()
        .expect("a11y nodes map")
}

fn node_element_id(node: &Value) -> Option<&str> {
    node.get("element_id")
        .and_then(Value::as_str)
        .map(support::normalize_element_id)
}

fn find_toggle_toggled(tree: &str) -> (String, String) {
    let nodes = parse_a11y_nodes(tree);
    let node = nodes
        .values()
        .find(|node| node_element_id(node) == Some(WORK_PANEL_TOGGLE_ID))
        .expect("work panel toggle node");
    assert_eq!(
        node.pointer("/aria/role").and_then(Value::as_str),
        Some(ROLE_BUTTON)
    );
    let toggled = node
        .pointer("/aria/toggled")
        .and_then(Value::as_str)
        .expect("toggle aria toggled")
        .to_string();
    let label = node
        .pointer("/aria/label")
        .and_then(Value::as_str)
        .expect("toggle aria label")
        .to_string();
    (toggled, label)
}

fn quad_matches_bounds(quad: &Quad, scale: f32, bounds: Bounds<Pixels>) -> bool {
    let left = quad.bounds.origin.x.as_f32() / scale;
    let top = quad.bounds.origin.y.as_f32() / scale;
    let width = quad.bounds.size.width.as_f32() / scale;
    let height = quad.bounds.size.height.as_f32() / scale;
    (left - bounds.origin.x.as_f32()).abs() <= PIXEL_TOLERANCE
        && (top - bounds.origin.y.as_f32()).abs() <= PIXEL_TOLERANCE
        && (width - bounds.size.width.as_f32()).abs() <= PIXEL_TOLERANCE
        && (height - bounds.size.height.as_f32()).abs() <= PIXEL_TOLERANCE
}

fn quad_inside_bounds(quad: &Quad, scale: f32, bounds: Bounds<Pixels>) -> bool {
    let left = quad.bounds.origin.x.as_f32() / scale;
    let top = quad.bounds.origin.y.as_f32() / scale;
    let right = left + quad.bounds.size.width.as_f32() / scale;
    let bottom = top + quad.bounds.size.height.as_f32() / scale;
    left >= bounds.origin.x.as_f32() - PIXEL_TOLERANCE
        && right <= bounds.right().as_f32() + PIXEL_TOLERANCE
        && top >= bounds.origin.y.as_f32() - PIXEL_TOLERANCE
        && bottom <= bounds.bottom().as_f32() + PIXEL_TOLERANCE
}

fn hsla_matches(left: Hsla, right: Hsla) -> bool {
    (left.h - right.h).abs() < COLOR_TOLERANCE
        && (left.s - right.s).abs() < COLOR_TOLERANCE
        && (left.l - right.l).abs() < COLOR_TOLERANCE
        && (left.a - right.a).abs() < COLOR_TOLERANCE
}

fn scene_quads_and_palette(visual: &mut VisualTestContext) -> (Vec<Quad>, f32, Palette) {
    visual.update(|window, cx| {
        let theme = cx
            .try_global::<Theme>()
            .copied()
            .unwrap_or_else(Theme::light);
        (window.painted_quads(), window.scale_factor(), theme.palette)
    })
}

fn assert_toggle_colors(visual: &mut VisualTestContext, open: bool) {
    let bounds = visual
        .debug_bounds(WORK_PANEL_TOGGLE_ID)
        .expect("toggle bounds");
    let (quads, scale, palette) = scene_quads_and_palette(visual);
    let expected_bg = Background::from(rgb(if open {
        palette.selection_background
    } else {
        palette.panel
    }));
    let expected_border = Hsla::from(rgb(if open { palette.accent } else { palette.border }));
    assert!(
        quads
            .iter()
            .any(|quad| quad.background == expected_bg && quad_matches_bounds(quad, scale, bounds))
    );
    assert!(quads.iter().any(|quad| {
        hsla_matches(quad.border_color, expected_border) && quad_matches_bounds(quad, scale, bounds)
    }));
}

fn open_loaded_rust_diff(visual: &mut VisualTestContext, window: AnyWindowHandle) -> FileDiffTab {
    with_main_view(visual, window, |view, window, cx| {
        view.open_work_panel_diff_file("src/lib.rs", window, cx);
    });
    support::draw(visual);
    let read = with_main_view(visual, window, |view, _window, _cx| {
        view.current_work_panel_state()
            .tabs()
            .iter()
            .find_map(WorkPanelTab::file_diff)
            .cloned()
            .expect("diff tab")
    })
    .read_number;
    let result = FileDiffResult {
        file_change: Some(FileChange {
            path: "src/lib.rs".to_string(),
            previous_path: None,
            change_kind: FileChangeKind::Changed,
            added_lines: 2,
            removed_lines: 2,
        }),
        patch: MULTI_HUNK_RUST_PATCH.to_string(),
        is_truncated: false,
    };
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_work_panel_diff_result(read, Ok(result), cx);
    });
    support::draw(visual);
    with_main_view(visual, window, |view, _window, _cx| {
        view.current_work_panel_state()
            .tabs()
            .iter()
            .find_map(WorkPanelTab::file_diff)
            .cloned()
            .expect("loaded diff tab")
    })
}

fn assert_diff_row_quads(visual: &mut VisualTestContext, lines_bounds: Bounds<Pixels>) {
    let (quads, scale, palette) = scene_quads_and_palette(visual);
    let added_bg = Background::from(rgb(palette.diff_added_background));
    let removed_bg = Background::from(rgb(palette.diff_removed_background));
    let hunk_bg = Background::from(rgb(palette.diff_hunk_background));
    let context_bg = Background::from(rgb(palette.code_background));
    assert_ne!(added_bg, removed_bg);
    assert_ne!(added_bg, context_bg);
    assert_ne!(removed_bg, context_bg);
    let added_rows: Vec<&Quad> = quads
        .iter()
        .filter(|quad| quad.background == added_bg && quad_inside_bounds(quad, scale, lines_bounds))
        .collect();
    let removed_rows: Vec<&Quad> = quads
        .iter()
        .filter(|quad| {
            quad.background == removed_bg && quad_inside_bounds(quad, scale, lines_bounds)
        })
        .collect();
    let hunk_rows: Vec<&Quad> = quads
        .iter()
        .filter(|quad| quad.background == hunk_bg && quad_inside_bounds(quad, scale, lines_bounds))
        .collect();
    assert!(added_rows.len() >= 2);
    assert!(removed_rows.len() >= 2);
    assert!(hunk_rows.len() >= 2);
}

fn assert_diff_syntax_colors(visual: &mut VisualTestContext) {
    let (_, _, palette) = scene_quads_and_palette(visual);
    let tokens = [
        tokenize_diff_text(CodeLanguage::Rust, "    let new = 2;"),
        tokenize_diff_text(CodeLanguage::Rust, " // note"),
        tokenize_diff_text(CodeLanguage::Rust, " fn beta() {}"),
    ];
    let colors: BTreeSet<u32> = tokens
        .iter()
        .flat_map(|line| line.iter())
        .filter(|token| token.kind != TokenKind::Plain)
        .map(|token| theme::code_color(palette, token.kind))
        .collect();
    assert!(colors.len() >= 3);
    assert!(colors.contains(&theme::code_color(palette, TokenKind::Keyword)));
    assert!(colors.contains(&theme::code_color(palette, TokenKind::Number)));
    assert!(colors.contains(&theme::code_color(palette, TokenKind::Comment)));
}

fn collect_panel_controls(nodes: &Map<String, Value>, node: &Value, buttons: &mut Vec<String>) {
    if let Some(role) = node.pointer("/aria/role").and_then(Value::as_str) {
        assert!(
            !DISALLOWED_ROLES.contains(&role),
            "unexpected interactive role {role} in diff panel"
        );
        if role == ROLE_BUTTON {
            let id = node_element_id(node).unwrap_or("").to_string();
            buttons.push(id);
        }
    }
    if let Some(children) = node.get("children").and_then(Value::as_array) {
        for child_key in children.iter().filter_map(Value::as_str) {
            if let Some(child) = nodes.get(child_key) {
                collect_panel_controls(nodes, child, buttons);
            }
        }
    }
}

// Spec 16 A1, recount row 16-A1-04.
#[gpui::test]
fn task_476_16_a1_04_work_panel_toggle_pressed_state_follows_open(cx: &mut TestAppContext) {
    let (_dir, _window, mut visual) = open_closed_panel_with_worker(
        cx,
        "a1-04-toggle-pressed",
        PANEL_WINDOW_WIDTH,
        PANEL_WINDOW_HEIGHT,
    );
    visual.simulate_mouse_move(
        point(px(PARK_CURSOR_X), px(PARK_CURSOR_Y)),
        None::<MouseButton>,
        Modifiers::none(),
    );
    support::draw(&mut visual);
    assert!(visual.debug_bounds(WORK_PANEL_PANEL_ID).is_none());
    let (closed_toggled, closed_label) = find_toggle_toggled(&support::a11y_tree(&mut visual));
    assert_eq!(closed_toggled, "False");
    assert_eq!(closed_label, work_panel_texts::TOGGLE_SHOW_LABEL);
    assert_toggle_colors(&mut visual, false);

    click_and_park_pointer(&mut visual, WORK_PANEL_TOGGLE_ID);
    assert!(visual.debug_bounds(WORK_PANEL_PANEL_ID).is_some());
    let (open_toggled, open_label) = find_toggle_toggled(&support::a11y_tree(&mut visual));
    assert_eq!(open_toggled, "True");
    assert_eq!(open_label, work_panel_texts::TOGGLE_HIDE_LABEL);
    assert_toggle_colors(&mut visual, true);

    click_and_park_pointer(&mut visual, WORK_PANEL_TOGGLE_ID);
    assert!(visual.debug_bounds(WORK_PANEL_PANEL_ID).is_none());
    let (again_toggled, again_label) = find_toggle_toggled(&support::a11y_tree(&mut visual));
    assert_eq!(again_toggled, "False");
    assert_eq!(again_label, work_panel_texts::TOGGLE_SHOW_LABEL);
    assert_toggle_colors(&mut visual, false);
}

// Spec 16 A7, recount row 16-A7-05.
#[gpui::test]
fn task_476_16_a7_05_diff_view_parses_hunks_row_colors_and_highlighting(cx: &mut TestAppContext) {
    let ParsedPatch::Hunks(parsed) = parse_unified_patch(MULTI_HUNK_RUST_PATCH, None, false) else {
        panic!("expected parsed hunks");
    };
    assert_eq!(parsed.hunks.len(), 2);
    assert!(parsed.hunks.iter().all(|hunk| {
        hunk.lines.iter().any(|l| l.kind == DiffLineKind::Context)
            && hunk.lines.iter().any(|l| l.kind == DiffLineKind::Added)
            && hunk.lines.iter().any(|l| l.kind == DiffLineKind::Removed)
    }));

    let (_dir, window, mut visual) = open_closed_panel_with_worker(
        cx,
        "a7-05-diff-colors",
        PANEL_WINDOW_WIDTH,
        PANEL_WINDOW_HEIGHT,
    );
    let diff = open_loaded_rust_diff(&mut visual, window);
    assert_eq!(diff.layout, DiffLayout::OneColumn);
    let lines = visual.debug_bounds(FILE_DIFF_LINES_ID).expect("diff lines");
    assert_diff_row_quads(&mut visual, lines);
    assert_diff_syntax_colors(&mut visual);
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("@@ -1,3 +1,3 @@"));
    assert!(tree.contains("@@ -10,3 +10,3 @@"));
    assert!(tree.contains("let old = 1;"));
    assert!(tree.contains("let new = 2;"));
    click_and_park_pointer(&mut visual, FILE_DIFF_LAYOUT_ID);
    let split_lines = visual
        .debug_bounds(FILE_DIFF_LINES_ID)
        .expect("split diff lines");
    assert_diff_row_quads(&mut visual, split_lines);
}

// Spec 16 A9, recount row 16-A9-06.
#[gpui::test]
fn task_476_16_a9_06_diff_view_has_only_readonly_controls(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_closed_panel_with_worker(
        cx,
        "a9-06-readonly-diff",
        PANEL_WINDOW_WIDTH,
        PANEL_WINDOW_HEIGHT,
    );
    let _diff = open_loaded_rust_diff(&mut visual, window);
    let tree = support::a11y_tree(&mut visual);
    let nodes = parse_a11y_nodes(&tree);
    let panel = nodes
        .values()
        .find(|node| {
            node_element_id(node) == Some(WORK_PANEL_PANEL_ID)
                || node.pointer("/aria/label").and_then(Value::as_str)
                    == Some(work_panel_texts::PANEL_ARIA_LABEL)
        })
        .expect("work panel node");
    let mut buttons = Vec::new();
    collect_panel_controls(&nodes, panel, &mut buttons);
    buttons.sort();
    assert_eq!(buttons, EXPECTED_DIFF_PANEL_BUTTONS);
}

// Spec 16 A23, recount row 16-A23-01.
#[gpui::test]
fn task_476_16_a23_01_overlay_at_950px_takes_focus_on_path_reference(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_closed_panel_with_worker(
        cx,
        "a23-01-overlay-focus",
        OVERLAY_WINDOW_WIDTH,
        PANEL_WINDOW_HEIGHT,
    );
    focus_composer(&mut visual, window);
    assert!(composer_focused(&mut visual, window));
    assert!(visual.debug_bounds(WORK_PANEL_PANEL_ID).is_none());

    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_work_panel_preview("src/main.rs", Some(1), window, cx);
    });
    support::draw(&mut visual);
    let placement = with_main_view(&mut visual, window, |view, _window, _cx| {
        view.work_panel_frame_view().placement
    });
    assert_eq!(placement, WorkPanelPlacement::Overlay);
    assert!(visual.debug_bounds(WORK_PANEL_OVERLAY_ID).is_some());
    assert!(visual.debug_bounds(WORK_PANEL_OVERLAY_DIM_ID).is_some());
    let panel = visual
        .debug_bounds(WORK_PANEL_PANEL_ID)
        .expect("overlay panel");
    let chat = visual
        .debug_bounds(WORK_PANEL_CONVERSATION_ID)
        .expect("chat area");
    assert!(panel.origin.x.as_f32() < chat.right().as_f32());
    assert!(panel.right().as_f32() > chat.origin.x.as_f32());
    assert!(panel.origin.y.as_f32() < chat.bottom().as_f32());
    assert!(panel.bottom().as_f32() > chat.origin.y.as_f32());
    assert!(!composer_focused(&mut visual, window));
    assert!(with_main_view(&mut visual, window, |view, window, _cx| {
        view.work_panel_has_focus(window)
    }));
}

// Spec 16 A23, recount row 16-A23-04.
#[gpui::test]
fn task_476_16_a23_04_escape_in_empty_composer_sends_stop_thread(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, calls) = open_running_thread(cx, "a23-04-composer-escape");
    focus_composer(&mut visual, window);
    assert!(composer_focused(&mut visual, window));
    assert_eq!(composer_text(&mut visual, window).as_deref(), Some(""));

    support::press(&mut visual, "escape");
    support::draw(&mut visual);
    let stops = calls.stops();
    assert_eq!(stops.len(), 1);
    assert_eq!(stops[0].1.thread_id, THREAD_ID);
    assert!(visual.debug_bounds("stop-line").is_some());
    assert!(composer_focused(&mut visual, window));
}
