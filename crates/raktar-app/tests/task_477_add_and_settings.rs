//! Integration tests for add project step and settings rules.
//! Group B rows 31, 32, 36, 37, and 38.

mod support;

use std::fs;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, Bounds, Context, Decorations, Modifiers, MouseButton, Pixels, TestAppContext,
    Tiling, VisualTestContext, point, px, size,
};
use raktar_app::add_step_model::{ProjectCreateCall, ProjectCreateRequest};
use raktar_app::add_step_texts::{
    ADD_PROJECT_CREATE_LABEL, ADD_PROJECT_LABEL, MISSING_FOLDER_NOTE, RELATIVE_PATH_NOTE,
};
use raktar_app::add_step_view::{ADD_STEP_ADD_ID, ADD_STEP_CHECK_DELAY, ADD_STEP_PANEL_ID};
use raktar_app::control_hint::{active_control_hint_id, has_pending_control_hint_timer};
use raktar_app::local_time::{ClockStyle, LocalZone, PresentTime, TimeDisplay, format_server_time};
use raktar_app::main_window::{AppRuntime, MainWindow, install_quit_observer, open_main_window};
use raktar_app::preferences::{ClockFormat, DevicePreferences, SendShortcut};
use raktar_app::storage::{FileStateStore, LocalStateStore};
use raktar_app::system_clock::{
    AppClock, ClockPatternRead, SystemClockFormat, TWELVE_HOUR_PATTERN, TWENTY_FOUR_HOUR_PATTERN,
};
use raktar_app::theme::{TOP_BAR_HEIGHT, Theme};
use raktar_app::window_placement::{Placement, PlacementTracker};
use raktar_app::{
    catalog_data::CatalogData, control_hint_rule::HINT_HOVER_DELAY, home_view::HOME_ADD_CONTROL_ID,
    settings_texts, shared_texts::DISABLED_DESCRIPTION, shell_runner::ShellHandle,
    sidebar_view::SIDEBAR_SETTINGS_ID, texts, top_bar::TOP_BAR_FREE_DRAG_ID,
    window_frame::set_window_system_override, window_frame_rule::WindowSystem,
};
use raktar_client::CatalogPhase;
use serde_json::{Value, json};
use support::composer::{TempDir, connected_snapshot, setup_thread, with_main_view};

const DRAW_PASSES: usize = 3;
const WAIT_LIMIT: Duration = Duration::from_secs(5);
const WAIT_STEP: Duration = Duration::from_millis(10);
const POLL_STEP: Duration = Duration::from_millis(100);
const FOLDER_CHECK_ADVANCE: Duration = Duration::from_millis(400);
const RELATIVE_CHILD_PATH: &str = "./child";
const MISSING_FOLDER_NAME: &str = "missing-folder-477";
const WIDE_WIDTH: i32 = 1100;
const WIDE_HEIGHT: i32 = 780;
const NARROW_WIDTH: f32 = 639.0;
const NARROW_HEIGHT: f32 = 700.0;
const DRAG_DELTA_X: f32 = 14.0;
const PIXEL_TOLERANCE: f32 = 1.0;
const PREFERENCES_FILE: &str = "device-preferences.json";
const SETTINGS_SCREEN_ID: &str = "settings-screen";
const SETTINGS_CLOCK_24_ID: &str = "settings-clock-24";
const SETTINGS_NAV_COMPOSER_ID: &str = "settings-nav-composer";
const SETTINGS_SEND_ALWAYS_ID: &str = "settings-send-always";
const NOTICE_ITEM_0_ID: &str = "notice-item-0";
const WINDOW_MINIMIZE_ID: &str = "window-minimize";
const WINDOW_MAXIMIZE_ID: &str = "window-maximize";
const WINDOW_CLOSE_ID: &str = "window-close";
const WINDOW_BUTTON_LABELS: [(&str, &str); 3] = [
    (WINDOW_MINIMIZE_ID, texts::WINDOW_MINIMIZE_LABEL),
    (WINDOW_MAXIMIZE_ID, texts::WINDOW_MAXIMIZE_LABEL),
    (WINDOW_CLOSE_ID, texts::WINDOW_CLOSE_LABEL),
];
const MESSAGE_ITEM_ID: &str = "u1";
const MESSAGE_ROW_ID: &str = "timeline-row-u1";
const MESSAGE_TEXT: &str = "clock check message";
const MESSAGE_TIMESTAMP: &str = "2026-01-15T17:00:00Z";
const FIXED_PRESENT_UNIX_SEC: i64 = 1_768_496_400;
const ROLE_BUTTON: &str = "Button";

struct RecordingCreateCall(Mutex<Vec<ProjectCreateRequest>>);

impl RecordingCreateCall {
    fn new() -> Arc<Self> {
        Arc::new(Self(Mutex::new(Vec::new())))
    }
    fn requests(&self) -> Vec<ProjectCreateRequest> {
        self.0.lock().expect("requests lock").clone()
    }
}

impl ProjectCreateCall for RecordingCreateCall {
    fn start_project_create(&self, request: ProjectCreateRequest) {
        self.0.lock().expect("requests lock").push(request);
    }
}

fn draw_settled(visual: &mut VisualTestContext) {
    for _ in 0..DRAW_PASSES {
        support::draw(visual);
    }
}

fn empty_catalog() -> CatalogData {
    CatalogData {
        phase: CatalogPhase::Live,
        projects: Vec::new().into(),
        threads: Vec::new().into(),
    }
}

fn open_main_at(
    cx: &mut TestAppContext,
    name: &str,
    width: i32,
    height: i32,
    system: Option<WindowSystem>,
    prepare: impl FnOnce(&TempDir),
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let dir = TempDir::new(name);
    prepare(&dir);
    let store = FileStateStore::new(dir.path());
    let placement = Placement {
        x: 0,
        y: 0,
        width,
        height,
        maximized: false,
    };
    cx.update(|app| {
        if let Some(window_system) = system {
            set_window_system_override(app, Some(window_system));
        }
        app.set_global(DevicePreferences::defaults());
        app.set_global(Theme::light());
        app.set_global(AppRuntime::new(
            None::<ShellHandle>,
            PlacementTracker::new(placement),
            Some(store),
            Instant::now(),
        ));
        install_quit_observer(app);
        open_main_window(app);
    });
    cx.run_until_parked();
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    draw_settled(&mut visual);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(connected_snapshot(), Duration::ZERO, cx);
        view.apply_catalog_data(empty_catalog(), cx);
        view.welcome_start_without_agent(cx);
        view.poll_at(Duration::ZERO, cx);
    });
    draw_settled(&mut visual);
    (dir, window, visual)
}

fn click_id(visual: &mut VisualTestContext, selector: &'static str) {
    let bounds = visual
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("missing bounds for {selector}"));
    visual.simulate_click(bounds.center(), Modifiers::none());
    draw_settled(visual);
}

fn open_add_step(
    cx: &mut TestAppContext,
    name: &str,
) -> (
    TempDir,
    AnyWindowHandle,
    VisualTestContext,
    Arc<RecordingCreateCall>,
) {
    let (dir, window, mut visual) = open_main_at(cx, name, WIDE_WIDTH, WIDE_HEIGHT, None, |_| {});
    let call = RecordingCreateCall::new();
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.add_step().update(cx, |step, _| {
            step.set_call(call.clone());
        });
    });
    click_id(&mut visual, HOME_ADD_CONTROL_ID);
    assert!(visual.debug_bounds(ADD_STEP_PANEL_ID).is_some());
    (dir, window, visual, call)
}

fn set_add_path(visual: &mut VisualTestContext, window: AnyWindowHandle, path: &str) {
    with_main_view(visual, window, |view, window, cx| {
        view.add_step()
            .update(cx, |step, cx| step.set_path_text(path, window, cx));
    });
    draw_settled(visual);
}

fn wait_ui(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    mut done: impl FnMut(&MainWindow, &mut Context<MainWindow>) -> bool,
) -> bool {
    let started = Instant::now();
    while started.elapsed() < WAIT_LIMIT {
        let ready = with_main_view(visual, window, |view, _window, cx| {
            view.poll_at(POLL_STEP, cx);
            done(view, cx)
        });
        if ready {
            return true;
        }
        std::thread::sleep(WAIT_STEP);
    }
    false
}

fn find_node_by_id<'a>(root: &'a Value, target_id: &str) -> Option<&'a Value> {
    root.get("nodes")
        .and_then(Value::as_object)?
        .values()
        .find(|node| {
            node.get("element_id")
                .and_then(Value::as_str)
                .is_some_and(|raw| support::normalize_element_id(raw) == target_id)
        })
}

fn node_aria_str<'a>(node: &'a Value, field: &str) -> Option<&'a str> {
    node.get("aria")
        .and_then(|aria| aria.get(field))
        .and_then(Value::as_str)
}

fn assert_window_button_hover_reaches(visual: &mut VisualTestContext, id: &'static str) {
    let bounds = visual.debug_bounds(id).expect("window button bounds");
    visual.simulate_mouse_move(bounds.center(), None::<MouseButton>, Modifiers::none());
    draw_settled(visual);
    assert!(visual.update(|w, cx| has_pending_control_hint_timer(w, cx)));
    visual.executor().advance_clock(HINT_HOVER_DELAY);
    visual.run_until_parked();
    draw_settled(visual);
    assert_eq!(
        visual
            .update(|w, cx| active_control_hint_id(w, cx))
            .as_deref(),
        Some(id)
    );
}

fn assert_window_buttons_above_settings(visual: &mut VisualTestContext) {
    let settings = visual.debug_bounds(SETTINGS_SCREEN_ID).expect("settings");
    let parsed: Value = serde_json::from_str(&support::a11y_tree(visual)).expect("parse a11y");
    for (id, label) in WINDOW_BUTTON_LABELS {
        let button: Bounds<Pixels> = visual.debug_bounds(id).expect("window button bounds");
        assert!(button.size.width.as_f32() > 0.0 && button.size.height.as_f32() > 0.0);
        assert!(button.bottom().as_f32() <= settings.origin.y.as_f32() + PIXEL_TOLERANCE);
        let node = find_node_by_id(&parsed, id).expect("window button a11y node");
        assert_eq!(node_aria_str(node, "role"), Some(ROLE_BUTTON));
        assert_eq!(node_aria_str(node, "label"), Some(label));
    }
}

fn drag_free_top_strip(visual: &mut VisualTestContext) {
    let bar = visual
        .debug_bounds(TOP_BAR_FREE_DRAG_ID)
        .expect("free drag strip bounds");
    let end = point(bar.center().x + px(DRAG_DELTA_X), bar.center().y);
    visual.simulate_mouse_down(bar.center(), MouseButton::Left, Modifiers::none());
    visual.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::none());
    visual.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
    draw_settled(visual);
}

fn current_preferences(visual: &mut VisualTestContext) -> DevicePreferences {
    visual.update(|_window, app| {
        app.try_global::<DevicePreferences>()
            .copied()
            .unwrap_or_default()
    })
}

fn wait_folder_note(visual: &mut VisualTestContext, window: AnyWindowHandle, expect_missing: bool) {
    assert!(FOLDER_CHECK_ADVANCE > ADD_STEP_CHECK_DELAY);
    visual.executor().advance_clock(FOLDER_CHECK_ADVANCE);
    visual.run_until_parked();
    let started = Instant::now();
    while started.elapsed() < WAIT_LIMIT {
        visual.run_until_parked();
        let matched = with_main_view(visual, window, |view, _window, cx| {
            view.poll_at(POLL_STEP, cx);
            view.add_step()
                .read_with(cx, |step, _| step.model().missing_folder_note_visible())
                == expect_missing
        });
        if matched {
            draw_settled(visual);
            return;
        }
        std::thread::sleep(WAIT_STEP);
    }
    panic!("folder check did not reach missing_folder_note_visible={expect_missing}");
}

fn opposite_clock(style: ClockStyle) -> (ClockStyle, &'static str) {
    match style {
        ClockStyle::TwentyFourHour => (ClockStyle::TwelveHour, TWELVE_HOUR_PATTERN),
        ClockStyle::TwelveHour => (ClockStyle::TwentyFourHour, TWENTY_FOUR_HOUR_PATTERN),
    }
}

fn hover_message_tree(visual: &mut VisualTestContext) -> String {
    let row = visual.debug_bounds(MESSAGE_ROW_ID).expect("message row");
    visual.simulate_mouse_move(row.center(), None::<MouseButton>, Modifiers::none());
    draw_settled(visual);
    support::a11y_tree(visual)
}

// Row 31 (07 A19): relative path shows note and disables add button on screen.
#[gpui::test]
fn spec07_a19_relative_path_shows_note_and_disables_add_button_on_screen(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, call) = open_add_step(cx, "spec07-a19-relative");
    set_add_path(&mut visual, window, RELATIVE_CHILD_PATH);
    let tree_json = support::a11y_tree(&mut visual);
    assert!(
        tree_json.contains(RELATIVE_PATH_NOTE),
        "missing relative path note in tree"
    );
    let parsed: Value = serde_json::from_str(&tree_json).expect("parse a11y tree json");
    let add_node = find_node_by_id(&parsed, ADD_STEP_ADD_ID).expect("add button a11y node");
    assert_eq!(node_aria_str(add_node, "role"), Some(ROLE_BUTTON));
    let description = node_aria_str(add_node, "description").expect("disabled description");
    assert!(description.contains(DISABLED_DESCRIPTION));
    assert!(description.contains(RELATIVE_PATH_NOTE));
    assert!(visual.debug_bounds(ADD_STEP_ADD_ID).is_some());
    click_id(&mut visual, ADD_STEP_ADD_ID);
    support::press(&mut visual, "enter");
    draw_settled(&mut visual);
    assert!(call.requests().is_empty());
}

fn assert_tree_shows_clock(tree: &str, shown: &TimeDisplay, hidden: &TimeDisplay) {
    assert!(tree.contains(&shown.time) && tree.contains(&shown.hint));
    assert!(!tree.contains(&hidden.time));
}

fn assert_add_button_label(visual: &mut VisualTestContext, expect_missing: bool, label: &str) {
    let json = support::a11y_tree(visual);
    assert_eq!(json.contains(MISSING_FOLDER_NOTE), expect_missing);
    let tree: Value = serde_json::from_str(&json).expect("parse tree");
    let button = find_node_by_id(&tree, ADD_STEP_ADD_ID).expect("add button");
    assert_eq!(node_aria_str(button, "label"), Some(label));
}

// Row 32 (07 A19): add button label switches between missing and existing folders.
#[gpui::test]
fn spec07_a19_add_button_label_switches_between_create_missing_and_existing_folder(
    cx: &mut TestAppContext,
) {
    let (dir, window, mut visual, _call) = open_add_step(cx, "spec07-a19-missing-existing");
    let target = dir.path().join(MISSING_FOLDER_NAME);
    let target_text = target.to_string_lossy().into_owned();
    set_add_path(&mut visual, window, &target_text);
    wait_folder_note(&mut visual, window, true);
    assert_add_button_label(&mut visual, true, ADD_PROJECT_CREATE_LABEL);
    fs::create_dir_all(&target).expect("create target folder");
    set_add_path(&mut visual, window, &target_text);
    wait_folder_note(&mut visual, window, false);
    assert_add_button_label(&mut visual, false, ADD_PROJECT_LABEL);
}

fn assert_x11_drag_and_close(
    cx: &mut TestAppContext,
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    moves: &Arc<AtomicUsize>,
) {
    // GPUI 0.3.0 leaves TestWindow::minimize and TestWindow::zoom unimplemented.
    // Clicking Minimize or Maximize on X11 client decorations panics in GPUI.
    // Hover checks prove settings never blocks pointer hit testing on either button.
    visual.update(|_, app| set_window_system_override(app, Some(WindowSystem::X11)));
    let client = Decorations::Client {
        tiling: Tiling::default(),
    };
    visual.simulate_window_decorations_change(window, client);
    draw_settled(visual);
    assert_window_buttons_above_settings(visual);
    drag_free_top_strip(visual);
    assert_eq!(moves.load(Ordering::Acquire), 1);
    visual.simulate_resize(size(px(WIDE_WIDTH as f32), px(WIDE_HEIGHT as f32)));
    draw_settled(visual);
    assert_window_buttons_above_settings(visual);
    assert_window_button_hover_reaches(visual, WINDOW_MINIMIZE_ID);
    assert_window_button_hover_reaches(visual, WINDOW_MAXIMIZE_ID);
    drag_free_top_strip(visual);
    assert_eq!(moves.load(Ordering::Acquire), 2);
    let close = visual
        .debug_bounds(WINDOW_CLOSE_ID)
        .expect("window close bounds");
    visual.simulate_click(close.center(), Modifiers::none());
    cx.run_until_parked();
    assert!(cx.windows().is_empty());
}

// Row 36 (15 A63, B213, B214): settings top strip moves window and buttons work above it.
#[gpui::test]
fn spec15_a63_b214_settings_top_strip_moves_window_and_window_buttons_work(
    cx: &mut TestAppContext,
) {
    let win_sys = Some(WindowSystem::Windows);
    let (_dir, window, mut visual) =
        open_main_at(cx, "spec15-a63", WIDE_WIDTH, WIDE_HEIGHT, win_sys, |_| {});
    let moves = Arc::new(AtomicUsize::new(0));
    let moves_hook = Arc::clone(&moves);
    with_main_view(&mut visual, window, |view, window, cx| {
        view.set_window_move_hook(move |_| {
            moves_hook.fetch_add(1, Ordering::AcqRel);
        });
        view.open_settings(None, window, cx);
    });
    draw_settled(&mut visual);
    assert_window_buttons_above_settings(&mut visual);
    assert_window_button_hover_reaches(&mut visual, WINDOW_MINIMIZE_ID);
    assert_window_button_hover_reaches(&mut visual, WINDOW_MAXIMIZE_ID);
    click_id(&mut visual, WINDOW_MINIMIZE_ID);
    assert!(visual.debug_bounds(SETTINGS_SCREEN_ID).is_some());
    click_id(&mut visual, WINDOW_MAXIMIZE_ID);
    assert!(visual.debug_bounds(SETTINGS_SCREEN_ID).is_some());
    visual.simulate_resize(size(px(NARROW_WIDTH), px(NARROW_HEIGHT)));
    draw_settled(&mut visual);
    assert_window_buttons_above_settings(&mut visual);
    let narrow_settings = visual.debug_bounds(SETTINGS_SCREEN_ID).expect("narrow");
    assert!((narrow_settings.origin.y.as_f32() - TOP_BAR_HEIGHT).abs() <= PIXEL_TOLERANCE);
    assert_x11_drag_and_close(cx, &mut visual, window, &moves);
}

// Row 37 (15 A16, E2): failed clock and send shortcut writes keep values with no notice.
#[gpui::test]
fn spec15_a16_e2_failed_clock_and_send_shortcut_save_keeps_values_without_notice(
    cx: &mut TestAppContext,
) {
    let (dir, window, mut visual) = open_main_at(
        cx,
        "spec15-a16-e2-clock-send",
        WIDE_WIDTH,
        WIDE_HEIGHT,
        None,
        |dir| {
            fs::create_dir(dir.path().join(PREFERENCES_FILE)).expect("block preferences file");
        },
    );
    click_id(&mut visual, SIDEBAR_SETTINGS_ID);
    assert!(visual.debug_bounds(SETTINGS_SCREEN_ID).is_some());
    click_id(&mut visual, SETTINGS_CLOCK_24_ID);
    click_id(&mut visual, SETTINGS_NAV_COMPOSER_ID);
    click_id(&mut visual, SETTINGS_SEND_ALWAYS_ID);
    let kept = DevicePreferences::defaults()
        .with_clock_format(ClockFormat::TwentyFourHour)
        .with_send_shortcut(SendShortcut::PrimaryModifierEnterAlways);
    assert_eq!(current_preferences(&mut visual), kept);
    let settled = wait_ui(&mut visual, window, |view, cx| {
        !view.preference_writes_pending(cx)
    });
    assert!(settled, "preference writes did not settle");
    draw_settled(&mut visual);
    assert_eq!(current_preferences(&mut visual), kept);
    assert!(visual.debug_bounds(NOTICE_ITEM_0_ID).is_none());
    let tree = support::a11y_tree(&mut visual);
    assert!(!tree.contains(settings_texts::THEME_NOT_SAVED_NOTICE));
    let store = FileStateStore::new(dir.path());
    assert_eq!(store.load_preferences(), DevicePreferences::defaults());
}

fn clock_message_item() -> Value {
    json!({
        "item_id": MESSAGE_ITEM_ID, "thread_id": support::composer::THREAD_ID, "run_id": "r1",
        "ordinal": 1, "type": "message", "status": "completed", "updated_at": MESSAGE_TIMESTAMP,
        "body": { "role": "user", "maker": "user", "text": MESSAGE_TEXT, "created_at": MESSAGE_TIMESTAMP }
    })
}

#[cfg(target_os = "windows")]
fn assert_windows_activation_restores_clock(
    visual: &mut VisualTestContext,
    expected_loaded: &TimeDisplay,
    expected_opposite: &TimeDisplay,
) {
    visual.deactivate_window();
    visual.run_until_parked();
    draw_settled(visual);
    visual.update(|window, _| window.activate_window());
    visual.run_until_parked();
    assert_tree_shows_clock(
        &hover_message_tree(visual),
        expected_loaded,
        expected_opposite,
    );
}

// Row 38 (15 A8, B19): timeline follows SystemClockFormat::load under SystemDefault.
#[gpui::test]
fn spec15_a8_b19_timeline_follows_system_clock_under_system_default(cx: &mut TestAppContext) {
    // Tests cannot change the host registry or locale. Start from the real load,
    // refresh with the opposite pattern, and reactivate on Windows to re-read it.
    let now = PresentTime::from_unix_seconds(FIXED_PRESENT_UNIX_SEC);
    let zone = LocalZone::system();
    let loaded = SystemClockFormat::load();
    let loaded_style = loaded.style(ClockFormat::SystemDefault);
    let (opposite_style, opposite_pattern) = opposite_clock(loaded_style);
    let expected_loaded =
        format_server_time(MESSAGE_TIMESTAMP, &zone, now, loaded_style).expect("loaded");
    let expected_opposite =
        format_server_time(MESSAGE_TIMESTAMP, &zone, now, opposite_style).expect("opposite");
    let (_dir, window, mut visual) =
        open_main_at(cx, "spec15-a8", WIDE_WIDTH, WIDE_HEIGHT, None, |_| {});
    let items = json!({ "runs": [], "items": [clock_message_item()] });
    setup_thread(&mut visual, window, items);
    cx.update(|app| {
        app.set_global(loaded.clone());
        app.set_global(DevicePreferences::defaults());
        app.set_global(AppClock(now));
        app.refresh_windows();
    });
    let tree_loaded = hover_message_tree(&mut visual);
    assert_tree_shows_clock(&tree_loaded, &expected_loaded, &expected_opposite);
    cx.update(|app| {
        let mut refreshed = loaded.clone();
        assert!(
            refreshed
                .refresh_with(|| ClockPatternRead::Pattern(opposite_pattern.to_string()))
                .is_none()
        );
        app.set_global(refreshed);
        app.refresh_windows();
    });
    let tree_opposite = hover_message_tree(&mut visual);
    assert_tree_shows_clock(&tree_opposite, &expected_opposite, &expected_loaded);
    #[cfg(target_os = "windows")]
    assert_windows_activation_restores_clock(&mut visual, &expected_loaded, &expected_opposite);
}

#[cfg(target_os = "windows")]
fn parse_reg_short_time(stdout: &str) -> Option<String> {
    stdout.lines().find_map(|line| {
        let rest = line.trim().strip_prefix("sShortTime")?.trim_start();
        let value = rest.split_once(char::is_whitespace)?.1.trim();
        (!value.is_empty()).then(|| value.to_string())
    })
}

#[cfg(target_os = "windows")]
fn pattern_is_24_hour(pattern: &str) -> bool {
    let mut quote: Option<char> = None;
    for ch in pattern.chars() {
        match (quote, ch) {
            (Some(open), c) if c == open => quote = None,
            (Some(_), _) => {}
            (None, '\'' | '"') => quote = Some(ch),
            (None, 'H') => return true,
            (None, 'h') => return false,
            (None, _) => {}
        }
    }
    true
}

// Row 38 (15 A8, B19): live Windows registry read matches SystemClockFormat::load().
#[cfg(target_os = "windows")]
#[test]
fn spec15_a8_b19_windows_system_clock_reads_registry_under_system_default() {
    use std::process::Command;
    const REG_EXE: &str = "reg.exe";
    const REG_KEY: &str = r"HKCU\Control Panel\International";
    const REG_VALUE: &str = "sShortTime";
    let loaded = SystemClockFormat::load();
    let output = Command::new(REG_EXE)
        .args(["query", REG_KEY, "/v", REG_VALUE])
        .output()
        .expect("query Windows short time registry value");
    let expected = output
        .status
        .success()
        .then(|| parse_reg_short_time(&String::from_utf8_lossy(&output.stdout)))
        .flatten();
    match expected {
        Some(pattern) => {
            assert_eq!(loaded.short_time(), Some(pattern.as_str()));
            let style = if pattern_is_24_hour(&pattern) {
                ClockStyle::TwentyFourHour
            } else {
                ClockStyle::TwelveHour
            };
            assert_eq!(loaded.style(ClockFormat::SystemDefault), style);
        }
        None => {
            assert_eq!(loaded.short_time(), None);
            assert_eq!(
                loaded.style(ClockFormat::SystemDefault),
                ClockStyle::TwentyFourHour
            );
        }
    }
}
