//! Integration tests for the client frame, top bar layout and welcome gate drag.
//! Covers Group B rows 11, 16 and 52 of task 477.

mod support;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, AppContext, Background, Bounds, Context, Decorations, Hsla, Modifiers,
    MouseButton, Pixels, Quad, TestAppContext, TextRun, Tiling, VisualTestContext, Window,
    WindowDecorations, point, px, rgb, size,
};
use raktar_app::catalog_data::{CatalogData, ProjectRow, ThreadRow};
use raktar_app::environment_bindings::KeyboardBindings;
use raktar_app::environment_data::EnvironmentViewData;
use raktar_app::environment_parts::{EnvironmentParts, LocalAgentSettings};
use raktar_app::letter_tile::letter_tile;
use raktar_app::main_window::{AppRuntime, MainWindow, open_main_window};
use raktar_app::route_view::{Route, ThreadData};
use raktar_app::shell_runner::{ShellEvent, ShellHandle};
use raktar_app::storage::FileStateStore;
use raktar_app::texts;
use raktar_app::theme::{
    LETTER_TILE_SIZE, TOP_BAR_GAP, TOP_BAR_HEIGHT, TOP_BAR_TEXT_SIZE, WINDOW_DEFAULT_HEIGHT,
    WINDOW_DEFAULT_WIDTH, WINDOW_MIN_HEIGHT, WINDOW_MIN_WIDTH, letter_tile_color,
};
use raktar_app::top_bar::{
    TOP_BAR_FREE_DRAG_ID, TOP_BAR_FREE_DRAG_MIN_WIDTH, TOP_BAR_PROJECT_DRAG_ID,
    TOP_BAR_THREAD_TITLE_ID,
};
use raktar_app::welcome_gate_view::{
    WELCOME_GATE_ID, WELCOME_OPEN_PROVIDERS_ID, WELCOME_START_PRIMARY_ID,
};
use raktar_app::window_frame::{
    WINDOW_FRAME_OVERLAY_ID, main_window_options, set_window_system_override,
};
use raktar_app::window_frame_rule::WindowSystem;
use raktar_app::window_placement::{Placement, PlacementTracker, initial_placement};
use raktar_client::{CatalogPhase, ThreadPhase};
use serde_json::{Value, json};
use support::real_server::TempHome;

const TOP_BAR_DRAG_ID: &str = "top-bar-drag";
const PROJECT_NAME_ID: &str = "top-bar-project-name";
const MAIN_ROOT_ID: &str = "main-window-root";
const MINIMIZE_BUTTON_ID: &str = "window-minimize";
const MAXIMIZE_BUTTON_ID: &str = "window-maximize";
const CLOSE_BUTTON_ID: &str = "window-close";
const LABEL_ROLE: &str = "Label";

const TEST_ENV_ID: &str = "env-top-bar";
const PROJECT_ID: &str = "p1";
const THREAD_ID: &str = "t1";
const PROJECT_TITLE: &str = "Harbor";
const THREAD_TITLE: &str = "Release checklist";
const LONG_THREAD_TITLE_REPEAT: usize = 8;
const LONG_THREAD_TITLE_CHUNK: &str = "Long release checklist ";
const PIXEL_TOLERANCE: f32 = 1.0;
const ZERO_PX: f32 = 0.0;
const ZERO_TIME: Duration = Duration::ZERO;
const DRAW_PASSES: usize = 3;
const DRAG_DELTA_X: f32 = 12.0;
const TWO_GAPS: f32 = 2.0 * TOP_BAR_GAP;
const INITIAL_REVISION: u64 = 1;
const UPDATED_REVISION: u64 = 2;

fn with_main_view<R>(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    change: impl FnOnce(&mut MainWindow, &mut Window, &mut Context<MainWindow>) -> R,
) -> R {
    visual
        .update_window(window, |root, window, cx| {
            let view = root
                .downcast::<MainWindow>()
                .map_err(|_| ())
                .expect("main window view");
            view.update(cx, |view, cx| change(view, window, cx))
        })
        .expect("update main window")
}

fn draw_settled(visual: &mut VisualTestContext) {
    for _ in 0..DRAW_PASSES {
        support::draw(visual);
    }
}

fn open_window_for_system(
    cx: &mut TestAppContext,
    name: &str,
    system: WindowSystem,
) -> (TempHome, AnyWindowHandle, VisualTestContext) {
    let dir = TempHome::new(name);
    let store = FileStateStore::new(dir.path());
    cx.update(|app| {
        set_window_system_override(app, Some(system));
        let placement = PlacementTracker::new(initial_placement(None, None, None, &[]));
        app.set_global(AppRuntime::new(
            None::<ShellHandle>,
            placement,
            Some(store),
            Instant::now(),
        ));
        open_main_window(app);
    });
    cx.run_until_parked();
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    support::draw(&mut visual);
    (dir, window, visual)
}

fn warning_environment_data() -> EnvironmentViewData {
    let agent = LocalAgentSettings {
        provider_id: "local-acp".to_string(),
        enabled: true,
        display_name: Some("Agent".to_string()),
        executable: String::new(),
        arguments: Vec::new(),
        environment_variables: Vec::new(),
    };
    let parts = EnvironmentParts {
        environment_profile: Arc::new(json!({
            "environment_identity": TEST_ENV_ID,
            "display_name": "Workstation",
            "platform": {"os": "windows", "architecture": "x86_64"},
            "server_version": "0.1.0",
            "protocol_version": 1
        })),
        server_settings: Arc::new(json!({"display_name": "Workstation"})),
        keyboard_bindings: Arc::new(KeyboardBindings {
            effective: Vec::new(),
            problems: Vec::new(),
        }),
        provider_records: Arc::new(json!([{
            "provider_id": "local-acp",
            "status": "warning",
            "found": true,
            "version": "1.0.0",
            "sign_in_status": "unauthenticated",
            "message": "Sign in to continue",
            "checked_at": "2027-01-01T00:00:00Z",
            "models": [{"id": "default", "name": "Default", "default_flag": true}]
        }])),
        local_agent_settings: Arc::new(vec![agent]),
        startup_report: Arc::new(Some(json!({
            "start_folder": "/work",
            "start_folder_name": "work"
        }))),
    };
    EnvironmentViewData::Live(Arc::new(parts))
}

fn catalog_with_thread(project_title: &str, thread_title: &str) -> CatalogData {
    CatalogData {
        phase: CatalogPhase::Live,
        projects: vec![ProjectRow {
            project_id: PROJECT_ID.to_string(),
            title: project_title.to_string(),
            workspace_root: String::new(),
            updated_at: None,
        }]
        .into(),
        threads: vec![ThreadRow::plain(THREAD_ID, PROJECT_ID, thread_title)].into(),
    }
}

fn thread_data_with_title(revision: u64, title: &str) -> ThreadData {
    let projection = json!({
        "thread": {"thread_id": THREAD_ID, "title": title, "status": "idle"},
        "runs": [],
        "pending_requests": [],
        "items": []
    });
    ThreadData {
        environment_id: Some(TEST_ENV_ID.to_string()),
        thread_id: THREAD_ID.to_string(),
        revision,
        phase: ThreadPhase::Live,
        has_projection: true,
        failure: None,
        absent: false,
        title: Some(title.to_string()),
        note: None,
        projection: Some(Arc::new(projection)),
        item_overrides: None,
    }
}

fn open_project_thread(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    project_title: &str,
    thread_title: &str,
) {
    let catalog = catalog_with_thread(project_title, thread_title);
    let data = thread_data_with_title(INITIAL_REVISION, thread_title);
    with_main_view(visual, window, |view, window, cx| {
        view.apply_shell_event(support::connected_snapshot(TEST_ENV_ID), ZERO_TIME, cx);
        view.poll_at(ZERO_TIME, cx);
        view.apply_catalog_data(catalog, cx);
        view.welcome_start_without_agent(cx);
        view.open_route(
            Route::Thread {
                environment_id: TEST_ENV_ID.to_string(),
                thread_id: THREAD_ID.to_string(),
            },
            window,
            cx,
        );
        view.apply_thread_data(Some(data), cx);
    });
    draw_settled(visual);
}

fn assert_close(label: &str, actual: f32, expected: f32) {
    assert!(
        (actual - expected).abs() <= PIXEL_TOLERANCE,
        "{label}: actual={actual}, expected={expected}, tolerance={PIXEL_TOLERANCE}"
    );
}

fn has_tile_quad_in_bar(
    visual: &mut VisualTestContext,
    bar: Bounds<Pixels>,
    expected_bg: Background,
) -> bool {
    let (quads, scale_factor) = visual.update(|window, _| {
        let scale = window.scale_factor();
        (window.painted_quads(), scale)
    });
    quads
        .iter()
        .any(|quad| quad_matches_tile(quad, scale_factor, bar, expected_bg))
}

fn quad_matches_tile(
    quad: &Quad,
    scale_factor: f32,
    bar: Bounds<Pixels>,
    expected_bg: Background,
) -> bool {
    let left = quad.bounds.origin.x.as_f32() / scale_factor;
    let top = quad.bounds.origin.y.as_f32() / scale_factor;
    let width = quad.bounds.size.width.as_f32() / scale_factor;
    let height = quad.bounds.size.height.as_f32() / scale_factor;
    let inside_x = left >= bar.left().as_f32() - PIXEL_TOLERANCE
        && left + width <= bar.right().as_f32() + PIXEL_TOLERANCE;
    let inside_y = top >= -PIXEL_TOLERANCE && top + height <= TOP_BAR_HEIGHT + PIXEL_TOLERANCE;
    let right_size = (width - LETTER_TILE_SIZE).abs() <= PIXEL_TOLERANCE
        && (height - LETTER_TILE_SIZE).abs() <= PIXEL_TOLERANCE;
    let rounded = quad.corner_radii.top_left.as_f32() > ZERO_PX;
    inside_x && inside_y && right_size && rounded && quad.background == expected_bg
}

fn has_label_value(tree_json: &str, expected: &str) -> bool {
    let parsed: Value = serde_json::from_str(tree_json).expect("valid a11y tree json");
    parsed
        .get("nodes")
        .and_then(Value::as_object)
        .into_iter()
        .flat_map(serde_json::Map::values)
        .any(|node| {
            node.pointer("/aria/role").and_then(Value::as_str) == Some(LABEL_ROLE)
                && node.pointer("/aria/value").and_then(Value::as_str) == Some(expected)
        })
}

fn drag_horizontal(visual: &mut VisualTestContext, start: gpui::Point<Pixels>) {
    let end = point(start.x + px(DRAG_DELTA_X), start.y);
    visual.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    visual.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::none());
    visual.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
    support::draw(visual);
}

fn pick_visible_gate_button(visual: &mut VisualTestContext) -> Bounds<Pixels> {
    let viewport = visual.update(|window, _| window.viewport_size());
    for selector in [WELCOME_START_PRIMARY_ID, WELCOME_OPEN_PROVIDERS_ID] {
        if let Some(bounds) = visual.debug_bounds(selector)
            && bounds.origin.y >= px(ZERO_PX)
            && bounds.bottom() <= viewport.height
        {
            return bounds;
        }
    }
    panic!("expected at least one welcome gate button inside viewport {viewport:?}");
}

fn assert_client_frame_options() {
    let placement = Placement {
        x: 0,
        y: 0,
        width: WINDOW_DEFAULT_WIDTH,
        height: WINDOW_DEFAULT_HEIGHT,
        maximized: false,
    };
    let options = main_window_options(placement, texts::APP_DISPLAY_NAME.to_string(), false);
    assert_eq!(options.window_decorations, Some(WindowDecorations::Client));
    assert!(
        options
            .titlebar
            .as_ref()
            .is_some_and(|titlebar| titlebar.appears_transparent)
    );
}

fn close_all_windows(cx: &mut TestAppContext) {
    for window in cx.windows() {
        let mut visual = VisualTestContext::from_window(window, cx);
        assert!(visual.simulate_close(), "window should allow close");
        visual.update(|window, _| window.remove_window());
        visual.run_until_parked();
        drop(visual);
    }
}

fn assert_window_buttons_visible(visual: &mut VisualTestContext, expected: bool) {
    for id in [MINIMIZE_BUTTON_ID, MAXIMIZE_BUTTON_ID, CLOSE_BUTTON_ID] {
        assert_eq!(visual.debug_bounds(id).is_some(), expected, "button {id}");
    }
}

fn assert_x11_decoration_toggle(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) =
        open_window_for_system(cx, "client-frame-x11", WindowSystem::X11);
    assert!(matches!(
        visual.update(|window, _| window.window_decorations()),
        Decorations::Server
    ));
    assert_window_buttons_visible(&mut visual, false);
    assert!(visual.debug_bounds(WINDOW_FRAME_OVERLAY_ID).is_none());

    visual.simulate_window_decorations_change(
        window,
        Decorations::Client {
            tiling: Tiling::default(),
        },
    );
    support::draw(&mut visual);
    assert!(matches!(
        visual.update(|window, _| window.window_decorations()),
        Decorations::Client { .. }
    ));
    assert_window_buttons_visible(&mut visual, true);
    assert!(visual.debug_bounds(WINDOW_FRAME_OVERLAY_ID).is_some());

    visual.simulate_window_decorations_change(window, Decorations::Server);
    support::draw(&mut visual);
    assert!(matches!(
        visual.update(|window, _| window.window_decorations()),
        Decorations::Server
    ));
    assert_window_buttons_visible(&mut visual, false);
    assert!(visual.debug_bounds(WINDOW_FRAME_OVERLAY_ID).is_none());
}

fn shaped_separator_width(visual: &mut VisualTestContext) -> f32 {
    visual.update(|window, _| {
        let runs = [TextRun {
            len: texts::TOP_BAR_SEPARATOR.len(),
            font: window.text_style().font(),
            color: Hsla::from(rgb(0)),
            background_color: None,
            underline: None,
            strikethrough: None,
        }];
        let layout = window.text_system().layout_line(
            texts::TOP_BAR_SEPARATOR,
            px(TOP_BAR_TEXT_SIZE),
            &runs,
            None,
        );
        layout.width.as_f32()
    })
}

fn assert_windows_top_bar_frame(visual: &mut VisualTestContext) {
    let viewport = visual.update(|window, _| window.viewport_size());
    let root = visual.debug_bounds(MAIN_ROOT_ID).expect("main root bounds");
    let top_bar = visual
        .debug_bounds(TOP_BAR_DRAG_ID)
        .expect("top bar bounds");
    let minimize = visual
        .debug_bounds(MINIMIZE_BUTTON_ID)
        .expect("minimize bounds");
    let maximize = visual
        .debug_bounds(MAXIMIZE_BUTTON_ID)
        .expect("maximize bounds");
    let close = visual.debug_bounds(CLOSE_BUTTON_ID).expect("close bounds");
    assert_close("root origin x", root.origin.x.as_f32(), ZERO_PX);
    assert_close("root origin y", root.origin.y.as_f32(), ZERO_PX);
    assert_close(
        "root width",
        root.size.width.as_f32(),
        viewport.width.as_f32(),
    );
    assert_close(
        "root height",
        root.size.height.as_f32(),
        viewport.height.as_f32(),
    );
    assert_close("top bar top", top_bar.origin.y.as_f32(), ZERO_PX);
    assert_close(
        "top bar height",
        top_bar.size.height.as_f32(),
        TOP_BAR_HEIGHT,
    );
    assert!(top_bar.right().as_f32() <= minimize.left().as_f32() + PIXEL_TOLERANCE);
    assert!(minimize.right().as_f32() <= maximize.left().as_f32() + PIXEL_TOLERANCE);
    assert!(maximize.right().as_f32() <= close.left().as_f32() + PIXEL_TOLERANCE);
    assert_close(
        "close button right edge",
        close.right().as_f32(),
        root.right().as_f32(),
    );
    for button in [minimize, maximize, close] {
        assert!(button.origin.y.as_f32() >= -PIXEL_TOLERANCE);
        assert!(button.bottom().as_f32() <= TOP_BAR_HEIGHT + PIXEL_TOLERANCE);
    }
}

// Row 11 (08 A5, B9): client frame and app top bar replace the native titlebar.
// Note: GPUI TestWindow::new defaults decorations to Server regardless of WindowOptions.
#[gpui::test]
fn spec08_a5_b9_window_uses_client_frame_and_app_top_bar_replaces_titlebar(
    cx: &mut TestAppContext,
) {
    assert_client_frame_options();
    let (_dir, _window, mut visual) =
        open_window_for_system(cx, "client-frame", WindowSystem::Windows);
    assert_windows_top_bar_frame(&mut visual);
    drop(visual);
    close_all_windows(cx);
    assert_x11_decoration_toggle(cx);
}

// Row 16 (08 A11, B20): top bar draws letter tile, project name, separator and thread title.
#[test]
fn spec08_a11_b20_top_bar_shows_project_tile_slash_and_thread_title() {
    let (recorder, mut cx) = support::recording_text_system::test_context("spec08_a11_b20");
    let (_dir, window, mut visual) =
        open_window_for_system(&mut cx, "project-thread-title", WindowSystem::Windows);
    recorder.clear();
    open_project_thread(&mut visual, window, PROJECT_TITLE, THREAD_TITLE);
    assert!(recorder.has_line(texts::TOP_BAR_SEPARATOR));
    assert!(recorder.has_line(PROJECT_TITLE));
    assert!(recorder.has_line(THREAD_TITLE));
    assert_top_bar_project_and_thread(&mut visual);
    assert_narrow_top_bar_overflow(&mut visual, window);
    drop(visual);
    cx.update(|app| app.shutdown());
}

fn assert_top_bar_project_and_thread(visual: &mut VisualTestContext) {
    let tile_info = letter_tile(PROJECT_TITLE);
    let tile_selector = format!("top-bar-letter-tile-{}", tile_info.signs);
    let expected_bg = Background::from(rgb(letter_tile_color(tile_info.color_index)));
    let bar = visual
        .debug_bounds(TOP_BAR_DRAG_ID)
        .expect("top bar bounds");
    let project_drag = visual
        .debug_bounds(TOP_BAR_PROJECT_DRAG_ID)
        .expect("project drag bounds");
    let tile = support::bounds_of(visual, &tile_selector).expect("letter tile bounds");
    let project = visual
        .debug_bounds(PROJECT_NAME_ID)
        .expect("project name bounds");
    let thread = visual
        .debug_bounds(TOP_BAR_THREAD_TITLE_ID)
        .expect("thread title bounds");

    assert!(tile.size.width.as_f32() > ZERO_PX && tile.size.height.as_f32() > ZERO_PX);
    assert!(has_tile_quad_in_bar(visual, bar, expected_bg));
    assert!(tile.right().as_f32() <= project.origin.x.as_f32() + PIXEL_TOLERANCE);
    assert!(project.right().as_f32() < thread.origin.x.as_f32());
    // Separator text sits inside project_drag with one gap on each side.
    let separator_width = project_drag.right().as_f32() - project.right().as_f32() - TWO_GAPS;
    let shaped_width = shaped_separator_width(visual);
    assert!(separator_width > ZERO_PX);
    assert_close("top bar separator width", separator_width, shaped_width);
    assert!(project_drag.right().as_f32() <= thread.origin.x.as_f32() + PIXEL_TOLERANCE);

    let tree = support::a11y_tree(visual);
    assert!(has_label_value(&tree, PROJECT_TITLE));
    assert!(has_label_value(&tree, THREAD_TITLE));
    let expected_window_title = format!(
        "{PROJECT_TITLE} {} {THREAD_TITLE}",
        texts::TOP_BAR_SEPARATOR
    );
    assert_eq!(
        visual.window_title().as_deref(),
        Some(expected_window_title.as_str())
    );
}

fn assert_narrow_top_bar_overflow(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    let long_title = LONG_THREAD_TITLE_CHUNK.repeat(LONG_THREAD_TITLE_REPEAT);
    visual.simulate_resize(size(
        px(WINDOW_MIN_WIDTH as f32),
        px(WINDOW_MIN_HEIGHT as f32),
    ));
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_catalog_data(catalog_with_thread(PROJECT_TITLE, &long_title), cx);
        view.apply_thread_data(
            Some(thread_data_with_title(UPDATED_REVISION, &long_title)),
            cx,
        );
    });
    draw_settled(visual);

    let narrow_bar = visual
        .debug_bounds(TOP_BAR_DRAG_ID)
        .expect("narrow top bar");
    let narrow_thread = visual
        .debug_bounds(TOP_BAR_THREAD_TITLE_ID)
        .expect("narrow thread title");
    let free_drag = visual
        .debug_bounds(TOP_BAR_FREE_DRAG_ID)
        .expect("narrow free drag");
    assert!(narrow_thread.right().as_f32() <= narrow_bar.right().as_f32() + PIXEL_TOLERANCE);
    assert!(free_drag.size.width.as_f32() >= TOP_BAR_FREE_DRAG_MIN_WIDTH - PIXEL_TOLERANCE);
}

// Row 52 (07 A22, B52): free top bar drag moves window while welcome gate shows.
#[gpui::test]
fn spec07_a22_b52_welcome_gate_top_bar_drag_moves_window(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) =
        open_window_for_system(cx, "welcome-gate-drag", WindowSystem::X11);
    let move_count = Rc::new(Cell::new(0_usize));
    let count_ref = Rc::clone(&move_count);
    let empty_catalog = CatalogData {
        phase: CatalogPhase::Live,
        projects: Vec::new().into(),
        threads: Vec::new().into(),
    };
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.set_window_move_hook(move |_| count_ref.set(count_ref.get() + 1));
        view.apply_shell_event(support::connected_snapshot(TEST_ENV_ID), ZERO_TIME, cx);
        view.apply_catalog_data(empty_catalog, cx);
        view.apply_shell_event(
            ShellEvent::Environment(warning_environment_data()),
            ZERO_TIME,
            cx,
        );
        view.poll_at(ZERO_TIME, cx);
    });
    draw_settled(&mut visual);

    assert!(visual.debug_bounds(WELCOME_GATE_ID).is_some());
    let default_free = visual
        .debug_bounds(TOP_BAR_FREE_DRAG_ID)
        .expect("default free drag");
    drag_horizontal(&mut visual, default_free.center());
    assert_eq!(move_count.get(), 1);
    let default_button = pick_visible_gate_button(&mut visual);
    drag_horizontal(&mut visual, default_button.center());
    assert_eq!(move_count.get(), 1);

    visual.simulate_resize(size(
        px(WINDOW_MIN_WIDTH as f32),
        px(WINDOW_MIN_HEIGHT as f32),
    ));
    draw_settled(&mut visual);
    assert!(visual.debug_bounds(WELCOME_GATE_ID).is_some());
    let min_free = visual
        .debug_bounds(TOP_BAR_FREE_DRAG_ID)
        .expect("minimum size free drag");
    drag_horizontal(&mut visual, min_free.center());
    assert_eq!(move_count.get(), 2);
    let min_button = pick_visible_gate_button(&mut visual);
    drag_horizontal(&mut visual, min_button.center());
    assert_eq!(move_count.get(), 2);
}
