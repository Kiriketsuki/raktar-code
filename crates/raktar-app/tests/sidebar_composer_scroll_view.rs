//! GPUI window tests for sidebar and composer scroll bars.
//! Covers spec 08 B66, B67, B60, B70 and A35.

mod support;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, Bounds, Context, Entity, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent,
    Pixels, Point, TestAppContext, VisualTestContext, point, px,
};
use jiff::Timestamp;
use raktar_app::catalog_data::{CatalogData, ProjectRow, ThreadData, ThreadRow};
use raktar_app::control_look::install_focus_origin;
use raktar_app::local_connection::LocalConnectionView;
use raktar_app::main_window::{AppRuntime, MainWindow, open_main_window};
use raktar_app::preferences::DevicePreferences;
use raktar_app::route_view::Route;
use raktar_app::shell_runner::{ShellEvent, ShellHandle, ShellSnapshot};
use raktar_app::sidebar_discard_host::thread_discard_id;
use raktar_app::sidebar_scroll::SIDEBAR_SCROLL_BAR_ID;
use raktar_app::storage::FileStateStore;
use raktar_app::text_field::{COMPOSER_SCROLL_BAR_ID, TextFieldView};
use raktar_app::theme::{
    SCROLL_BAR_HIT_WIDTH, SCROLL_BAR_WIDTH, SCROLL_THUMB_MIN_HEIGHT, TEXT_FIELD_MAX_HEIGHT, Theme,
};
use raktar_app::thread_list_view::thread_row_id;
use raktar_app::thread_rename_host::RenameThreadCall;
use raktar_app::thread_rename_model::RenameTarget;
use raktar_app::window_placement::{Placement, PlacementTracker};
use raktar_client::{CatalogPhase, ConnectionState, RenameThreadInput, ThreadPhase};
use serde_json::Value;
use support::composer::{TempDir, with_main_view as with_main};

const ENVIRONMENT_ID: &str = "env-1";
const PROJECT_ID: &str = "p1";
const PROJECT_TITLE: &str = "Harbor Notes";
const FIRST_THREAD_ID: &str = "t-00";
const EDITED_TITLE: &str = "Edited Title";
const SIDEBAR_THUMB_ID: &str = "scroll-bar-sidebar-thumb";
const SIDEBAR_HIT_ID: &str = "scroll-bar-sidebar-hit";
const COMPOSER_THUMB_ID: &str = "scroll-bar-composer-thumb";
const WINDOW_WIDTH: i32 = 1100;
const WINDOW_HEIGHT: i32 = 700;
const SHORT_THREAD_COUNT: usize = 2;
const LONG_THREAD_COUNT: usize = 40;
const SETTLE_LIMIT: usize = 8;
const MAX_TAB_STEPS: usize = 60;
const PIXEL_TOLERANCE: f32 = 1.0;
const DRAG_EDGE_INSET: f32 = 2.0;
const TRACK_TOP_INSET: f32 = 8.0;
const MENU_CLEAR_BAR_INSET: f32 = 24.0;
const OUTSIDE_WINDOW_X: f32 = 2000.0;
const OUTSIDE_WINDOW_Y: f32 = 2000.0;
const THREAD_TIME_STEP_MS: i64 = 1_000;
const PROJECT_TIME_OFFSET_MS: i64 = -10_000;
const WRAP_WORD_COUNT: usize = 36;
const EXTRA_COMPOSER_LINES: usize = 20;
const FIRST_EXTRA_LINE: usize = 2;
const MIN_WRAPPED_ROWS: usize = 2;
const MIN_BOTTOM_LINE: usize = 12;
const SCROLL_BAR_ROLE_JSON: &str = "\"role\": \"ScrollBar\"";
const ZERO: Duration = Duration::ZERO;

#[derive(Default)]
struct RecordingRenameCall {
    calls: Mutex<Vec<(String, RenameThreadInput)>>,
}

impl RenameThreadCall for RecordingRenameCall {
    fn start_rename_thread(&self, command_id: String, input: RenameThreadInput) {
        self.calls
            .lock()
            .expect("rename calls")
            .push((command_id, input));
    }
}

struct Fixture {
    _dir: TempDir,
    window: AnyWindowHandle,
    visual: VisualTestContext,
    _rename_call: Arc<RecordingRenameCall>,
}

fn settle(visual: &mut VisualTestContext) {
    support::draw(visual);
    for _ in 0..SETTLE_LIMIT {
        visual.run_until_parked();
        let next = visual.update(|window, cx| window.simulate_next_frame(cx));
        if next == 0 {
            break;
        }
        support::draw(visual);
    }
    visual.run_until_parked();
}

fn ts(offset_ms: i64) -> Timestamp {
    let now = Timestamp::now().as_millisecond();
    Timestamp::from_millisecond(now + offset_ms).expect("timestamp")
}

fn thread_rows(count: usize) -> Vec<ThreadRow> {
    (0..count)
        .map(|i| ThreadRow {
            thread_id: format!("t-{i:02}"),
            project_id: PROJECT_ID.to_string(),
            title: format!("Thread {i:02}"),
            created_at: Some(ts(-(i as i64) * THREAD_TIME_STEP_MS)),
            updated_at: Some(ts(-(i as i64) * THREAD_TIME_STEP_MS)),
            ..ThreadRow::default()
        })
        .collect()
}

fn live_catalog(rows: Vec<ThreadRow>) -> CatalogData {
    CatalogData {
        phase: CatalogPhase::Live,
        projects: vec![ProjectRow {
            project_id: PROJECT_ID.to_string(),
            title: PROJECT_TITLE.to_string(),
            workspace_root: String::new(),
            updated_at: Some(ts(PROJECT_TIME_OFFSET_MS)),
        }]
        .into(),
        threads: rows.into(),
    }
}

fn thread_data(id: &str, title: &str) -> ThreadData {
    ThreadData {
        environment_id: Some(ENVIRONMENT_ID.to_string()),
        thread_id: id.to_string(),
        revision: 1,
        phase: ThreadPhase::Live,
        has_projection: true,
        failure: None,
        absent: false,
        title: Some(title.to_string()),
        note: None,
        projection: None,
        item_overrides: None,
    }
}

fn set_connected(view: &mut MainWindow, cx: &mut Context<MainWindow>) {
    let snapshot = ShellSnapshot {
        view: LocalConnectionView {
            state: ConnectionState::Connected,
            identity: Some(ENVIRONMENT_ID.to_string()),
            ..LocalConnectionView::initial()
        },
        server_ready: true,
        readiness_seen: true,
    };
    view.apply_shell_event(ShellEvent::Snapshot(snapshot), ZERO, cx);
}

fn open_fixture(cx: &mut TestAppContext, name: &str, rows: Vec<ThreadRow>) -> Fixture {
    let dir = TempDir::new(name);
    let placement = Placement {
        x: 0,
        y: 0,
        width: WINDOW_WIDTH,
        height: WINDOW_HEIGHT,
        maximized: false,
    };
    cx.update(|app| {
        app.set_global(DevicePreferences::defaults());
        app.set_global(Theme::light());
        install_focus_origin(app);
        let store = Some(FileStateStore::new(dir.path()));
        let runtime = AppRuntime::new(
            None::<ShellHandle>,
            PlacementTracker::new(placement),
            store,
            Instant::now(),
        );
        app.set_global(runtime);
        open_main_window(app);
    });
    cx.run_until_parked();
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    support::activate(&mut visual);
    let rename_call = Arc::new(RecordingRenameCall::default());
    with_main(&mut visual, window, |view, _, cx| {
        set_connected(view, cx);
        view.welcome_start_without_agent(cx);
        view.set_rename_call(rename_call.clone());
        view.apply_catalog_data(live_catalog(rows), cx);
        view.poll_at(ZERO, cx);
    });
    settle(&mut visual);
    Fixture {
        _dir: dir,
        window,
        visual,
        _rename_call: rename_call,
    }
}

fn assert_close(label: &str, actual: f32, expected: f32) {
    assert!(
        (actual - expected).abs() <= PIXEL_TOLERANCE,
        "{label}: actual={actual}, expected={expected}, tolerance={PIXEL_TOLERANCE}"
    );
}

fn assert_bar_widths(bar: Bounds<Pixels>, thumb: Bounds<Pixels>, label: &str) {
    assert_close(
        &format!("{label} bar width"),
        bar.size.width.as_f32(),
        SCROLL_BAR_HIT_WIDTH,
    );
    assert_close(
        &format!("{label} thumb width"),
        thumb.size.width.as_f32(),
        SCROLL_BAR_WIDTH,
    );
    let thumb_height = thumb.size.height.as_f32();
    assert!(
        thumb_height >= SCROLL_THUMB_MIN_HEIGHT - PIXEL_TOLERANCE,
        "{label} thumb height too small: actual={thumb_height}, min={SCROLL_THUMB_MIN_HEIGHT}"
    );
}

fn focused_element_id(tree_json: &str) -> Option<String> {
    let root: Value = serde_json::from_str(tree_json).ok()?;
    let focus_key = root.get("gpui_focus")?.as_str()?;
    root.get("nodes")?
        .get(focus_key)?
        .get("element_id")?
        .as_str()
        .map(|raw| support::normalize_element_id(raw).to_string())
}

fn assert_bar_not_tab_stop(visual: &mut VisualTestContext) {
    for _ in 0..MAX_TAB_STEPS {
        support::press(visual, "tab");
        settle(visual);
        let tree = support::a11y_tree(visual);
        let focused = focused_element_id(&tree);
        assert!(
            focused.as_deref() != Some(SIDEBAR_HIT_ID)
                && focused.as_deref() != Some(SIDEBAR_SCROLL_BAR_ID),
            "scroll bar became a tab stop: focused={focused:?}"
        );
    }
}

fn thread_index(id: Option<String>) -> usize {
    id.as_deref()
        .and_then(|value| value.strip_prefix("t-"))
        .and_then(|digits| digits.parse::<usize>().ok())
        .unwrap_or_else(|| panic!("invalid thread id: {id:?}"))
}

fn drag_thumb_to(
    visual: &mut VisualTestContext,
    thumb_id: &str,
    target_y: Pixels,
    release: Option<Point<Pixels>>,
) {
    let thumb = support::bounds_of(visual, thumb_id).expect("thumb bounds");
    let start = thumb.center();
    visual.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    settle(visual);
    let end = point(start.x, target_y);
    visual.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::none());
    settle(visual);
    if let Some(up_pos) = release {
        visual.simulate_mouse_up(up_pos, MouseButton::Left, Modifiers::none());
        settle(visual);
    }
}

fn click_at(visual: &mut VisualTestContext, pos: Point<Pixels>, button: MouseButton) {
    let modifiers = Modifiers::none();
    visual.simulate_event(MouseDownEvent {
        button,
        position: pos,
        modifiers,
        click_count: 1,
        first_mouse: false,
    });
    visual.simulate_event(MouseUpEvent {
        button,
        position: pos,
        modifiers,
        click_count: 1,
    });
    settle(visual);
}

fn first_visible_thread(fix: &mut Fixture) -> Option<String> {
    with_main(&mut fix.visual, fix.window, |view, _, _| {
        view.thread_list_first_visible_thread()
    })
}

fn assert_sidebar_drag_and_track(fix: &mut Fixture, bar: Bounds<Pixels>) {
    let first_before = first_visible_thread(fix);
    drag_thumb_to(
        &mut fix.visual,
        SIDEBAR_THUMB_ID,
        bar.bottom() - px(DRAG_EDGE_INSET),
        None,
    );
    let first_down = first_visible_thread(fix);
    assert!(
        thread_index(first_down.clone()) > thread_index(first_before.clone()),
        "expected drag down: before={first_before:?}, after={first_down:?}"
    );
    fix.visual.simulate_mouse_up(
        point(px(OUTSIDE_WINDOW_X), px(OUTSIDE_WINDOW_Y)),
        MouseButton::Left,
        Modifiers::none(),
    );
    settle(&mut fix.visual);
    let dragging = with_main(&mut fix.visual, fix.window, |view, _, cx| {
        view.sidebar_scroll_bar_dragging(cx)
    });
    assert!(!dragging);
    click_at(
        &mut fix.visual,
        point(bar.center().x, bar.top() + px(TRACK_TOP_INSET)),
        MouseButton::Left,
    );
    let first_up = first_visible_thread(fix);
    assert!(
        thread_index(first_up.clone()) < thread_index(first_down.clone()),
        "expected track press up: down={first_down:?}, up={first_up:?}"
    );
}

fn assert_rename_survives_thumb_drag(fix: &mut Fixture, bar: Bounds<Pixels>) {
    with_main(&mut fix.visual, fix.window, |view, window, cx| {
        view.start_thread_rename(FIRST_THREAD_ID, RenameTarget::SidebarRow, window, cx);
    });
    settle(&mut fix.visual);
    fix.visual.simulate_input(EDITED_TITLE);
    settle(&mut fix.visual);

    let bottom = bar.bottom() - px(DRAG_EDGE_INSET);
    drag_thumb_to(
        &mut fix.visual,
        SIDEBAR_THUMB_ID,
        bottom,
        Some(point(bar.center().x, bottom)),
    );
    assert!(support::bounds_of(&mut fix.visual, &thread_row_id(FIRST_THREAD_ID)).is_none());
    assert!(with_main(&mut fix.visual, fix.window, |v, _, _| {
        v.is_thread_rename_open()
    }));
    assert_eq!(rename_value(fix), EDITED_TITLE);

    let top = bar.top() + px(DRAG_EDGE_INSET);
    drag_thumb_to(
        &mut fix.visual,
        SIDEBAR_THUMB_ID,
        top,
        Some(point(bar.center().x, top)),
    );
    assert!(with_main(&mut fix.visual, fix.window, |v, _, _| {
        v.is_thread_rename_open()
    }));
    assert_eq!(rename_value(fix), EDITED_TITLE);
    assert!(rename_field_focused(fix));
}

fn assert_bar_press_closes_row_menu(fix: &mut Fixture, bar: Bounds<Pixels>) {
    support::press(&mut fix.visual, "escape");
    settle(&mut fix.visual);
    assert!(with_main(&mut fix.visual, fix.window, |v, _, _| {
        !v.is_thread_rename_open()
    }));

    let row = support::bounds_of(&mut fix.visual, &thread_row_id(FIRST_THREAD_ID)).expect("row");
    click_at(&mut fix.visual, row.center(), MouseButton::Right);
    assert!(with_main(&mut fix.visual, fix.window, |v, _, _| {
        v.is_row_menu_open()
    }));

    // Press below the menu so the click hits the scroll bar itself.
    let bar_press = point(bar.center().x, bar.bottom() - px(MENU_CLEAR_BAR_INSET));
    click_at(&mut fix.visual, bar_press, MouseButton::Left);
    assert!(with_main(&mut fix.visual, fix.window, |v, _, _| {
        !v.is_row_menu_open()
    }));
}

fn composer_field(fix: &mut Fixture) -> Entity<TextFieldView> {
    with_main(&mut fix.visual, fix.window, |view, _, cx| {
        view.composer_view()
            .expect("composer view")
            .read(cx)
            .field()
            .clone()
    })
}

fn append_composer_text(fix: &mut Fixture, text: &str) {
    with_main(&mut fix.visual, fix.window, |view, window, cx| {
        view.composer_view()
            .expect("composer view")
            .update(cx, |composer, cx| composer.append_text(text, window, cx));
    });
    settle(&mut fix.visual);
}

fn line_zero_breaks(fix: &mut Fixture, field: &Entity<TextFieldView>) -> Vec<(usize, usize)> {
    field.read_with(&fix.visual, |view, _| {
        view.visible_rows()
            .into_iter()
            .filter(|row| row.line == 0)
            .map(|row| (row.display_start, row.display_end))
            .collect()
    })
}

fn open_first_thread_route(fix: &mut Fixture) {
    let route = Route::Thread {
        environment_id: ENVIRONMENT_ID.to_string(),
        thread_id: FIRST_THREAD_ID.to_string(),
    };
    with_main(&mut fix.visual, fix.window, |view, window, cx| {
        view.open_route(route, window, cx);
        view.apply_thread_data(Some(thread_data(FIRST_THREAD_ID, "Thread 00")), cx);
    });
    settle(&mut fix.visual);
}

fn extra_lines_text() -> String {
    (FIRST_EXTRA_LINE..FIRST_EXTRA_LINE + EXTRA_COMPOSER_LINES)
        .map(|n| format!("\nline {n}"))
        .collect()
}

fn rename_field_focused(fix: &mut Fixture) -> bool {
    with_main(&mut fix.visual, fix.window, |view, window, cx| {
        view.thread_rename_field()
            .is_some_and(|field| field.read(cx).focus_handle().is_focused(window))
    })
}

fn rename_value(fix: &mut Fixture) -> String {
    with_main(&mut fix.visual, fix.window, |view, _, cx| {
        view.thread_rename_field()
            .expect("rename field")
            .read(cx)
            .value()
    })
}

fn assert_composer_drags_without_rewrap(
    fix: &mut Fixture,
    field: &Entity<TextFieldView>,
    bar: Bounds<Pixels>,
    line0_before: &[(usize, usize)],
) {
    let top = bar.top() + px(DRAG_EDGE_INSET);
    drag_thumb_to(
        &mut fix.visual,
        COMPOSER_THUMB_ID,
        top,
        Some(point(bar.center().x, top)),
    );
    assert_eq!(line_zero_breaks(fix, field), line0_before);
    assert_eq!(
        field.read_with(&fix.visual, |view, _| view.selection()),
        None
    );

    let bottom = bar.bottom() - px(DRAG_EDGE_INSET);
    drag_thumb_to(
        &mut fix.visual,
        COMPOSER_THUMB_ID,
        bottom,
        Some(point(bar.center().x, bottom)),
    );
    let last_line = field
        .read_with(&fix.visual, |view, _| view.visible_rows())
        .last()
        .map(|row| row.line)
        .expect("visible rows");
    assert!(
        last_line >= MIN_BOTTOM_LINE,
        "expected drag to end lines: last_line={last_line}"
    );
    assert_eq!(
        field.read_with(&fix.visual, |view, _| view.selection()),
        None
    );
    let end_thumb = support::bounds_of(&mut fix.visual, COMPOSER_THUMB_ID).expect("end thumb");
    assert_close(
        "composer thumb bottom matches bar bottom",
        end_thumb.bottom().as_f32(),
        bar.bottom().as_f32(),
    );
}

#[gpui::test]
fn b66_a35_sidebar_bar_hides_when_short_shows_when_long_and_drags(cx: &mut TestAppContext) {
    let mut fix = open_fixture(cx, "sidebar-scroll-bar", thread_rows(SHORT_THREAD_COUNT));
    assert!(support::bounds_of(&mut fix.visual, SIDEBAR_SCROLL_BAR_ID).is_none());
    let row_before =
        support::bounds_of(&mut fix.visual, &thread_row_id(FIRST_THREAD_ID)).expect("row before");

    with_main(&mut fix.visual, fix.window, |view, _, cx| {
        view.apply_catalog_data(live_catalog(thread_rows(LONG_THREAD_COUNT)), cx);
    });
    settle(&mut fix.visual);

    let bar = support::bounds_of(&mut fix.visual, SIDEBAR_SCROLL_BAR_ID).expect("sidebar bar");
    let thumb = support::bounds_of(&mut fix.visual, SIDEBAR_THUMB_ID).expect("sidebar thumb");
    assert_bar_widths(bar, thumb, "sidebar");
    assert!(support::a11y_tree(&mut fix.visual).contains(SCROLL_BAR_ROLE_JSON));
    assert_bar_not_tab_stop(&mut fix.visual);

    let row_after =
        support::bounds_of(&mut fix.visual, &thread_row_id(FIRST_THREAD_ID)).expect("row after");
    assert_close(
        "sidebar row width",
        row_after.size.width.as_f32(),
        row_before.size.width.as_f32(),
    );
    assert_sidebar_drag_and_track(&mut fix, bar);
}

#[gpui::test]
fn b66_sidebar_thumb_drag_keeps_scrolled_out_rename_and_closes_row_menu(cx: &mut TestAppContext) {
    let mut fix = open_fixture(cx, "sidebar-drag-rename", thread_rows(LONG_THREAD_COUNT));
    let bar = support::bounds_of(&mut fix.visual, SIDEBAR_SCROLL_BAR_ID).expect("sidebar bar");
    assert_rename_survives_thumb_drag(&mut fix, bar);
    assert_bar_press_closes_row_menu(&mut fix, bar);
}

#[gpui::test]
fn b66_a35_composer_bar_shows_over_max_height_without_rewrapping_and_drags(
    cx: &mut TestAppContext,
) {
    let mut fix = open_fixture(cx, "composer-scroll-bar", thread_rows(SHORT_THREAD_COUNT));
    open_first_thread_route(&mut fix);
    let field = composer_field(&mut fix);

    append_composer_text(&mut fix, &"word ".repeat(WRAP_WORD_COUNT));
    assert!(support::bounds_of(&mut fix.visual, COMPOSER_SCROLL_BAR_ID).is_none());
    let line0_before = line_zero_breaks(&mut fix, &field);
    assert!(
        line0_before.len() >= MIN_WRAPPED_ROWS,
        "line 0 should wrap into multiple rows: {line0_before:?}"
    );

    append_composer_text(&mut fix, &extra_lines_text());
    let height = field.read_with(&fix.visual, |view, _| view.height());
    assert_close("composer max height", height, TEXT_FIELD_MAX_HEIGHT);
    let bar = support::bounds_of(&mut fix.visual, COMPOSER_SCROLL_BAR_ID).expect("composer bar");
    let thumb = support::bounds_of(&mut fix.visual, COMPOSER_THUMB_ID).expect("composer thumb");
    assert_bar_widths(bar, thumb, "composer");
    assert!(support::a11y_tree(&mut fix.visual).contains(SCROLL_BAR_ROLE_JSON));
    assert_composer_drags_without_rewrap(&mut fix, &field, bar, &line0_before);
}

#[gpui::test]
fn b66_sidebar_bar_blocks_hover_right_click_and_release_to_covered_row(cx: &mut TestAppContext) {
    let mut fix = open_fixture(cx, "sidebar-bar-occlusion", thread_rows(LONG_THREAD_COUNT));
    open_first_thread_route(&mut fix);
    append_composer_text(&mut fix, "unsent draft");
    let third = Route::Thread {
        environment_id: ENVIRONMENT_ID.to_string(),
        thread_id: "t-02".to_string(),
    };
    with_main(&mut fix.visual, fix.window, |view, window, cx| {
        view.open_route(third, window, cx);
    });
    settle(&mut fix.visual);

    let bar = support::bounds_of(&mut fix.visual, SIDEBAR_SCROLL_BAR_ID).expect("sidebar bar");
    let row0 = support::bounds_of(&mut fix.visual, &thread_row_id(FIRST_THREAD_ID)).expect("row0");
    let row1 = support::bounds_of(&mut fix.visual, &thread_row_id("t-01")).expect("row1");

    // Hovering left of the bar reveals the discard button; hovering over the bar hides it.
    let left_of_bar = point(row0.origin.x + px(24.0), row0.center().y);
    fix.visual
        .simulate_mouse_move(left_of_bar, None, Modifiers::none());
    settle(&mut fix.visual);
    assert!(support::bounds_of(&mut fix.visual, &thread_discard_id(FIRST_THREAD_ID)).is_some());

    let on_bar_row0 = point(bar.center().x, row0.center().y);
    fix.visual
        .simulate_mouse_move(on_bar_row0, None, Modifiers::none());
    settle(&mut fix.visual);
    assert!(support::bounds_of(&mut fix.visual, &thread_discard_id(FIRST_THREAD_ID)).is_none());

    // Right click over the scroll bar must not open the row menu behind it.
    click_at(&mut fix.visual, on_bar_row0, MouseButton::Right);
    assert!(!with_main(&mut fix.visual, fix.window, |view, _, _| {
        view.is_row_menu_open()
    }));

    // Press left of the bar on row1 and release over the bar: row1 must not open.
    let press_row1 = point(row1.origin.x + px(24.0), row1.center().y);
    let on_bar_row1 = point(bar.center().x, row1.center().y);
    fix.visual
        .simulate_mouse_down(press_row1, MouseButton::Left, Modifiers::none());
    settle(&mut fix.visual);
    fix.visual
        .simulate_mouse_move(on_bar_row1, Some(MouseButton::Left), Modifiers::none());
    settle(&mut fix.visual);
    fix.visual
        .simulate_mouse_up(on_bar_row1, MouseButton::Left, Modifiers::none());
    settle(&mut fix.visual);
    let open_id = with_main(&mut fix.visual, fix.window, |view, _, _| {
        view.route().thread_id().map(str::to_string)
    });
    assert_eq!(open_id.as_deref(), Some("t-02"));
}

#[gpui::test]
fn b66_empty_list_and_composer_thread_swap_cancel_active_drags(cx: &mut TestAppContext) {
    let mut fix = open_fixture(cx, "drag-empty-and-swap", thread_rows(LONG_THREAD_COUNT));
    let thumb = support::bounds_of(&mut fix.visual, SIDEBAR_THUMB_ID).expect("sidebar thumb");
    fix.visual
        .simulate_mouse_down(thumb.center(), MouseButton::Left, Modifiers::none());
    settle(&mut fix.visual);
    assert!(with_main(&mut fix.visual, fix.window, |view, _, cx| {
        view.sidebar_scroll_bar_dragging(cx)
    }));

    with_main(&mut fix.visual, fix.window, |view, _, cx| {
        view.apply_catalog_data(live_catalog(Vec::new()), cx);
    });
    settle(&mut fix.visual);
    assert!(!with_main(&mut fix.visual, fix.window, |view, _, cx| {
        view.sidebar_scroll_bar_dragging(cx)
    }));

    with_main(&mut fix.visual, fix.window, |view, _, cx| {
        view.apply_catalog_data(live_catalog(thread_rows(SHORT_THREAD_COUNT)), cx);
    });
    settle(&mut fix.visual);
    open_first_thread_route(&mut fix);
    let field = composer_field(&mut fix);
    append_composer_text(&mut fix, &extra_lines_text());
    let c_thumb = support::bounds_of(&mut fix.visual, COMPOSER_THUMB_ID).expect("composer thumb");
    fix.visual
        .simulate_mouse_down(c_thumb.center(), MouseButton::Left, Modifiers::none());
    settle(&mut fix.visual);
    assert!(field.read_with(&fix.visual, |view, cx| view.is_scroll_bar_dragging(cx)));

    let second = Route::Thread {
        environment_id: ENVIRONMENT_ID.to_string(),
        thread_id: "t-01".to_string(),
    };
    with_main(&mut fix.visual, fix.window, |view, window, cx| {
        view.open_route(second, window, cx);
    });
    settle(&mut fix.visual);
    assert!(!field.read_with(&fix.visual, |view, cx| view.is_scroll_bar_dragging(cx)));
}
