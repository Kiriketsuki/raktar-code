//! GPUI window integration tests for thread delete, confirmation dialog and saved text cleanup.
//! Covers spec 09 B24 to B29, E6 to E12, E14, spec 08 B37 and spec 14 B166.

mod support;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, Context, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, Point,
    TestAppContext, VisualTestContext,
};
use jiff::Timestamp;
use raktar_app::catalog_data::{CatalogData, PresentedRunRow, ProjectRow, ThreadData, ThreadRow};
use raktar_app::control_look::install_focus_origin;
use raktar_app::local_connection::LocalConnectionView;
use raktar_app::local_state::{SavedThreadTexts, ThreadTextEntry, ThreadTextKey};
use raktar_app::main_window::{AppRuntime, MainWindow, open_main_window};
use raktar_app::notice_copy_rule::COPY_REASON_ARIA_LABEL;
use raktar_app::preferences::DevicePreferences;
use raktar_app::route_view::Route;
use raktar_app::row_menu_model::{ROW_MENU_DELETE_INDEX, row_menu_entries};
use raktar_app::shell_runner::{ShellEvent, ShellHandle, ShellSnapshot};
use raktar_app::sidebar_discard_host::{SIDEBAR_DISCARD_UNDO_ID, thread_discard_id};
use raktar_app::storage::{FileStateStore, LocalStateStore};
use raktar_app::theme::Theme;
use raktar_app::thread_actions_texts::{
    DELETE_DISCONNECTED_NOTICE_ID, DELETE_FAILED_NOTICE_PREFIX, DELETE_NAVIGATION_FAILED_NOTICE_ID,
    NO_OPERATE_SCOPE_REASON, thread_action_error_reason,
};
use raktar_app::thread_delete_host::DeleteThreadCall;
use raktar_app::thread_list_view::thread_row_id;
use raktar_app::thread_rename_host::SIDEBAR_RENAME_FIELD_ID;
use raktar_app::thread_rename_model::RenameTarget;
use raktar_app::window_placement::{Placement, PlacementTracker};
use raktar_client::{
    CatalogPhase, ClientError, ConnectionState, DeleteThreadInput, DeleteThreadReply, ThreadPhase,
};
use raktar_wire::{ErrorPayload, ErrorTag};
use serde_json::Value;
use support::composer::{TempDir, with_main_view as with_main};

const ENVIRONMENT_ID: &str = "env-1";
const PROJECT_ID: &str = "p1";
const PROJECT_TITLE: &str = "Harbor Notes";
const T_OLDEST: &str = "t-oldest";
const T_MIDDLE: &str = "t-middle";
const T_NEWEST: &str = "t-newest";
const T_FOURTH: &str = "t-fourth";
const TITLE_OLDEST: &str = "Oldest Thread";
const TITLE_MIDDLE: &str = "Middle Thread";
const TITLE_NEWEST: &str = "Newest Thread";
const MENU_ENTRY_DELETE_ID: &str = "menu-entry-1";
const DIALOG_ID: &str = "shared-dialog";
const DIALOG_CANCEL_ID: &str = "dialog-cancel";
const DIALOG_CONFIRM_ID: &str = "dialog-confirm";
const EMPTY_NOTE_ID: &str = "sidebar-empty-note";
const NOTICE_REASON_COPY_ID: &str = "notice-reason-copy-0";
const WINDOW_WIDTH: i32 = 1100;
const WINDOW_HEIGHT: i32 = 700;
const ZERO: Duration = Duration::ZERO;
const DRAW_FRAMES: usize = 3;
const STATE_WRITE_TIMEOUT: Duration = Duration::from_secs(5);
const STATE_WRITE_STEP: Duration = Duration::from_millis(5);

#[derive(Default)]
struct RecordingDeleteCall {
    calls: Mutex<Vec<(String, DeleteThreadInput)>>,
}

impl RecordingDeleteCall {
    fn snapshot(&self) -> Vec<(String, DeleteThreadInput)> {
        self.calls.lock().expect("delete calls").clone()
    }

    fn len(&self) -> usize {
        self.calls.lock().expect("delete calls").len()
    }
}

impl DeleteThreadCall for RecordingDeleteCall {
    fn start_delete_thread(&self, command_id: String, input: DeleteThreadInput) {
        self.calls
            .lock()
            .expect("delete calls")
            .push((command_id, input));
    }
}

struct Fixture {
    dir: TempDir,
    window: AnyWindowHandle,
    visual: VisualTestContext,
    delete_call: Arc<RecordingDeleteCall>,
}

fn draw_frames(visual: &mut VisualTestContext) {
    for _ in 0..DRAW_FRAMES {
        support::draw(visual);
    }
}

fn wait_state_writes_settled(fix: &mut Fixture) {
    let deadline = Instant::now() + STATE_WRITE_TIMEOUT;
    loop {
        let pending = with_main(&mut fix.visual, fix.window, |view, _, cx| {
            view.poll_state_writes_due(cx);
            view.state_writes_pending(cx)
        });
        fix.visual.run_until_parked();
        if !pending {
            draw_frames(&mut fix.visual);
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for state writes to settle"
        );
        std::thread::sleep(STATE_WRITE_STEP);
    }
}

fn focused_id(visual: &mut VisualTestContext) -> Option<String> {
    let tree = support::a11y_tree(visual);
    let root: Value = serde_json::from_str(&tree).ok()?;
    let key = root.get("gpui_focus")?.as_str()?;
    root.get("nodes")?
        .get(key)?
        .get("element_id")?
        .as_str()
        .map(support::normalize_element_id)
        .map(str::to_string)
}

fn ts(value: &str) -> Timestamp {
    value.parse().expect("timestamp")
}

fn project() -> ProjectRow {
    ProjectRow {
        project_id: PROJECT_ID.to_string(),
        title: PROJECT_TITLE.to_string(),
        workspace_root: String::new(),
        updated_at: Some(ts("2027-01-01T00:00:00Z")),
    }
}

fn thread_row(id: &str, title: &str, created: &str, last_person: Option<&str>) -> ThreadRow {
    ThreadRow {
        thread_id: id.to_string(),
        project_id: PROJECT_ID.to_string(),
        title: title.to_string(),
        retired: false,
        created_at: Some(ts(created)),
        updated_at: Some(ts(created)),
        last_person_message_at: last_person.map(ts),
        ..ThreadRow::default()
    }
}

fn three_threads() -> Vec<ThreadRow> {
    vec![
        thread_row(
            T_OLDEST,
            TITLE_OLDEST,
            "2027-01-01T00:00:00Z",
            Some("2027-01-05T00:00:00Z"),
        ),
        thread_row(T_MIDDLE, TITLE_MIDDLE, "2027-01-02T00:00:00Z", None),
        thread_row(T_NEWEST, TITLE_NEWEST, "2027-01-03T00:00:00Z", None),
    ]
}

fn live_catalog(rows: Vec<ThreadRow>) -> CatalogData {
    CatalogData {
        phase: CatalogPhase::Live,
        projects: vec![project()].into(),
        threads: rows.into(),
    }
}

fn thread_route(thread_id: &str) -> Route {
    Route::Thread {
        environment_id: ENVIRONMENT_ID.to_string(),
        thread_id: thread_id.to_string(),
    }
}

fn thread_data(id: &str, phase: ThreadPhase, absent: bool) -> ThreadData {
    ThreadData {
        environment_id: Some(ENVIRONMENT_ID.to_string()),
        thread_id: id.to_string(),
        revision: 1,
        phase,
        has_projection: !absent && phase != ThreadPhase::Deleted,
        failure: None,
        absent,
        title: Some(format!("Title {id}")),
        note: None,
        projection: None,
        item_overrides: None,
    }
}

fn install_runtime(cx: &mut TestAppContext, store: FileStateStore) {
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
        let runtime = AppRuntime::new(
            None::<ShellHandle>,
            PlacementTracker::new(placement),
            Some(store),
            Instant::now(),
        );
        app.set_global(runtime);
    });
}

fn open_fixture(cx: &mut TestAppContext, name: &str, rows: Vec<ThreadRow>) -> Fixture {
    open_fixture_with(cx, name, rows, |_| {})
}

fn open_fixture_with(
    cx: &mut TestAppContext,
    name: &str,
    rows: Vec<ThreadRow>,
    prepare: impl FnOnce(&FileStateStore),
) -> Fixture {
    let dir = TempDir::new(name);
    let store = FileStateStore::new(dir.path());
    prepare(&store);
    install_runtime(cx, store);
    cx.update(open_main_window);
    cx.run_until_parked();
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    support::activate(&mut visual);
    let delete_call = Arc::new(RecordingDeleteCall::default());
    with_main(&mut visual, window, |view, _window, cx| {
        set_connection(view, ConnectionState::Connected, cx);
        view.welcome_start_without_agent(cx);
        view.set_delete_call(delete_call.clone());
        view.apply_catalog_data(live_catalog(rows), cx);
        view.poll_at(ZERO, cx);
    });
    draw_frames(&mut visual);
    Fixture {
        dir,
        window,
        visual,
        delete_call,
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

fn click_at(visual: &mut VisualTestContext, pos: Point<Pixels>, button: MouseButton, count: usize) {
    visual.simulate_event(MouseDownEvent {
        button,
        position: pos,
        modifiers: Modifiers::none(),
        click_count: count,
        first_mouse: false,
    });
    visual.simulate_event(MouseUpEvent {
        button,
        position: pos,
        modifiers: Modifiers::none(),
        click_count: count,
    });
    draw_frames(visual);
}

fn row_center(visual: &mut VisualTestContext, thread_id: &str) -> Point<Pixels> {
    let id = thread_row_id(thread_id);
    support::bounds_of(visual, &id)
        .unwrap_or_else(|| panic!("row bounds missing for {id}"))
        .center()
}

fn open_delete_from_menu(fix: &mut Fixture, thread_id: &str) {
    let pos = row_center(&mut fix.visual, thread_id);
    click_at(&mut fix.visual, pos, MouseButton::Right, 1);
    let delete_pos = support::bounds_of(&mut fix.visual, MENU_ENTRY_DELETE_ID)
        .expect("delete entry")
        .center();
    click_at(&mut fix.visual, delete_pos, MouseButton::Left, 1);
}

fn saved_unsent(fix: &Fixture, thread_id: &str) -> Option<String> {
    let key = ThreadTextKey::new(ENVIRONMENT_ID, thread_id);
    FileStateStore::new(fix.dir.path())
        .load_state()
        .thread_texts
        .unsent_text(&key)
        .map(str::to_string)
}

fn seed_unsent_texts(ids: &[&str]) -> SavedThreadTexts {
    let map = ids
        .iter()
        .map(|id| {
            let entry = ThreadTextEntry {
                text: format!("unsent-{id}"),
                message_id: None,
                notice_offered: false,
                sent_this_run: false,
            };
            ((*id).to_string(), vec![entry])
        })
        .collect();
    SavedThreadTexts {
        environments: BTreeMap::from([(ENVIRONMENT_ID.to_string(), map)]),
    }
}

fn open_route_with_data(fix: &mut Fixture, thread_id: &str) {
    with_main(&mut fix.visual, fix.window, |view, window, cx| {
        view.open_route(thread_route(thread_id), window, cx);
        let data = thread_data(thread_id, ThreadPhase::Live, false);
        view.apply_thread_data(Some(data), cx);
    });
    draw_frames(&mut fix.visual);
}

fn dialog_open(fix: &mut Fixture) -> bool {
    with_main(&mut fix.visual, fix.window, |v, _, cx| {
        v.is_delete_dialog_open(cx)
    })
}

fn current_route(fix: &mut Fixture) -> Route {
    with_main(&mut fix.visual, fix.window, |v, _, _| v.route().clone())
}

fn has_notice(fix: &mut Fixture, expected: &str) -> bool {
    with_main(&mut fix.visual, fix.window, |v, _, cx| v.notice_ids(cx))
        .iter()
        .any(|id| id == expected)
}

fn has_notice_prefix(fix: &mut Fixture, prefix: &str) -> bool {
    with_main(&mut fix.visual, fix.window, |v, _, cx| v.notice_ids(cx))
        .iter()
        .any(|id| id.starts_with(prefix))
}

fn press_key(fix: &mut Fixture, key: &'static str) {
    support::press(&mut fix.visual, key);
    draw_frames(&mut fix.visual);
}

fn send_delete_reply(
    fix: &mut Fixture,
    command_id: String,
    result: Result<DeleteThreadReply, ClientError>,
) {
    with_main(&mut fix.visual, fix.window, |view, _, cx| {
        let event = ShellEvent::DeleteThread { command_id, result };
        view.apply_shell_event(event, ZERO, cx);
    });
    draw_frames(&mut fix.visual);
}

fn apply_catalog(fix: &mut Fixture, data: CatalogData) {
    with_main(&mut fix.visual, fix.window, |view, _, cx| {
        view.apply_catalog_data(data, cx);
    });
    draw_frames(&mut fix.visual);
}

#[gpui::test]
fn b24_b25_e7_a17_delete_menu_scope_and_dialog_focus(cx: &mut TestAppContext) {
    assert!(row_menu_entries(true)[ROW_MENU_DELETE_INDEX].destructive);
    assert!(!row_menu_entries(false)[ROW_MENU_DELETE_INDEX].enabled);
    let mut fix = open_fixture(cx, "delete-confirm-dialog", three_threads());
    with_main(&mut fix.visual, fix.window, |v, w, cx| {
        v.set_state_operate(false, w, cx)
    });
    let pos = row_center(&mut fix.visual, T_NEWEST);
    click_at(&mut fix.visual, pos, MouseButton::Right, 1);
    assert!(support::a11y_tree(&mut fix.visual).contains(NO_OPERATE_SCOPE_REASON));
    press_key(&mut fix, "escape");
    with_main(&mut fix.visual, fix.window, |v, w, cx| {
        v.set_state_operate(true, w, cx)
    });
    open_delete_from_menu(&mut fix, T_NEWEST);
    assert!(dialog_open(&mut fix));
    assert_eq!(
        focused_id(&mut fix.visual).as_deref(),
        Some(DIALOG_CANCEL_ID)
    );
    let tree = support::a11y_tree(&mut fix.visual);
    assert!(tree.contains(DIALOG_ID) && tree.contains(TITLE_NEWEST));
    assert!(tree.contains("conversation history"));
    support::key_down(&mut fix.visual, "enter", true);
    support::key_up(&mut fix.visual, "enter");
    draw_frames(&mut fix.visual);
    assert!(dialog_open(&mut fix));
    assert_eq!(fix.delete_call.len(), 0);
    press_key(&mut fix, "enter");
    assert!(!dialog_open(&mut fix));
    assert_eq!(fix.delete_call.len(), 0);
}

#[gpui::test]
fn b25_e6_a18_cancel_escape_and_tab_confirm_flow(cx: &mut TestAppContext) {
    let mut fix = open_fixture(cx, "delete-dialog-buttons", three_threads());
    open_delete_from_menu(&mut fix, T_NEWEST);
    let cancel_pos = support::bounds_of(&mut fix.visual, DIALOG_CANCEL_ID)
        .expect("cancel button")
        .center();
    click_at(&mut fix.visual, cancel_pos, MouseButton::Left, 1);
    assert!(!dialog_open(&mut fix));
    assert_eq!(fix.delete_call.len(), 0);
    assert!(support::bounds_of(&mut fix.visual, &thread_row_id(T_NEWEST)).is_some());

    open_delete_from_menu(&mut fix, T_NEWEST);
    press_key(&mut fix, "escape");
    assert!(!dialog_open(&mut fix));
    assert_eq!(fix.delete_call.len(), 0);

    open_delete_from_menu(&mut fix, T_NEWEST);
    press_key(&mut fix, "tab");
    assert_eq!(
        focused_id(&mut fix.visual).as_deref(),
        Some(DIALOG_CONFIRM_ID)
    );
    support::key_down(&mut fix.visual, "enter", true);
    support::key_up(&mut fix.visual, "enter");
    draw_frames(&mut fix.visual);
    assert_eq!(fix.delete_call.len(), 0);

    press_key(&mut fix, "enter");
    let calls = fix.delete_call.snapshot();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].1.thread_id, T_NEWEST);
}

#[gpui::test]
fn b25_confirm_off_sends_delete_immediately_without_dialog(cx: &mut TestAppContext) {
    let mut fix = open_fixture(cx, "delete-confirm-off", three_threads());
    with_main(&mut fix.visual, fix.window, |v, _, _| {
        v.set_confirm_before_delete(false)
    });
    open_delete_from_menu(&mut fix, T_MIDDLE);
    assert!(!dialog_open(&mut fix));
    let calls = fix.delete_call.snapshot();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].1.thread_id, T_MIDDLE);
}

#[gpui::test]
fn b26_b28_e8_e14_a10_a19_a21_single_command_failure_and_offline(cx: &mut TestAppContext) {
    let mut fix = open_fixture(cx, "delete-single-and-fail", three_threads());
    with_main(&mut fix.visual, fix.window, |v, w, cx| {
        v.set_confirm_before_delete(false);
        v.request_thread_delete(T_MIDDLE, w, cx);
        v.request_thread_delete(T_MIDDLE, w, cx);
    });
    draw_frames(&mut fix.visual);
    assert_eq!(fix.delete_call.len(), 1);
    assert!(support::bounds_of(&mut fix.visual, &thread_row_id(T_MIDDLE)).is_some());

    let cmd_id = fix.delete_call.snapshot()[0].0.clone();
    let error = ClientError::server(ErrorPayload::new(ErrorTag::Conflict, "conflict"));
    let expected = thread_action_error_reason(&error, false);
    send_delete_reply(&mut fix, cmd_id, Err(error));
    assert!(has_notice_prefix(&mut fix, DELETE_FAILED_NOTICE_PREFIX));
    let copy = support::bounds_of(&mut fix.visual, NOTICE_REASON_COPY_ID).expect("reason copy");
    assert!(support::a11y_tree(&mut fix.visual).contains(COPY_REASON_ARIA_LABEL));
    click_at(&mut fix.visual, copy.center(), MouseButton::Left, 1);
    assert_eq!(
        fix.visual
            .read_from_clipboard()
            .and_then(|item| item.text()),
        Some(expected)
    );
    assert!(support::bounds_of(&mut fix.visual, &thread_row_id(T_MIDDLE)).is_some());

    with_main(&mut fix.visual, fix.window, |v, w, cx| {
        set_connection(v, ConnectionState::Reconnecting, cx);
        v.request_thread_delete(T_OLDEST, w, cx);
    });
    draw_frames(&mut fix.visual);
    assert_eq!(fix.delete_call.len(), 1);
    assert!(has_notice(&mut fix, DELETE_DISCONNECTED_NOTICE_ID));
}

#[gpui::test]
fn b27_e9_a20_open_newest_delete_picks_latest_person_and_replaces(cx: &mut TestAppContext) {
    let mut fix = open_fixture(cx, "delete-fallback-route", three_threads());
    open_route_with_data(&mut fix, T_MIDDLE);
    open_route_with_data(&mut fix, T_NEWEST);
    let history_before = with_main(&mut fix.visual, fix.window, |v, _, _| {
        v.route_history().entries().len()
    });
    with_main(&mut fix.visual, fix.window, |v, w, cx| {
        v.set_confirm_before_delete(false);
        v.request_thread_delete(T_NEWEST, w, cx);
    });
    draw_frames(&mut fix.visual);
    let cmd_id = fix.delete_call.snapshot()[0].0.clone();
    send_delete_reply(&mut fix, cmd_id, Ok(DeleteThreadReply { cursor: 5 }));
    apply_catalog(&mut fix, live_catalog(three_threads()[..2].to_vec()));

    let (route, history_len, has_deleted) = with_main(&mut fix.visual, fix.window, |v, _, _| {
        let entries = v.route_history().entries();
        let gone = entries.iter().any(|r| r.thread_id() == Some(T_NEWEST));
        (v.route().clone(), entries.len(), gone)
    });
    assert_eq!(route, thread_route(T_OLDEST));
    assert_eq!(history_len, history_before);
    assert!(!has_deleted);
}

#[gpui::test]
fn b27_catalog_before_reply_opens_fallback_and_ignores_late_error(cx: &mut TestAppContext) {
    let mut fix = open_fixture(cx, "delete-catalog-first", three_threads());
    open_route_with_data(&mut fix, T_NEWEST);
    with_main(&mut fix.visual, fix.window, |v, w, cx| {
        v.set_confirm_before_delete(false);
        v.request_thread_delete(T_NEWEST, w, cx);
    });
    draw_frames(&mut fix.visual);
    let cmd_id = fix.delete_call.snapshot()[0].0.clone();
    apply_catalog(&mut fix, live_catalog(three_threads()[..2].to_vec()));
    assert_eq!(current_route(&mut fix), thread_route(T_OLDEST));

    send_delete_reply(
        &mut fix,
        cmd_id,
        Err(ClientError::runtime("connection lost")),
    );
    assert_eq!(current_route(&mut fix), thread_route(T_OLDEST));
    assert!(!has_notice_prefix(&mut fix, DELETE_FAILED_NOTICE_PREFIX));
}

#[gpui::test]
fn b27_non_open_or_navigated_away_delete_changes_no_route(cx: &mut TestAppContext) {
    let mut fix = open_fixture(cx, "delete-no-route-change", three_threads());
    open_route_with_data(&mut fix, T_OLDEST);
    with_main(&mut fix.visual, fix.window, |v, w, cx| {
        v.set_confirm_before_delete(false);
        v.request_thread_delete(T_MIDDLE, w, cx);
    });
    let first_cmd = fix.delete_call.snapshot()[0].0.clone();
    send_delete_reply(&mut fix, first_cmd, Ok(DeleteThreadReply { cursor: 1 }));
    assert_eq!(current_route(&mut fix), thread_route(T_OLDEST));

    open_route_with_data(&mut fix, T_NEWEST);
    with_main(&mut fix.visual, fix.window, |v, w, cx| {
        v.request_thread_delete(T_NEWEST, w, cx);
        v.open_route(thread_route(T_OLDEST), w, cx);
    });
    let second_cmd = fix.delete_call.snapshot()[1].0.clone();
    send_delete_reply(&mut fix, second_cmd, Ok(DeleteThreadReply { cursor: 2 }));
    assert_eq!(current_route(&mut fix), thread_route(T_OLDEST));
}

#[gpui::test]
fn b27_e12_navigation_failure_shows_error_and_keeps_deleted(cx: &mut TestAppContext) {
    let seeded = seed_unsent_texts(&[T_NEWEST]);
    let mut rows = three_threads();
    rows[2].presented_run = Some(PresentedRunRow {
        run_id: "r-fail".to_string(),
        status: "failed".to_string(),
        ..PresentedRunRow::default()
    });
    let mut fix = open_fixture_with(cx, "delete-nav-error", rows, move |store| {
        store.save_thread_texts(&seeded).expect("seed thread texts");
    });
    assert_eq!(
        saved_unsent(&fix, T_NEWEST).as_deref(),
        Some("unsent-t-newest")
    );
    open_route_with_data(&mut fix, T_NEWEST);
    assert!(with_main(&mut fix.visual, fix.window, |v, _, _| v
        .run_failure_notice()
        .is_some()));
    with_main(&mut fix.visual, fix.window, |v, w, cx| {
        v.set_confirm_before_delete(false);
        v.set_next_delete_navigation_error(Some("route failed".to_string()));
        v.request_thread_delete(T_NEWEST, w, cx);
    });
    let cmd_id = fix.delete_call.snapshot()[0].0.clone();
    let mut remaining = three_threads()[..2].to_vec();
    remaining[0].title = "Oldest Updated".to_string();
    apply_catalog(&mut fix, live_catalog(remaining));
    send_delete_reply(&mut fix, cmd_id, Ok(DeleteThreadReply { cursor: 3 }));
    wait_state_writes_settled(&mut fix);
    assert!(has_notice(&mut fix, DELETE_NAVIGATION_FAILED_NOTICE_ID));
    assert!(support::bounds_of(&mut fix.visual, &thread_row_id(T_NEWEST)).is_none());
    let (phase, deleted_missing, oldest_title, failure_notice) =
        with_main(&mut fix.visual, fix.window, |v, _, _| {
            let cat = v.route_view().catalog();
            (
                cat.phase,
                cat.thread(T_NEWEST).is_none(),
                cat.thread(T_OLDEST).map(|row| row.title.clone()),
                v.run_failure_notice().is_some(),
            )
        });
    assert_eq!(phase, CatalogPhase::Live);
    assert!(deleted_missing && !failure_notice);
    assert_eq!(oldest_title.as_deref(), Some("Oldest Updated"));
    assert_eq!(saved_unsent(&fix, T_NEWEST), None);
}

#[gpui::test]
fn b27_e10_deleting_last_thread_opens_home_and_empty_note(cx: &mut TestAppContext) {
    let only = vec![thread_row(
        T_OLDEST,
        TITLE_OLDEST,
        "2027-01-01T00:00:00Z",
        None,
    )];
    let mut fix = open_fixture(cx, "delete-last-thread", only);
    open_route_with_data(&mut fix, T_OLDEST);
    with_main(&mut fix.visual, fix.window, |v, w, cx| {
        v.set_confirm_before_delete(false);
        v.request_thread_delete(T_OLDEST, w, cx);
    });
    let cmd_id = fix.delete_call.snapshot()[0].0.clone();
    send_delete_reply(&mut fix, cmd_id, Ok(DeleteThreadReply { cursor: 4 }));
    apply_catalog(&mut fix, live_catalog(Vec::new()));
    let route = current_route(&mut fix);
    assert!(
        matches!(route, Route::Home | Route::Draft { .. }),
        "expected home or auto-opened project draft, got {route:?}"
    );
    assert!(support::a11y_tree(&mut fix.visual).contains(EMPTY_NOTE_ID));
}

#[gpui::test]
fn b29_e11_a22_08_b37_remote_delete_listed_and_open_returns_home(cx: &mut TestAppContext) {
    let mut fix = open_fixture(cx, "delete-remote", three_threads());
    open_route_with_data(&mut fix, T_NEWEST);
    let rows = three_threads();
    apply_catalog(
        &mut fix,
        live_catalog(vec![rows[0].clone(), rows[2].clone()]),
    );
    assert!(support::bounds_of(&mut fix.visual, &thread_row_id(T_MIDDLE)).is_none());
    assert_eq!(current_route(&mut fix), thread_route(T_NEWEST));

    apply_catalog(&mut fix, live_catalog(vec![rows[0].clone()]));
    with_main(&mut fix.visual, fix.window, |v, _, cx| {
        v.apply_thread_data(Some(thread_data(T_NEWEST, ThreadPhase::Deleted, false)), cx);
    });
    draw_frames(&mut fix.visual);
    let route = current_route(&mut fix);
    assert!(
        matches!(route, Route::Home | Route::Draft { .. }),
        "remote delete must return home (or its project draft), not next thread: {route:?}"
    );
    assert_eq!(route.thread_id(), None);
}

#[gpui::test]
fn spec_14_b166_saved_unsent_text_cleared_on_live_or_deleted_only(cx: &mut TestAppContext) {
    let mut rows = three_threads();
    rows.push(thread_row(T_FOURTH, "Fourth", "2027-01-04T00:00:00Z", None));
    let seeded = seed_unsent_texts(&[T_OLDEST, T_MIDDLE, T_NEWEST, T_FOURTH]);
    let held_rows = rows[1..].to_vec();
    let mut fix = open_fixture_with(cx, "delete-saved-text", rows, move |store| {
        store.save_thread_texts(&seeded).expect("seed thread texts");
    });
    let held = CatalogData {
        phase: CatalogPhase::Held,
        projects: vec![project()].into(),
        threads: held_rows.into(),
    };
    with_main(&mut fix.visual, fix.window, |view, window, cx| {
        view.apply_catalog_data(held, cx);
        view.open_route(thread_route(T_MIDDLE), window, cx);
        let absent = thread_data(T_MIDDLE, ThreadPhase::Synchronizing, true);
        view.apply_thread_data(Some(absent), cx);
        view.open_route(thread_route(T_NEWEST), window, cx);
        let deleted = thread_data(T_NEWEST, ThreadPhase::Deleted, false);
        view.apply_thread_data(Some(deleted), cx);
        view.apply_catalog_data(live_catalog(three_threads()), cx);
    });
    wait_state_writes_settled(&mut fix);
    assert_eq!(
        saved_unsent(&fix, T_OLDEST).as_deref(),
        Some("unsent-t-oldest")
    );
    assert_eq!(
        saved_unsent(&fix, T_MIDDLE).as_deref(),
        Some("unsent-t-middle")
    );
    assert_eq!(saved_unsent(&fix, T_NEWEST), None);
    assert_eq!(
        saved_unsent(&fix, T_FOURTH).as_deref(),
        Some("unsent-t-fourth")
    );
    with_main(&mut fix.visual, fix.window, |view, _, cx| {
        view.apply_catalog_threads_deleted(&[T_FOURTH.to_string()], cx);
    });
    wait_state_writes_settled(&mut fix);
    assert_eq!(saved_unsent(&fix, T_FOURTH), None);
}

#[gpui::test]
fn pr622_discard_control_right_click_rename_hiding_undo_prune_and_focus(cx: &mut TestAppContext) {
    let seeded = seed_unsent_texts(&[T_MIDDLE]);
    let mut fix = open_fixture_with(cx, "delete-pr622", three_threads(), move |store| {
        store.save_thread_texts(&seeded).expect("seed thread texts");
    });
    with_main(&mut fix.visual, fix.window, |v, w, cx| {
        let handle = v.thread_row_focus_handle(T_MIDDLE).expect("row handle");
        w.focus(&handle, cx);
    });
    draw_frames(&mut fix.visual);
    let discard_id = thread_discard_id(T_MIDDLE);
    let discard_pos = support::bounds_of(&mut fix.visual, &discard_id)
        .expect("discard button visible on focused draft row")
        .center();
    click_at(&mut fix.visual, discard_pos, MouseButton::Right, 1);
    assert!(with_main(&mut fix.visual, fix.window, |v, _, _| {
        v.is_row_menu_open()
    }));
    press_key(&mut fix, "escape");

    with_main(&mut fix.visual, fix.window, |v, w, cx| {
        v.start_thread_rename(T_MIDDLE, RenameTarget::SidebarRow, w, cx);
    });
    draw_frames(&mut fix.visual);
    assert!(support::bounds_of(&mut fix.visual, SIDEBAR_RENAME_FIELD_ID).is_some());
    assert!(support::bounds_of(&mut fix.visual, &discard_id).is_none());
    press_key(&mut fix, "escape");

    let discard_pos = support::bounds_of(&mut fix.visual, &discard_id)
        .expect("discard button returns after rename closes")
        .center();
    click_at(&mut fix.visual, discard_pos, MouseButton::Left, 1);
    assert!(support::bounds_of(&mut fix.visual, SIDEBAR_DISCARD_UNDO_ID).is_some());

    with_main(&mut fix.visual, fix.window, |v, w, cx| {
        v.set_confirm_before_delete(false);
        v.request_thread_delete(T_MIDDLE, w, cx);
    });
    draw_frames(&mut fix.visual);
    let cmd_id = fix.delete_call.snapshot()[0].0.clone();
    let remaining = vec![three_threads()[0].clone(), three_threads()[2].clone()];
    apply_catalog(&mut fix, live_catalog(remaining));
    send_delete_reply(&mut fix, cmd_id, Ok(DeleteThreadReply { cursor: 9 }));
    assert!(support::bounds_of(&mut fix.visual, SIDEBAR_DISCARD_UNDO_ID).is_none());
    assert_eq!(
        focused_id(&mut fix.visual).as_deref(),
        Some(thread_row_id(T_OLDEST).as_str())
    );
}
