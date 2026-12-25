//! GPUI window integration tests for thread row menu and inline rename.
//! Covers spec 09 B19 to B23, B48, B49, B73, B74, E1, E2, E5, E14, E16, E21
//! and spec 11 B1 to B6, E2 to E5.

mod support;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, Context, EntityInputHandler, Modifiers, MouseButton, MouseDownEvent,
    MouseUpEvent, Pixels, Point, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext,
    point, px,
};
use jiff::Timestamp;
use raktar_app::catalog_data::{CatalogData, ProjectRow, ThreadData, ThreadRow};
use raktar_app::control_look::install_focus_origin;
use raktar_app::local_connection::LocalConnectionView;
use raktar_app::main_window::{AppRuntime, MainWindow, open_main_window};
use raktar_app::notice_copy_rule::COPY_REASON_ARIA_LABEL;
use raktar_app::preferences::DevicePreferences;
use raktar_app::route_view::Route;
use raktar_app::row_menu_model::{
    ROW_MENU_DELETE_INDEX, ROW_MENU_EDGE_MARGIN, ROW_MENU_RENAME_INDEX, clamp_menu_position,
    estimated_menu_height, row_menu_entries,
};
use raktar_app::shell_runner::{ShellEvent, ShellHandle, ShellSnapshot};
use raktar_app::sidebar_view::SIDEBAR_SETTINGS_ID;
use raktar_app::storage::FileStateStore;
use raktar_app::text_field::Position;
use raktar_app::theme::{PANEL_WIDTH, SIDEBAR_ROW_HEIGHT, SIDEBAR_WIDTH, TOP_BAR_HEIGHT, Theme};
use raktar_app::thread_actions_texts::{
    MENU_DELETE_LABEL, MENU_RENAME_LABEL, NO_OPERATE_SCOPE_REASON, RENAME_BLANK_NOTICE_ID,
    RENAME_DISCONNECTED_NOTICE_ID, RENAME_FAILED_NOTICE_PREFIX, RENAME_IN_FLIGHT_NOTICE_ID,
};
use raktar_app::thread_list_view::thread_row_id;
use raktar_app::thread_rename_host::{
    RenameThreadCall, SIDEBAR_RENAME_FIELD_ID, TOP_BAR_RENAME_FIELD_ID,
};
use raktar_app::thread_rename_model::RenameTarget;
use raktar_app::window_placement::{Placement, PlacementTracker};
use raktar_client::{
    CatalogPhase, ClientError, ConnectionState, RenameThreadInput, RenameThreadReply, ThreadPhase,
};
use raktar_wire::{ErrorPayload, ErrorTag};
use support::composer::{TempDir, with_main_view as with_main};

const ENVIRONMENT_ID: &str = "env-1";
const PROJECT_ID: &str = "p1";
const PROJECT_TITLE: &str = "Harbor Notes";
const THREAD_ONE: &str = "t1";
const THREAD_TWO: &str = "t2";
const TITLE_ONE: &str = "Alpha Thread";
const TITLE_TWO: &str = "Beta Thread";
const ROW_MENU_LAYER_ID: &str = "thread-row-menu-layer";
const MENU_ENTRY_RENAME_ID: &str = "menu-entry-0";
const MENU_ENTRY_DELETE_ID: &str = "menu-entry-1";
const MENU_ENTRY_EXTRA_ID: &str = "menu-entry-2";
const TOP_BAR_TITLE_ID: &str = "top-bar-thread-title";
const NOTICE_REASON_COPY_ID: &str = "notice-reason-copy-0";
const WINDOW_WIDTH: i32 = 1100;
const WINDOW_HEIGHT: i32 = 700;
const LONG_LIST_COUNT: usize = 32;
const SCROLL_DOWN_DELTA: f32 = -2000.0;
const SCROLL_UP_DELTA: f32 = 2000.0;
const OUTSIDE_X: f32 = 720.0;
const OUTSIDE_Y: f32 = 420.0;
#[cfg(not(target_os = "macos"))]
const MENU_ANCHOR_INSET_X: f32 = 16.0;
const MENU_POS_TOLERANCE_PX: f32 = 1.0;
const ZERO: Duration = Duration::ZERO;
const DRAW_FRAMES: usize = 3;

#[derive(Default)]
struct RecordingRenameCall {
    calls: Mutex<Vec<(String, RenameThreadInput)>>,
}

impl RecordingRenameCall {
    fn snapshot(&self) -> Vec<(String, RenameThreadInput)> {
        self.calls.lock().expect("rename calls").clone()
    }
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
    rename_call: Arc<RecordingRenameCall>,
}

fn draw_frames(visual: &mut VisualTestContext) {
    for _ in 0..DRAW_FRAMES {
        support::draw(visual);
    }
}

fn ts(offset_ms: i64) -> Timestamp {
    let now = Timestamp::now().as_millisecond();
    Timestamp::from_millisecond(now + offset_ms).expect("timestamp")
}

fn project() -> ProjectRow {
    ProjectRow {
        project_id: PROJECT_ID.to_string(),
        title: PROJECT_TITLE.to_string(),
        workspace_root: String::new(),
        updated_at: Some(ts(-10_000)),
    }
}

fn thread_row(id: &str, title: &str, created_offset_ms: i64) -> ThreadRow {
    ThreadRow {
        thread_id: id.to_string(),
        project_id: PROJECT_ID.to_string(),
        title: title.to_string(),
        created_at: Some(ts(created_offset_ms)),
        updated_at: Some(ts(created_offset_ms)),
        ..ThreadRow::default()
    }
}

fn live_catalog(rows: Vec<ThreadRow>) -> CatalogData {
    CatalogData {
        phase: CatalogPhase::Live,
        projects: vec![project()].into(),
        threads: rows.into(),
    }
}

fn thread_data(id: &str, phase: ThreadPhase, title: Option<&str>) -> ThreadData {
    ThreadData {
        environment_id: Some(ENVIRONMENT_ID.to_string()),
        thread_id: id.to_string(),
        revision: 1,
        phase,
        has_projection: true,
        failure: None,
        absent: false,
        title: title.map(str::to_string),
        note: None,
        projection: None,
        item_overrides: None,
    }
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
        set_connection(view, ConnectionState::Connected, cx);
        view.welcome_start_without_agent(cx);
        view.set_rename_call(rename_call.clone());
        view.apply_catalog_data(live_catalog(rows), cx);
        view.poll_at(ZERO, cx);
    });
    draw_frames(&mut visual);
    Fixture {
        _dir: dir,
        window,
        visual,
        rename_call,
    }
}

fn set_connection(view: &mut MainWindow, state: ConnectionState, cx: &mut Context<MainWindow>) {
    let snapshot = ShellSnapshot {
        view: LocalConnectionView {
            state,
            identity: Some(ENVIRONMENT_ID.to_string()),
            ..LocalConnectionView::initial()
        },
        server_ready: true,
        readiness_seen: true,
    };
    view.apply_shell_event(ShellEvent::Snapshot(snapshot), ZERO, cx);
}

fn press_down_up(
    visual: &mut VisualTestContext,
    position: Point<Pixels>,
    button: MouseButton,
    click_count: usize,
) {
    let modifiers = Modifiers::none();
    visual.simulate_event(MouseDownEvent {
        button,
        position,
        modifiers,
        click_count,
        first_mouse: false,
    });
    visual.simulate_event(MouseUpEvent {
        button,
        position,
        modifiers,
        click_count,
    });
}

fn click_at(visual: &mut VisualTestContext, pos: Point<Pixels>, button: MouseButton, count: usize) {
    press_down_up(visual, pos, button, count);
    draw_frames(visual);
}

fn double_click_at(visual: &mut VisualTestContext, pos: Point<Pixels>) {
    press_down_up(visual, pos, MouseButton::Left, 1);
    press_down_up(visual, pos, MouseButton::Left, 2);
    draw_frames(visual);
}

fn assert_menu_near(visual: &mut VisualTestContext, ax: f32, ay: f32) {
    let h = estimated_menu_height(true);
    let (vw, vh) = (WINDOW_WIDTH as f32, WINDOW_HEIGHT as f32);
    let want = clamp_menu_position(ax, ay, PANEL_WIDTH, h, vw, vh, ROW_MENU_EDGE_MARGIN);
    let b = support::bounds_of(visual, ROW_MENU_LAYER_ID).expect("menu bounds");
    let (x, y) = (b.origin.x.as_f32(), b.origin.y.as_f32());
    let ok = (x - want.left).abs() <= MENU_POS_TOLERANCE_PX
        && (y - want.top).abs() <= MENU_POS_TOLERANCE_PX;
    assert!(
        ok,
        "actual=({x},{y}) expected=({},{}) bounds={b:?}",
        want.left, want.top
    );
    assert!(b.right().as_f32() <= vw && b.bottom().as_f32() <= vh);
}

fn row_center(visual: &mut VisualTestContext, thread_id: &str) -> Point<Pixels> {
    let id = thread_row_id(thread_id);
    support::bounds_of(visual, &id)
        .unwrap_or_else(|| panic!("row bounds missing for {id}"))
        .center()
}

fn scroll_sidebar(visual: &mut VisualTestContext, delta_y: f32) {
    let pos = point(
        px(SIDEBAR_WIDTH / 2.0),
        px(TOP_BAR_HEIGHT + SIDEBAR_ROW_HEIGHT * 2.0),
    );
    visual.simulate_event(ScrollEvent {
        position: pos,
        delta: ScrollDelta::Pixels(point(px(0.0), px(delta_y))),
        ..Default::default()
    });
    draw_frames(visual);
}

fn menu_open(fix: &mut Fixture) -> bool {
    with_main(&mut fix.visual, fix.window, |v, _, _| v.is_row_menu_open())
}

fn rename_open(fix: &mut Fixture) -> bool {
    with_main(&mut fix.visual, fix.window, |v, _, _| {
        v.is_thread_rename_open()
    })
}

fn rename_field_focused(fix: &mut Fixture) -> bool {
    with_main(&mut fix.visual, fix.window, |view, window, cx| {
        view.thread_rename_field()
            .is_some_and(|field| field.read(cx).focus_handle().is_focused(window))
    })
}

fn row_focused(fix: &mut Fixture, thread_id: &str) -> bool {
    with_main(&mut fix.visual, fix.window, |view, window, _cx| {
        view.thread_row_focus_handle(thread_id)
            .is_some_and(|handle| handle.is_focused(window))
    })
}

fn rename_value(fix: &mut Fixture) -> String {
    with_main(&mut fix.visual, fix.window, |view, _window, cx| {
        view.thread_rename_field()
            .expect("rename field")
            .read(cx)
            .value()
    })
}

fn rename_selection(fix: &mut Fixture) -> Option<(Position, Position)> {
    with_main(&mut fix.visual, fix.window, |view, _window, cx| {
        view.thread_rename_field()
            .expect("rename field")
            .read(cx)
            .selection()
    })
}

fn focus_row(fix: &mut Fixture, thread_id: &str) {
    with_main(&mut fix.visual, fix.window, |view, window, cx| {
        let handle = view.thread_row_focus_handle(thread_id).expect("row handle");
        window.focus(&handle, cx);
    });
    draw_frames(&mut fix.visual);
}

fn start_rename(fix: &mut Fixture, thread_id: &str, target: RenameTarget) {
    with_main(&mut fix.visual, fix.window, |view, window, cx| {
        view.start_thread_rename(thread_id, target, window, cx);
    });
    draw_frames(&mut fix.visual);
}

fn send_rename_result(
    fix: &mut Fixture,
    command_id: String,
    result: Result<RenameThreadReply, ClientError>,
) {
    with_main(&mut fix.visual, fix.window, |view, _, cx| {
        view.apply_shell_event(ShellEvent::RenameThread { command_id, result }, ZERO, cx);
    });
    draw_frames(&mut fix.visual);
}

fn has_notice(fix: &mut Fixture, prefix: &str) -> bool {
    let ids = with_main(&mut fix.visual, fix.window, |v, _, cx| v.notice_ids(cx));
    ids.iter().any(|id| id == prefix || id.starts_with(prefix))
}

fn title_in_catalog(fix: &mut Fixture, id: &str) -> Option<String> {
    with_main(&mut fix.visual, fix.window, |v, _, _| {
        v.route_view().catalog().thread(id).map(|r| r.title.clone())
    })
}

fn long_rows() -> Vec<ThreadRow> {
    (0..LONG_LIST_COUNT)
        .map(|i| {
            thread_row(
                &format!("t-{i:02}"),
                &format!("Thread {i:02}"),
                -(i as i64) * 1_000,
            )
        })
        .collect()
}

fn default_rows() -> Vec<ThreadRow> {
    vec![
        thread_row(THREAD_ONE, TITLE_ONE, -1_000),
        thread_row(THREAD_TWO, TITLE_TWO, -2_000),
    ]
}

fn open_thread_route(fix: &mut Fixture, id: &str, title: &str) {
    let route = Route::Thread {
        environment_id: ENVIRONMENT_ID.into(),
        thread_id: id.into(),
    };
    with_main(&mut fix.visual, fix.window, |v, w, cx| {
        v.open_route(route, w, cx);
        v.apply_thread_data(Some(thread_data(id, ThreadPhase::Live, Some(title))), cx);
    });
    draw_frames(&mut fix.visual);
}

fn top_bar_title_center(fix: &mut Fixture) -> Point<Pixels> {
    support::bounds_of(&mut fix.visual, TOP_BAR_TITLE_ID)
        .expect("top bar title")
        .center()
}

fn press_key(fix: &mut Fixture, key: &'static str) {
    support::press(&mut fix.visual, key);
    draw_frames(&mut fix.visual);
}

#[gpui::test]
fn b73_b74_a37_right_click_opens_menu_without_selecting(cx: &mut TestAppContext) {
    let mut fix = open_fixture(cx, "menu-right-click", default_rows());
    let route_before = with_main(&mut fix.visual, fix.window, |v, _, _| v.route().clone());
    let target = row_center(&mut fix.visual, THREAD_TWO);
    click_at(&mut fix.visual, target, MouseButton::Right, 1);
    let route = with_main(&mut fix.visual, fix.window, |v, _, _| v.route().clone());
    assert!(menu_open(&mut fix));
    assert_eq!(route, route_before);
    assert_eq!(route.thread_id(), None);
    assert!(support::bounds_of(&mut fix.visual, MENU_ENTRY_RENAME_ID).is_some());
    assert!(support::bounds_of(&mut fix.visual, MENU_ENTRY_DELETE_ID).is_some());
    assert!(support::bounds_of(&mut fix.visual, MENU_ENTRY_EXTRA_ID).is_none());
    assert_menu_near(&mut fix.visual, target.x.as_f32(), target.y.as_f32());
    let tree = support::a11y_tree(&mut fix.visual);
    assert!(tree.contains(MENU_RENAME_LABEL));
    assert!(tree.contains(MENU_DELETE_LABEL));
    press_key(&mut fix, "escape");
    assert!(!menu_open(&mut fix));
    assert!(row_focused(&mut fix, THREAD_TWO));
}

#[gpui::test]
fn b73_menu_clamps_near_bottom_and_closes_on_outside_press(cx: &mut TestAppContext) {
    let mut fix = open_fixture(cx, "menu-clamp-outside", long_rows());
    scroll_sidebar(&mut fix.visual, SCROLL_DOWN_DELTA);
    let last_id = format!("t-{:02}", LONG_LIST_COUNT - 1);
    let target = row_center(&mut fix.visual, &last_id);
    click_at(&mut fix.visual, target, MouseButton::Right, 1);
    assert_menu_near(&mut fix.visual, target.x.as_f32(), target.y.as_f32());

    let outside = point(px(OUTSIDE_X), px(OUTSIDE_Y));
    click_at(&mut fix.visual, outside, MouseButton::Left, 1);
    assert!(!menu_open(&mut fix));
    assert!(row_focused(&mut fix, &last_id));
}

#[cfg(not(target_os = "macos"))]
#[gpui::test]
fn b73_keyboard_context_menu_and_shift_f10_open_menu(cx: &mut TestAppContext) {
    let mut fix = open_fixture(cx, "menu-keyboard", default_rows());
    focus_row(&mut fix, THREAD_ONE);
    let row = support::bounds_of(&mut fix.visual, &thread_row_id(THREAD_ONE)).expect("row");

    press_key(&mut fix, "contextmenu");
    assert!(menu_open(&mut fix));
    assert_menu_near(
        &mut fix.visual,
        row.origin.x.as_f32() + MENU_ANCHOR_INSET_X,
        row.origin.y.as_f32() + row.size.height.as_f32(),
    );
    press_key(&mut fix, "escape");
    assert!(!menu_open(&mut fix));
    press_key(&mut fix, "shift-f10");
    assert!(menu_open(&mut fix));
    press_key(&mut fix, "down");
    press_key(&mut fix, "enter");
    assert!(rename_open(&mut fix));
    assert!(rename_field_focused(&mut fix));
}

#[gpui::test]
fn b73_removing_row_from_live_catalog_closes_open_menu(cx: &mut TestAppContext) {
    let mut fix = open_fixture(cx, "menu-catalog-remove", default_rows());
    let target = row_center(&mut fix.visual, THREAD_ONE);
    click_at(&mut fix.visual, target, MouseButton::Right, 1);
    assert!(menu_open(&mut fix));

    with_main(&mut fix.visual, fix.window, |view, _, cx| {
        let rows = vec![thread_row(THREAD_TWO, TITLE_TWO, -2_000)];
        view.apply_catalog_data(live_catalog(rows), cx);
    });
    draw_frames(&mut fix.visual);
    assert!(!menu_open(&mut fix));
}

#[gpui::test]
fn b19_rename_triggers_from_menu_double_click_and_f2(cx: &mut TestAppContext) {
    let mut fix = open_fixture(cx, "rename-triggers", default_rows());
    let target = row_center(&mut fix.visual, THREAD_ONE);
    click_at(&mut fix.visual, target, MouseButton::Right, 1);
    let rename_btn = support::bounds_of(&mut fix.visual, MENU_ENTRY_RENAME_ID)
        .expect("rename item")
        .center();
    click_at(&mut fix.visual, rename_btn, MouseButton::Left, 1);
    assert!(support::bounds_of(&mut fix.visual, SIDEBAR_RENAME_FIELD_ID).is_some());
    let expected = Some((Position::new(0, 0), Position::new(0, TITLE_ONE.len())));
    assert_eq!(rename_selection(&mut fix), expected);
    press_key(&mut fix, "escape");

    let pos = row_center(&mut fix.visual, THREAD_ONE);
    double_click_at(&mut fix.visual, pos);
    let (route, comp_focused) = with_main(&mut fix.visual, fix.window, |v, w, cx| {
        let comp = v
            .composer_view()
            .is_some_and(|c| c.read_with(cx, |c, cx| c.focus_handle(cx).is_focused(w)));
        (v.route().clone(), comp)
    });
    assert_eq!(route.thread_id(), Some(THREAD_ONE));
    assert!(rename_open(&mut fix));
    assert!(rename_field_focused(&mut fix));
    assert!(!comp_focused);
    press_key(&mut fix, "escape");

    focus_row(&mut fix, THREAD_TWO);
    press_key(&mut fix, "f2");
    assert!(rename_open(&mut fix));
    assert_eq!(rename_value(&mut fix), TITLE_TWO);
}

#[gpui::test]
fn b48_b49_e16_e21_a13_no_scope_disables_menu_and_blocks_rename(cx: &mut TestAppContext) {
    let entries = row_menu_entries(false);
    assert!(!entries[ROW_MENU_RENAME_INDEX].enabled);
    assert!(!entries[ROW_MENU_DELETE_INDEX].enabled);
    assert_eq!(
        entries[ROW_MENU_RENAME_INDEX].disabled_reason,
        Some(NO_OPERATE_SCOPE_REASON)
    );
    let mut fix = open_fixture(cx, "rename-no-scope", default_rows());
    start_rename(&mut fix, THREAD_ONE, RenameTarget::SidebarRow);
    fix.visual.simulate_input("Unsaved Edit");
    draw_frames(&mut fix.visual);
    with_main(&mut fix.visual, fix.window, |view, window, cx| {
        view.set_state_operate(false, window, cx);
    });
    draw_frames(&mut fix.visual);
    assert!(!rename_open(&mut fix));
    assert_eq!(fix.rename_call.snapshot().len(), 0);
    let target = row_center(&mut fix.visual, THREAD_ONE);
    click_at(&mut fix.visual, target, MouseButton::Right, 1);
    assert!(support::a11y_tree(&mut fix.visual).contains(NO_OPERATE_SCOPE_REASON));
    press_key(&mut fix, "escape");
    let pos = row_center(&mut fix.visual, THREAD_ONE);
    double_click_at(&mut fix.visual, pos);
    assert!(!rename_open(&mut fix));
    press_key(&mut fix, "f2");
    assert!(!rename_open(&mut fix));
}

#[gpui::test]
fn b20_enter_commits_once_and_escape_cancels(cx: &mut TestAppContext) {
    let mut fix = open_fixture(cx, "rename-enter-escape", default_rows());
    start_rename(&mut fix, THREAD_ONE, RenameTarget::SidebarRow);
    fix.visual.simulate_input("  Trimmed Name  ");
    press_key(&mut fix, "enter");
    with_main(&mut fix.visual, fix.window, |view, window, cx| {
        window.focus(view.root_focus(), cx);
    });
    draw_frames(&mut fix.visual);
    let calls = fix.rename_call.snapshot();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].1.title, "Trimmed Name");

    start_rename(&mut fix, THREAD_TWO, RenameTarget::SidebarRow);
    fix.visual.simulate_input("Ignored");
    press_key(&mut fix, "escape");
    assert_eq!(fix.rename_call.snapshot().len(), 1);
}

#[gpui::test]
fn b20_ime_and_deactivate_keep_open_and_blur_commits(cx: &mut TestAppContext) {
    let mut fix = open_fixture(cx, "rename-ime-blur", default_rows());
    start_rename(&mut fix, THREAD_TWO, RenameTarget::SidebarRow);
    with_main(&mut fix.visual, fix.window, |view, window, cx| {
        let field = view.thread_rename_field().expect("rename field");
        field.update(cx, |field, cx| {
            field.replace_and_mark_text_in_range(None, "か", None, window, cx);
        });
    });
    draw_frames(&mut fix.visual);
    press_key(&mut fix, "enter");
    assert!(rename_open(&mut fix));
    assert_eq!(fix.rename_call.snapshot().len(), 0);
    fix.visual.deactivate_window();
    draw_frames(&mut fix.visual);
    assert!(rename_open(&mut fix));
    support::activate(&mut fix.visual);
    with_main(&mut fix.visual, fix.window, |view, window, cx| {
        let field = view.thread_rename_field().expect("rename field");
        field.update(cx, |field, cx| {
            field.unmark_text(window, cx);
            field.focus(window, cx);
        });
    });
    draw_frames(&mut fix.visual);
    fix.visual.simulate_input("Blur Saved");
    with_main(&mut fix.visual, fix.window, |view, window, cx| {
        window.focus(view.root_focus(), cx);
    });
    draw_frames(&mut fix.visual);
    let calls = fix.rename_call.snapshot();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].1.title, "かBlur Saved");
}

#[gpui::test]
fn b21_e1_e2_e14_blank_unchanged_and_disconnected_send_nothing(cx: &mut TestAppContext) {
    let mut fix = open_fixture(cx, "rename-validation", default_rows());
    start_rename(&mut fix, THREAD_ONE, RenameTarget::SidebarRow);
    fix.visual.simulate_input("   ");
    press_key(&mut fix, "enter");
    assert_eq!(fix.rename_call.snapshot().len(), 0);
    assert!(has_notice(&mut fix, RENAME_BLANK_NOTICE_ID));
    assert_eq!(
        title_in_catalog(&mut fix, THREAD_ONE).as_deref(),
        Some(TITLE_ONE)
    );

    start_rename(&mut fix, THREAD_ONE, RenameTarget::SidebarRow);
    fix.visual.simulate_input(&format!("  {TITLE_ONE}  "));
    press_key(&mut fix, "enter");
    assert_eq!(fix.rename_call.snapshot().len(), 0);

    with_main(&mut fix.visual, fix.window, |view, window, cx| {
        set_connection(view, ConnectionState::Reconnecting, cx);
        view.start_thread_rename(THREAD_ONE, RenameTarget::SidebarRow, window, cx);
    });
    draw_frames(&mut fix.visual);
    fix.visual.simulate_input("Offline Edit");
    press_key(&mut fix, "enter");
    assert_eq!(fix.rename_call.snapshot().len(), 0);
    assert!(has_notice(&mut fix, RENAME_DISCONNECTED_NOTICE_ID));
}

#[gpui::test]
fn b22_a14_updates_reorder_and_remote_delete_handle_field(cx: &mut TestAppContext) {
    let mut fix = open_fixture(cx, "rename-updates", default_rows());
    start_rename(&mut fix, THREAD_ONE, RenameTarget::SidebarRow);
    fix.visual.simulate_input("My Draft");
    draw_frames(&mut fix.visual);

    with_main(&mut fix.visual, fix.window, |view, _, cx| {
        let rows = vec![
            thread_row(THREAD_TWO, TITLE_TWO, -500),
            thread_row(THREAD_ONE, "Remote Title", -5_000),
        ];
        view.apply_catalog_data(live_catalog(rows), cx);
    });
    draw_frames(&mut fix.visual);
    assert!(rename_open(&mut fix));
    assert_eq!(rename_value(&mut fix), "My Draft");

    with_main(&mut fix.visual, fix.window, |view, _, cx| {
        let rows = vec![thread_row(THREAD_TWO, TITLE_TWO, -500)];
        view.apply_catalog_data(live_catalog(rows), cx);
    });
    draw_frames(&mut fix.visual);
    assert!(!rename_open(&mut fix));
}

#[gpui::test]
fn b23_a15_a16_in_flight_warns_and_failure_shows_copyable_error(cx: &mut TestAppContext) {
    let mut fix = open_fixture(cx, "rename-in-flight-fail", default_rows());
    start_rename(&mut fix, THREAD_TWO, RenameTarget::SidebarRow);
    fix.visual.simulate_input("First");
    press_key(&mut fix, "enter");
    let command_id = fix.rename_call.snapshot()[0].0.clone();

    start_rename(&mut fix, THREAD_TWO, RenameTarget::SidebarRow);
    assert!(has_notice(&mut fix, RENAME_IN_FLIGHT_NOTICE_ID));

    let error = ClientError::server(ErrorPayload::new(ErrorTag::Conflict, "conflict"));
    let expected = raktar_app::thread_actions_texts::thread_action_error_reason(&error, true);
    send_rename_result(&mut fix, command_id, Err(error));
    assert!(has_notice(&mut fix, RENAME_FAILED_NOTICE_PREFIX));
    assert_eq!(
        title_in_catalog(&mut fix, THREAD_TWO).as_deref(),
        Some(TITLE_TWO)
    );
    let copy = support::bounds_of(&mut fix.visual, NOTICE_REASON_COPY_ID).expect("reason copy");
    assert!(support::a11y_tree(&mut fix.visual).contains(COPY_REASON_ARIA_LABEL));
    click_at(&mut fix.visual, copy.center(), MouseButton::Left, 1);
    assert_eq!(
        fix.visual.read_from_clipboard().and_then(|i| i.text()),
        Some(expected)
    );
}

#[gpui::test]
fn b20_scrolling_long_list_keeps_field_open_and_preserves_draft(cx: &mut TestAppContext) {
    let mut fix = open_fixture(cx, "rename-scroll-out", long_rows());
    start_rename(&mut fix, "t-00", RenameTarget::SidebarRow);
    fix.visual.simulate_input("Scroll Draft");
    draw_frames(&mut fix.visual);

    scroll_sidebar(&mut fix.visual, SCROLL_DOWN_DELTA);
    assert!(support::bounds_of(&mut fix.visual, &thread_row_id("t-00")).is_none());
    assert!(rename_open(&mut fix));
    assert_eq!(rename_value(&mut fix), "Scroll Draft");
    assert_eq!(fix.rename_call.snapshot().len(), 0);

    scroll_sidebar(&mut fix.visual, SCROLL_UP_DELTA);
    assert!(rename_open(&mut fix));
    assert_eq!(rename_value(&mut fix), "Scroll Draft");
}

#[gpui::test]
fn spec_11_b1_b2_b3_top_bar_update_enter_escape_and_non_button_blur(cx: &mut TestAppContext) {
    let mut fix = open_fixture(cx, "top-bar-rename", default_rows());
    open_thread_route(&mut fix, THREAD_ONE, TITLE_ONE);
    with_main(&mut fix.visual, fix.window, |view, _, cx| {
        let data = thread_data(THREAD_ONE, ThreadPhase::Live, Some("Live Title"));
        view.apply_thread_data(Some(data), cx);
    });
    draw_frames(&mut fix.visual);
    assert!(support::a11y_tree(&mut fix.visual).contains("Live Title"));
    let pos = top_bar_title_center(&mut fix);
    double_click_at(&mut fix.visual, pos);
    assert!(support::bounds_of(&mut fix.visual, TOP_BAR_RENAME_FIELD_ID).is_some());
    let expected = Some((Position::new(0, 0), Position::new(0, "Live Title".len())));
    assert_eq!(rename_selection(&mut fix), expected);
    fix.visual.simulate_input("Renamed Top");
    press_key(&mut fix, "enter");
    let calls = fix.rename_call.snapshot();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].1.title, "Renamed Top");
    send_rename_result(
        &mut fix,
        calls[0].0.clone(),
        Ok(RenameThreadReply { cursor: 10 }),
    );
    fix.rename_call.calls.lock().expect("rename calls").clear();
    let pos = top_bar_title_center(&mut fix);
    double_click_at(&mut fix.visual, pos);
    fix.visual.simulate_input("Cancelled Top");
    press_key(&mut fix, "escape");
    assert_eq!(fix.rename_call.snapshot().len(), 0);
    let pos = top_bar_title_center(&mut fix);
    double_click_at(&mut fix.visual, pos);
    fix.visual.simulate_input("Blur Non Button");
    with_main(&mut fix.visual, fix.window, |view, window, cx| {
        let comp = view.composer_view().expect("composer");
        let handle = comp.read_with(cx, |c, cx| c.focus_handle(cx));
        window.focus(&handle, cx);
    });
    draw_frames(&mut fix.visual);
    assert_eq!(fix.rename_call.snapshot()[0].1.title, "Blur Non Button");
}

#[gpui::test]
fn spec_11_b3_top_bar_button_blur_cancels_without_sending(cx: &mut TestAppContext) {
    let mut fix = open_fixture(cx, "top-bar-button-blur", default_rows());
    open_thread_route(&mut fix, THREAD_ONE, TITLE_ONE);

    let pos = top_bar_title_center(&mut fix);
    double_click_at(&mut fix.visual, pos);
    fix.visual.simulate_input("Tab To Button");
    press_key(&mut fix, "tab");
    assert!(!rename_open(&mut fix));
    assert_eq!(fix.rename_call.snapshot().len(), 0);

    let pos = top_bar_title_center(&mut fix);
    double_click_at(&mut fix.visual, pos);
    fix.visual.simulate_input("Click Button");
    let settings_pos = support::bounds_of(&mut fix.visual, SIDEBAR_SETTINGS_ID)
        .expect("settings button")
        .center();
    click_at(&mut fix.visual, settings_pos, MouseButton::Left, 1);
    assert!(!rename_open(&mut fix));
    assert_eq!(fix.rename_call.snapshot().len(), 0);
}

#[gpui::test]
fn spec_11_b4_to_b6_top_bar_validation_scope_and_failure(cx: &mut TestAppContext) {
    let mut fix = open_fixture(cx, "top-bar-rules", default_rows());
    open_thread_route(&mut fix, THREAD_ONE, TITLE_ONE);
    let pos = top_bar_title_center(&mut fix);

    double_click_at(&mut fix.visual, pos);
    fix.visual.simulate_input("   ");
    press_key(&mut fix, "enter");
    assert!(has_notice(&mut fix, RENAME_BLANK_NOTICE_ID));

    double_click_at(&mut fix.visual, pos);
    fix.visual.simulate_input(TITLE_ONE);
    press_key(&mut fix, "enter");
    assert_eq!(fix.rename_call.snapshot().len(), 0);

    double_click_at(&mut fix.visual, pos);
    fix.visual.simulate_input("Will Fail");
    press_key(&mut fix, "enter");
    let command_id = fix.rename_call.snapshot()[0].0.clone();
    let error = ClientError::server(ErrorPayload::new(ErrorTag::Unavailable, "unavailable"));
    send_rename_result(&mut fix, command_id, Err(error));
    assert_eq!(
        title_in_catalog(&mut fix, THREAD_ONE).as_deref(),
        Some(TITLE_ONE)
    );
    assert!(has_notice(&mut fix, RENAME_FAILED_NOTICE_PREFIX));
    with_main(&mut fix.visual, fix.window, |v, w, cx| {
        v.set_state_operate(false, w, cx)
    });
    draw_frames(&mut fix.visual);
    double_click_at(&mut fix.visual, pos);
    assert!(!rename_open(&mut fix));
}
