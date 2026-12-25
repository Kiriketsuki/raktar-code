//! GPUI window tests for settings search.
//! Spec 15 B5, B6, B215, B216, B217, B218, E7, A2, A65 and A67.

mod support;

#[path = "settings_search_window/keyboard_search.rs"]
mod keyboard_search;
#[path = "settings_search_window/review_repairs.rs"]
mod review_repairs;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, AppContext, Bounds, FocusHandle, Hsla, Modifiers, MouseButton, Pixels,
    TestAppContext, VisualTestContext, Window, point, px, rgb, size,
};
use raktar_app::control_look::{focus_mark_visible, window_focus_origin};
use raktar_app::control_look_rule::{ControlKind, FocusOrigin};
use raktar_app::environment_bindings::KeyboardBindings;
use raktar_app::environment_data::EnvironmentViewData;
use raktar_app::environment_parts::{EnvironmentParts, LocalAgentSettings, LocalAgentVariable};
use raktar_app::local_connection::LocalConnectionView;
use raktar_app::main_window::{AppRuntime, MainWindow, install_quit_observer, open_main_window};
use raktar_app::preferences::{AppearanceMode, DevicePreferences};
use raktar_app::providers_page::{ROW_EXECUTABLE_ID, ROW_VARIABLES_ID};
use raktar_app::route_view::CatalogData;
use raktar_app::settings_search_texts as search_texts;
use raktar_app::shell_runner::{ShellEvent, ShellHandle, ShellSnapshot};
use raktar_app::sidebar_view::SIDEBAR_SETTINGS_ID;
use raktar_app::storage::FileStateStore;
use raktar_app::theme::{LIGHT_PALETTE, Palette, SETTINGS_NAV_STRIP_WIDTH, Theme};
use raktar_app::window_placement::{Placement, PlacementTracker};
use raktar_client::ConnectionState;
use serde_json::{Value, json};

static NEXT_ID: AtomicU64 = AtomicU64::new(0);
const PLACE_TOLERANCE: f32 = 1.0;
const FOCUS_COLOR_EPSILON: f32 = 0.01;
const FOCUS_MIN_ALPHA: f32 = 0.9;
const FOCUS_POS_TOLERANCE: f32 = 2.0;
const FRAME_DRAW_LIMIT: usize = 4;
const WIDE_WIDTH: i32 = 1100;
const WIDE_HEIGHT: i32 = 780;
const SHORT_WIDTH: i32 = 900;
const SHORT_SCROLL_HEIGHT: i32 = 400;
const SHORT_FOCUS_HEIGHT: i32 = 420;
const THRESHOLD_WIDE: i32 = 768;
const THRESHOLD_NARROW: i32 = 767;
const THRESHOLD_HEIGHT: i32 = 700;
const RESIZE_WIDE_WIDTH: i32 = 1000;
const RESIZE_NARROW_WIDTH: i32 = 700;
const RESIZE_HEIGHT: i32 = 700;
const OUTSIDE_OVERLAY_OFFSET: f32 = 40.0;
const ROW_CLOCK_ID: &str = "settings-row-clock";
const ROW_APPEARANCE_ID: &str = "settings-row-appearance";
const SCREEN_ID: &str = "settings-screen";
const HEADER_ID: &str = "settings-header";
const NAV_ID: &str = "settings-nav";
const PAGE_BASIC_ID: &str = "settings-page-basic";
const PAGE_LOOK_ID: &str = "settings-page-look";
const PAGE_PROVIDERS_ID: &str = "settings-page-providers";
const NAV_PROVIDERS_ID: &str = "settings-nav-providers";
const PLACEHOLDER_ID: &str = "text-field-placeholder";
const CLOCK_SYSTEM_ID: &str = "settings-clock-system";
const APPEARANCE_SYSTEM_ID: &str = "settings-appearance-system";
const RESTORE_BUTTON_ID: &str = "settings-restore-defaults";
const DIALOG_CONFIRM_ID: &str = "dialog-confirm";
const QUERY_LOOK: &str = "Look";
const QUERY_TIMELINE: &str = "timeline";
const QUERY_EXECUTABLE: &str = "Executable";
const QUERY_NO_MATCH: &str = "zzzznoresult";
const QUERY_VARIABLES: &str = "variables";
const QUERY_CLOCK: &str = "clock";
const QUERY_APPEARANCE: &str = "appearance";
const QUERY_LOOK_LOWER: &str = "look";

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-app-settings-search-{name}-{}-{id}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn with_main_view<R>(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    change: impl FnOnce(&mut MainWindow, &mut Window, &mut gpui::Context<MainWindow>) -> R,
) -> R {
    visual
        .update_window(window, |root, window, cx| {
            let view = root
                .downcast::<MainWindow>()
                .map_err(|_| ())
                .expect("main view");
            view.update(cx, |view, cx| change(view, window, cx))
        })
        .expect("update main window")
}

fn open_app(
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
        app.set_global(DevicePreferences::defaults());
        app.set_global(Theme::light());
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
    support::activate(&mut visual);
    support::draw(&mut visual);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_catalog_data(CatalogData::default(), cx);
        view.welcome_start_without_agent(cx);
        view.poll_at(Duration::ZERO, cx);
        cx.notify();
    });
    support::draw(&mut visual);
    (dir, window, visual)
}

fn provider_record() -> Value {
    json!({
        "provider_id": "local-acp",
        "status": "ready",
        "found": true,
        "version": "1.2.3",
        "sign_in_status": "unknown",
        "checked_at": "2026-01-15T12:00:00Z",
        "models": [{"id": "default", "name": "Default"}],
        "permission_modes": ["ask_first", "accept_edits", "unrestricted"]
    })
}

fn tall_connected_environment() -> EnvironmentViewData {
    let settings = LocalAgentSettings {
        provider_id: "local-acp".to_string(),
        enabled: true,
        display_name: Some("Agent".to_string()),
        executable: "/bin/agent".to_string(),
        arguments: vec![
            "--one".to_string(),
            "--two".to_string(),
            "--three".to_string(),
        ],
        environment_variables: vec![
            LocalAgentVariable {
                name: "VAR_ONE".to_string(),
                value: Some("v1".to_string()),
                sensitive: false,
                redacted: false,
            },
            LocalAgentVariable {
                name: "VAR_TWO".to_string(),
                value: Some("v2".to_string()),
                sensitive: false,
                redacted: false,
            },
            LocalAgentVariable {
                name: "VAR_THREE".to_string(),
                value: Some("v3".to_string()),
                sensitive: false,
                redacted: false,
            },
        ],
    };
    EnvironmentViewData::Live(Arc::new(EnvironmentParts {
        environment_profile: Arc::new(json!({
            "environment_identity": "env-1",
            "display_name": "Work"
        })),
        server_settings: Arc::new(json!({"display_name": "Work"})),
        keyboard_bindings: Arc::new(KeyboardBindings::default()),
        provider_records: Arc::new(json!([provider_record()])),
        local_agent_settings: Arc::new(vec![settings]),
        startup_report: Arc::new(None),
    }))
}

fn connect_local(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    let snapshot = ShellSnapshot {
        view: LocalConnectionView {
            state: ConnectionState::Connected,
            reason: None,
            identity: Some("env-1".to_string()),
            startup_notice: None,
            caches: Default::default(),
        },
        server_ready: true,
        readiness_seen: true,
    };
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_shell_event(ShellEvent::Snapshot(snapshot), Duration::ZERO, cx);
        view.apply_environment_data(tall_connected_environment(), cx);
        view.poll_at(Duration::ZERO, cx);
    });
    support::draw(visual);
}

fn open_settings(visual: &mut VisualTestContext) {
    click_selector(visual, SIDEBAR_SETTINGS_ID);
    assert!(support::bounds_of(visual, SCREEN_ID).is_some());
}

fn reopen_settings(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    with_main_view(visual, window, |view, window, cx| {
        view.open_settings(None, window, cx);
    });
    support::draw(visual);
    assert!(support::bounds_of(visual, SCREEN_ID).is_some());
}

fn click_selector(visual: &mut VisualTestContext, selector: &str) {
    let bounds = support::bounds_of(visual, selector)
        .unwrap_or_else(|| panic!("expected bounds for {selector}"));
    visual.simulate_click(bounds.center(), Modifiers::none());
    support::draw(visual);
}

fn type_in_search_box(visual: &mut VisualTestContext, query: &str) {
    click_selector(visual, search_texts::SEARCH_BOX_ID);
    visual.simulate_input(query);
    support::draw(visual);
}

fn resize_and_draw(visual: &mut VisualTestContext, width: i32, height: i32) {
    visual.simulate_resize(size(px(width as f32), px(height as f32)));
    visual.run_until_parked();
    support::draw(visual);
}

fn search_query(visual: &mut VisualTestContext, window: AnyWindowHandle) -> String {
    with_main_view(visual, window, |view, _window, cx| {
        view.settings_screen()
            .read_with(cx, |screen, _| screen.search_query().to_string())
    })
}

fn search_field_value(visual: &mut VisualTestContext, window: AnyWindowHandle) -> String {
    with_main_view(visual, window, |view, _window, cx| {
        view.settings_screen().read_with(cx, |screen, cx| {
            screen
                .search_field()
                .expect("search field")
                .read(cx)
                .value()
        })
    })
}

fn search_field_focused(visual: &mut VisualTestContext, window: AnyWindowHandle) -> bool {
    with_main_view(visual, window, |view, window, cx| {
        view.settings_screen().read_with(cx, |screen, cx| {
            screen
                .search_field()
                .is_some_and(|field| field.read(cx).focus_handle().is_focused(window))
        })
    })
}

fn trigger_focused(visual: &mut VisualTestContext, window: AnyWindowHandle) -> bool {
    with_main_view(visual, window, |view, window, cx| {
        view.settings_screen().read_with(cx, |screen, _| {
            screen.search_trigger_focus().is_focused(window)
        })
    })
}

fn count_a11y_nodes(tree_json: &str, role: &str, label: &str) -> usize {
    let root: Value = serde_json::from_str(tree_json).expect("valid a11y tree json");
    let Some(nodes) = root.get("nodes").and_then(Value::as_object) else {
        return 0;
    };
    nodes
        .values()
        .filter(|node| {
            node.pointer("/aria/role").and_then(Value::as_str) == Some(role)
                && node.pointer("/aria/label").and_then(Value::as_str) == Some(label)
        })
        .count()
}

fn is_focus_mark_border(color: Hsla, palette: Palette) -> bool {
    let mark = Hsla::from(rgb(palette.focus_mark));
    (color.h - mark.h).abs() < FOCUS_COLOR_EPSILON
        && (color.s - mark.s).abs() < FOCUS_COLOR_EPSILON
        && (color.l - mark.l).abs() < FOCUS_COLOR_EPSILON
        && color.a > FOCUS_MIN_ALPHA
}

fn has_focus_mark_quad(visual: &mut VisualTestContext, selector: &str, palette: Palette) -> bool {
    let bounds = support::bounds_of(visual, selector)
        .unwrap_or_else(|| panic!("expected bounds for {selector}"));
    visual.update(|window, _| {
        let scale = window.scale_factor();
        window.painted_quads().into_iter().any(|quad| {
            let dx = (quad.bounds.origin.x.0 - bounds.origin.x.as_f32() * scale).abs();
            let dy = (quad.bounds.origin.y.0 - bounds.origin.y.as_f32() * scale).abs();
            is_focus_mark_border(quad.border_color, palette)
                && dx <= FOCUS_POS_TOLERANCE
                && dy <= FOCUS_POS_TOLERANCE
        })
    })
}

fn focused_handle(visual: &mut VisualTestContext) -> Option<FocusHandle> {
    visual.update(|window, cx| window.focused(cx))
}

fn assert_below_header_in_screen(
    label: &str,
    row: Bounds<Pixels>,
    header: Bounds<Pixels>,
    screen: Bounds<Pixels>,
) {
    let row_top = row.origin.y.as_f32();
    let header_bottom = header.bottom().as_f32();
    let screen_bottom = screen.bottom().as_f32();
    assert!(
        row_top >= header_bottom - PLACE_TOLERANCE,
        "{label} above header: row={row:?} header={header:?} screen={screen:?}",
    );
    assert!(
        row_top < screen_bottom - PLACE_TOLERANCE,
        "{label} below screen: row={row:?} header={header:?} screen={screen:?}",
    );
}

fn assert_close_width(label: &str, actual: f32, expected: f32) {
    assert!(
        (actual - expected).abs() <= PLACE_TOLERANCE,
        "{label} width mismatch: actual={actual} expected={expected}",
    );
}

fn assert_result_selects_page(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    query: &str,
    row_id: &str,
    page_id: &str,
) {
    type_in_search_box(visual, query);
    let result_id = search_texts::result_element_id(row_id);
    assert!(support::bounds_of(visual, &result_id).is_some());
    let results_tree = support::a11y_tree(visual);
    assert_eq!(
        count_a11y_nodes(&results_tree, "List", search_texts::SEARCH_RESULTS_LABEL),
        1
    );
    click_selector(visual, &result_id);
    support::draw_requested_frames(visual, FRAME_DRAW_LIMIT);
    assert!(support::bounds_of(visual, page_id).is_some());
    assert_eq!(search_query(visual, window), query);
    assert!(support::bounds_of(visual, &result_id).is_some());
}

fn assert_no_match_and_escape(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    type_in_search_box(visual, QUERY_NO_MATCH);
    let empty_tree = support::a11y_tree(visual);
    assert_eq!(
        count_a11y_nodes(&empty_tree, "Status", search_texts::NO_MATCH_MESSAGE),
        1
    );
    assert!(empty_tree.contains(search_texts::NO_MATCH_MESSAGE));
    assert!(support::bounds_of(visual, search_texts::SEARCH_RESULTS_ID).is_none());

    support::press(visual, "escape");
    support::draw(visual);
    assert_eq!(search_query(visual, window), "");
    assert!(!support::a11y_tree(visual).contains(search_texts::NO_MATCH_MESSAGE));
    assert!(support::bounds_of(visual, SCREEN_ID).is_some());

    support::press(visual, "escape");
    support::draw(visual);
    assert!(support::bounds_of(visual, SCREEN_ID).is_none());
}

fn assert_pointer_selection_then_tab_mark(visual: &mut VisualTestContext) {
    support::press(visual, "escape");
    support::draw(visual);
    type_in_search_box(visual, QUERY_APPEARANCE);
    let look_result = search_texts::result_element_id(ROW_APPEARANCE_ID);
    click_selector(visual, &look_result);
    support::draw_requested_frames(visual, FRAME_DRAW_LIMIT);

    assert!(support::bounds_of(visual, PAGE_LOOK_ID).is_some());
    assert_eq!(
        visual.update(|window, app| window_focus_origin(window, app)),
        FocusOrigin::Pointer
    );
    assert!(!has_focus_mark_quad(
        visual,
        APPEARANCE_SYSTEM_ID,
        LIGHT_PALETTE
    ));

    support::press(visual, "tab");
    support::draw(visual);
    assert_eq!(
        visual.update(|window, app| window_focus_origin(window, app)),
        FocusOrigin::Keyboard
    );
    let next_handle = focused_handle(visual).expect("focused handle after tab");
    assert!(visual.update(|window, cx| focus_mark_visible(
        &next_handle,
        ControlKind::Button,
        window,
        cx
    )));
}

fn assert_page_list_stays_below_results(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    query: &str,
    row_id: &str,
) {
    let result_box = support::bounds_of(visual, &search_texts::result_element_id(row_id))
        .expect("result bounds");
    let providers_nav = support::bounds_of(visual, NAV_PROVIDERS_ID).expect("providers nav");
    assert!(
        providers_nav.origin.y >= result_box.bottom() - px(PLACE_TOLERANCE),
        "providers nav above result: nav={providers_nav:?} result={result_box:?}",
    );
    click_selector(visual, NAV_PROVIDERS_ID);
    assert!(support::bounds_of(visual, PAGE_PROVIDERS_ID).is_some());
    assert_eq!(search_query(visual, window), query);
}

#[gpui::test]
fn a2_b5_b6_e7_search_matches_page_name_setting_name_description_and_empty_message(
    cx: &mut TestAppContext,
) {
    let (_dir, window, mut visual) = open_app(cx, "match-modes", WIDE_WIDTH, WIDE_HEIGHT);
    connect_local(&mut visual, window);
    open_settings(&mut visual);
    let tree = support::a11y_tree(&mut visual);
    assert_eq!(
        count_a11y_nodes(&tree, "TextInput", search_texts::SEARCH_FIELD_LABEL),
        1
    );
    assert!(support::bounds_of(&mut visual, PLACEHOLDER_ID).is_some());

    assert_result_selects_page(
        &mut visual,
        window,
        QUERY_LOOK,
        ROW_APPEARANCE_ID,
        PAGE_LOOK_ID,
    );
    assert!(support::bounds_of(&mut visual, PLACEHOLDER_ID).is_none());
    assert_page_list_stays_below_results(&mut visual, window, QUERY_LOOK, ROW_APPEARANCE_ID);

    support::press(&mut visual, "escape");
    support::draw(&mut visual);
    assert_eq!(search_query(&mut visual, window), "");
    assert!(support::bounds_of(&mut visual, PLACEHOLDER_ID).is_some());

    assert_result_selects_page(
        &mut visual,
        window,
        QUERY_TIMELINE,
        ROW_CLOCK_ID,
        PAGE_BASIC_ID,
    );
    support::press(&mut visual, "escape");
    support::draw(&mut visual);

    assert_result_selects_page(
        &mut visual,
        window,
        QUERY_EXECUTABLE,
        ROW_EXECUTABLE_ID,
        PAGE_PROVIDERS_ID,
    );
    support::press(&mut visual, "escape");
    support::draw(&mut visual);

    assert_no_match_and_escape(&mut visual, window);
}

#[gpui::test]
fn b6_a2_jump_to_out_of_view_row_on_another_page_moves_row_below_head(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_app(cx, "scroll-jump", SHORT_WIDTH, SHORT_SCROLL_HEIGHT);
    connect_local(&mut visual, window);
    open_settings(&mut visual);
    assert!(support::bounds_of(&mut visual, PAGE_BASIC_ID).is_some());

    type_in_search_box(&mut visual, QUERY_VARIABLES);
    let result_id = search_texts::result_element_id(ROW_VARIABLES_ID);
    click_selector(&mut visual, &result_id);
    support::draw_requested_frames(&mut visual, FRAME_DRAW_LIMIT);

    assert!(support::bounds_of(&mut visual, PAGE_PROVIDERS_ID).is_some());
    let header = support::bounds_of(&mut visual, HEADER_ID).expect("header bounds");
    let screen = support::bounds_of(&mut visual, SCREEN_ID).expect("screen bounds");
    let row = support::bounds_of(&mut visual, ROW_VARIABLES_ID).expect("variables row bounds");
    assert_below_header_in_screen(ROW_VARIABLES_ID, row, header, screen);
    assert_eq!(search_query(&mut visual, window), QUERY_VARIABLES);
    assert!(support::bounds_of(&mut visual, &result_id).is_some());
}

#[gpui::test]
fn b6_focus_moves_to_selected_setting_stays_in_view_and_shows_key_mark(cx: &mut TestAppContext) {
    let (_dir, _window, mut visual) = open_app(cx, "focus-origin", SHORT_WIDTH, SHORT_FOCUS_HEIGHT);
    open_settings(&mut visual);
    type_in_search_box(&mut visual, QUERY_CLOCK);
    support::press(&mut visual, "enter");
    support::draw_requested_frames(&mut visual, FRAME_DRAW_LIMIT);

    assert_eq!(
        visual.update(|window, app| window_focus_origin(window, app)),
        FocusOrigin::Keyboard
    );
    let key_handle = focused_handle(&mut visual).expect("clock control focused");
    assert!(visual.update(|window, cx| focus_mark_visible(
        &key_handle,
        ControlKind::Button,
        window,
        cx
    )));
    assert!(has_focus_mark_quad(
        &mut visual,
        CLOCK_SYSTEM_ID,
        LIGHT_PALETTE
    ));
    let header = support::bounds_of(&mut visual, HEADER_ID).expect("header bounds");
    let screen = support::bounds_of(&mut visual, SCREEN_ID).expect("screen bounds");
    let clock = support::bounds_of(&mut visual, CLOCK_SYSTEM_ID).expect("clock control bounds");
    assert_below_header_in_screen(CLOCK_SYSTEM_ID, clock, header, screen);
    assert_pointer_selection_then_tab_mark(&mut visual);
}

#[gpui::test]
fn a67_b218_b6_narrow_767_and_wide_768_overlay_clear_escape_and_outside_press(
    cx: &mut TestAppContext,
) {
    let (_dir, window, mut visual) = open_app(cx, "narrow-wide", THRESHOLD_WIDE, THRESHOLD_HEIGHT);
    open_settings(&mut visual);
    assert!(support::bounds_of(&mut visual, search_texts::SEARCH_BOX_ID).is_some());
    assert!(support::bounds_of(&mut visual, search_texts::SEARCH_TRIGGER_ID).is_none());

    resize_and_draw(&mut visual, THRESHOLD_NARROW, THRESHOLD_HEIGHT);
    let nav = support::bounds_of(&mut visual, NAV_ID).expect("nav bounds");
    assert_close_width(NAV_ID, nav.size.width.as_f32(), SETTINGS_NAV_STRIP_WIDTH);
    assert!(support::bounds_of(&mut visual, search_texts::SEARCH_TRIGGER_ID).is_some());
    assert!(support::bounds_of(&mut visual, search_texts::SEARCH_OVERLAY_ID).is_none());

    click_selector(&mut visual, search_texts::SEARCH_TRIGGER_ID);
    assert!(support::bounds_of(&mut visual, search_texts::SEARCH_OVERLAY_ID).is_some());
    assert!(search_field_focused(&mut visual, window));
    assert!(support::bounds_of(&mut visual, PLACEHOLDER_ID).is_some());
    assert_narrow_escape_and_clear(&mut visual, window);
    assert_narrow_outside_press(&mut visual, window);
}

fn assert_narrow_escape_and_clear(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    support::press(visual, "escape");
    support::draw(visual);
    assert!(support::bounds_of(visual, search_texts::SEARCH_OVERLAY_ID).is_none());
    assert!(support::bounds_of(visual, SCREEN_ID).is_some());
    assert!(trigger_focused(visual, window));

    support::press(visual, "escape");
    support::draw(visual);
    assert!(support::bounds_of(visual, SCREEN_ID).is_none());

    reopen_settings(visual, window);
    click_selector(visual, search_texts::SEARCH_TRIGGER_ID);
    assert!(support::bounds_of(visual, PLACEHOLDER_ID).is_some());
    visual.simulate_input(QUERY_CLOCK);
    support::draw(visual);
    assert!(support::bounds_of(visual, PLACEHOLDER_ID).is_none());
    let result_id = search_texts::result_element_id(ROW_CLOCK_ID);
    click_selector(visual, &result_id);
    support::draw_requested_frames(visual, FRAME_DRAW_LIMIT);
    assert!(support::bounds_of(visual, search_texts::SEARCH_OVERLAY_ID).is_none());
    assert_eq!(search_query(visual, window), "");

    click_selector(visual, search_texts::SEARCH_TRIGGER_ID);
    assert_eq!(search_field_value(visual, window), "");
    visual.simulate_input(QUERY_LOOK_LOWER);
    support::draw(visual);
    support::press(visual, "escape");
    support::draw(visual);
    assert_eq!(search_query(visual, window), "");
    assert!(support::bounds_of(visual, search_texts::SEARCH_OVERLAY_ID).is_some());
    support::press(visual, "escape");
    support::draw(visual);
    assert!(support::bounds_of(visual, search_texts::SEARCH_OVERLAY_ID).is_none());
    assert!(trigger_focused(visual, window));
    assert!(support::bounds_of(visual, SCREEN_ID).is_some());
    support::press(visual, "escape");
    support::draw(visual);
    assert!(support::bounds_of(visual, SCREEN_ID).is_none());
}

fn assert_narrow_outside_press(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    reopen_settings(visual, window);
    click_selector(visual, search_texts::SEARCH_TRIGGER_ID);
    let overlay =
        support::bounds_of(visual, search_texts::SEARCH_OVERLAY_ID).expect("overlay bounds");
    let outside = point(
        overlay.right() + px(OUTSIDE_OVERLAY_OFFSET),
        overlay.center().y,
    );
    visual.simulate_mouse_down(outside, MouseButton::Left, Modifiers::none());
    visual.simulate_mouse_up(outside, MouseButton::Left, Modifiers::none());
    support::draw(visual);
    assert!(support::bounds_of(visual, search_texts::SEARCH_OVERLAY_ID).is_none());
    assert!(support::bounds_of(visual, SCREEN_ID).is_some());
    assert!(trigger_focused(visual, window));
}

#[gpui::test]
fn b215_escape_respects_open_dialog_and_held_repeat(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_app(cx, "escape-dialog", WIDE_WIDTH, WIDE_HEIGHT);
    visual.update(|_, app| {
        app.set_global(DevicePreferences::defaults().with_appearance_mode(AppearanceMode::Dark));
    });
    open_settings(&mut visual);
    assert_result_selects_page(
        &mut visual,
        window,
        QUERY_CLOCK,
        ROW_CLOCK_ID,
        PAGE_BASIC_ID,
    );
    click_selector(&mut visual, RESTORE_BUTTON_ID);
    assert!(support::bounds_of(&mut visual, DIALOG_CONFIRM_ID).is_some());

    support::key_down(&mut visual, "escape", true);
    support::draw(&mut visual);
    support::key_up(&mut visual, "escape");
    assert!(support::bounds_of(&mut visual, DIALOG_CONFIRM_ID).is_some());

    support::press(&mut visual, "escape");
    support::draw(&mut visual);
    assert!(support::bounds_of(&mut visual, DIALOG_CONFIRM_ID).is_none());
    assert_eq!(search_query(&mut visual, window), QUERY_CLOCK);
    assert!(support::bounds_of(&mut visual, SCREEN_ID).is_some());

    support::key_down(&mut visual, "escape", true);
    support::draw(&mut visual);
    support::key_up(&mut visual, "escape");
    assert_eq!(search_query(&mut visual, window), QUERY_CLOCK);
    assert!(support::bounds_of(&mut visual, SCREEN_ID).is_some());

    support::press(&mut visual, "escape");
    support::draw(&mut visual);
    assert_eq!(search_query(&mut visual, window), "");
    assert!(support::bounds_of(&mut visual, SCREEN_ID).is_some());

    support::press(&mut visual, "escape");
    support::draw(&mut visual);
    assert!(support::bounds_of(&mut visual, SCREEN_ID).is_none());
}

#[gpui::test]
fn width_change_preserves_search_text_with_no_duplicate(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) =
        open_app(cx, "resize-keep-query", RESIZE_WIDE_WIDTH, RESIZE_HEIGHT);
    open_settings(&mut visual);
    type_in_search_box(&mut visual, QUERY_CLOCK);
    let wide_before = support::a11y_tree(&mut visual);
    assert_eq!(
        count_a11y_nodes(&wide_before, "TextInput", search_texts::SEARCH_FIELD_LABEL),
        1
    );

    resize_and_draw(&mut visual, RESIZE_NARROW_WIDTH, RESIZE_HEIGHT);
    assert_eq!(search_query(&mut visual, window), QUERY_CLOCK);
    assert!(support::bounds_of(&mut visual, search_texts::SEARCH_OVERLAY_ID).is_some());
    let narrow_tree = support::a11y_tree(&mut visual);
    assert_eq!(
        count_a11y_nodes(&narrow_tree, "TextInput", search_texts::SEARCH_FIELD_LABEL),
        1
    );

    resize_and_draw(&mut visual, RESIZE_WIDE_WIDTH, RESIZE_HEIGHT);
    assert_eq!(search_query(&mut visual, window), QUERY_CLOCK);
    assert!(support::bounds_of(&mut visual, search_texts::SEARCH_OVERLAY_ID).is_none());
    assert!(support::bounds_of(&mut visual, search_texts::SEARCH_RESULTS_ID).is_some());
    let wide_after = support::a11y_tree(&mut visual);
    assert_eq!(
        count_a11y_nodes(&wide_after, "TextInput", search_texts::SEARCH_FIELD_LABEL),
        1
    );
}
