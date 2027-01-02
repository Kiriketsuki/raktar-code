mod support;

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, AppContext, Bounds, Context, FocusHandle, Hsla, Modifiers, Pixels,
    TestAppContext, VisualTestContext, Window, rgb,
};
use raktar_app::add_step;
use raktar_app::add_step_view::{
    ADD_STEP_ADD_ID, ADD_STEP_BACK_ID, ADD_STEP_FOLDER_ID, ADD_STEP_ROOT_ID,
};
use raktar_app::catalog_data::{CatalogData, ProjectRow, ThreadRow};
use raktar_app::control_look::focus_mark_visible;
use raktar_app::control_look_rule::ControlKind;
use raktar_app::environment_bindings::KeyboardBindings;
use raktar_app::environment_data::EnvironmentViewData;
use raktar_app::environment_parts::{EnvironmentParts, LocalAgentSettings};
use raktar_app::home_view::HOME_ADD_CONTROL_ID;
use raktar_app::local_connection::LocalConnectionView;
use raktar_app::main_window::{AppRuntime, MainWindow, open_main_window};
use raktar_app::shell_runner::{ShellEvent, ShellHandle, ShellSnapshot};
use raktar_app::sidebar_view::{SIDEBAR_LIST_ID, SIDEBAR_SETTINGS_ID, SIDEBAR_TOGGLE_ID};
use raktar_app::storage::FileStateStore;
use raktar_app::theme::{LIGHT_PALETTE, Palette, Theme};
use raktar_app::thread_list_view::thread_row_id;
use raktar_app::welcome_gate_view::{
    WELCOME_OPEN_PROVIDERS_ID, WELCOME_START_PRIMARY_ID, WELCOME_START_WITHOUT_AGENT_ID,
};
use raktar_app::window_placement::{Placement, PlacementTracker};
use raktar_client::{CatalogPhase, ConnectionState, ConnectionUpdate};
use serde_json::{Value, json};

static NEXT_ID: AtomicU64 = AtomicU64::new(0);
const IDENTITY: &str = "env-keys-frame";
const PLACE_TOLERANCE: f32 = 1.0;
const QUAD_TOLERANCE: f32 = 2.0;
const COLOR_TOLERANCE: f32 = 0.01;
const MIN_BORDER_ALPHA: f32 = 0.9;
const DEFAULT_WIDTH: i32 = 1100;
const DEFAULT_HEIGHT: i32 = 720;
const SHORT_WINDOW_HEIGHT: i32 = 420;
const MANY_THREADS_COUNT: usize = 40;
const ZERO: Duration = Duration::ZERO;

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-app-keys-frame-{name}-{}-{id}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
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
    change: impl FnOnce(&mut MainWindow, &mut Window, &mut Context<MainWindow>) -> R,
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

fn open_window(
    cx: &mut TestAppContext,
    name: &str,
    width: i32,
    height: i32,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let dir = TempDir::new(name);
    let store = FileStateStore::new(dir.path.clone());
    let placement = Placement {
        x: 0,
        y: 0,
        width,
        height,
        maximized: false,
    };
    cx.update(|app| {
        app.set_global(Theme::light());
        app.set_global(AppRuntime::new(
            None::<ShellHandle>,
            PlacementTracker::new(placement),
            Some(store),
            Instant::now(),
        ));
        open_main_window(app);
    });
    cx.run_until_parked();
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    support::activate(&mut visual);
    support::draw(&mut visual);
    (dir, window, visual)
}

fn connected_snapshot() -> ShellEvent {
    let view = LocalConnectionView::initial().apply_update(ConnectionUpdate {
        state: ConnectionState::Connected,
        failure: None,
        retry_delay: None,
        identity: Some(IDENTITY.to_string()),
        address_generation: 0,
    });
    ShellEvent::Snapshot(ShellSnapshot {
        view,
        server_ready: true,
        readiness_seen: true,
    })
}

fn empty_catalog() -> CatalogData {
    CatalogData {
        phase: CatalogPhase::Live,
        projects: Vec::new().into(),
        threads: Vec::new().into(),
    }
}

fn checking_environment() -> EnvironmentViewData {
    let record: Value = json!({
        "provider_id": "local-acp",
        "status": "warning",
        "found": false,
        "version": null,
        "sign_in_status": "unknown",
        "message": null,
        "checked_at": "2027-01-01T00:00:00Z",
        "models": [{"id": "default", "name": "Default", "default_flag": true}]
    });
    let parts = EnvironmentParts {
        environment_profile: Arc::new(json!({
            "environment_identity": IDENTITY,
            "display_name": "Workstation",
            "platform": {"os": "windows", "architecture": "x86_64"},
            "server_version": env!("CARGO_PKG_VERSION"),
            "protocol_version": 1
        })),
        server_settings: Arc::new(json!({"display_name": "Workstation"})),
        keyboard_bindings: Arc::new(KeyboardBindings {
            effective: Vec::new(),
            problems: Vec::new(),
        }),
        provider_records: Arc::new(json!([record])),
        local_agent_settings: Arc::new(vec![LocalAgentSettings {
            provider_id: "local-acp".to_string(),
            enabled: true,
            display_name: Some("Agent".to_string()),
            executable: String::new(),
            arguments: Vec::new(),
            environment_variables: Vec::new(),
        }]),
        startup_report: Arc::new(Some(
            json!({"start_folder": "/work", "start_folder_name": "work"}),
        )),
    };
    EnvironmentViewData::Live(Arc::new(parts))
}

fn open_empty_home(
    cx: &mut TestAppContext,
    name: &str,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let (dir, window, mut visual) = open_window(cx, name, DEFAULT_WIDTH, DEFAULT_HEIGHT);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(connected_snapshot(), ZERO, cx);
        view.apply_catalog_data(empty_catalog(), cx);
        view.welcome_start_without_agent(cx);
        view.poll_at(ZERO, cx);
    });
    support::draw(&mut visual);
    (dir, window, visual)
}

fn is_focused(visual: &mut VisualTestContext, handle: &FocusHandle) -> bool {
    visual.update(|window, _| handle.is_focused(window))
}

fn focused_handle(visual: &mut VisualTestContext) -> Option<FocusHandle> {
    visual.update(|window, cx| window.focused(cx))
}

fn shows_mark(visual: &mut VisualTestContext, handle: &FocusHandle, kind: ControlKind) -> bool {
    visual.update(|window, cx| focus_mark_visible(handle, kind, window, cx))
}

fn is_bordered_selector(selector: &str) -> bool {
    !matches!(
        selector,
        SIDEBAR_TOGGLE_ID | "window-minimize" | "window-maximize" | "window-close"
    )
}

fn has_focus_mark_quad(
    visual: &mut VisualTestContext,
    selector: &'static str,
    palette: Palette,
) -> bool {
    let bounds = visual.debug_bounds(selector).expect("element bounds");
    let mark = Hsla::from(rgb(palette.focus_mark));
    visual.update(|window, _| {
        let scale = window.scale_factor();
        window.painted_quads().into_iter().any(|quad| {
            let matches_color = (quad.border_color.h - mark.h).abs() < COLOR_TOLERANCE
                && (quad.border_color.s - mark.s).abs() < COLOR_TOLERANCE
                && (quad.border_color.l - mark.l).abs() < COLOR_TOLERANCE
                && quad.border_color.a > MIN_BORDER_ALPHA;
            let dx = (quad.bounds.origin.x.0 - bounds.origin.x.as_f32() * scale).abs();
            let dy = (quad.bounds.origin.y.0 - bounds.origin.y.as_f32() * scale).abs();
            matches_color && dx <= QUAD_TOLERANCE && dy <= QUAD_TOLERANCE
        })
    })
}

fn assert_same_bounds(label: &str, before: Bounds<Pixels>, after: Bounds<Pixels>) {
    let dx = (before.origin.x.as_f32() - after.origin.x.as_f32()).abs();
    let dy = (before.origin.y.as_f32() - after.origin.y.as_f32()).abs();
    let dw = (before.size.width.as_f32() - after.size.width.as_f32()).abs();
    let dh = (before.size.height.as_f32() - after.size.height.as_f32()).abs();
    assert!(
        dx <= PLACE_TOLERANCE
            && dy <= PLACE_TOLERANCE
            && dw <= PLACE_TOLERANCE
            && dh <= PLACE_TOLERANCE,
        "{label} moved or resized: before={before:?} after={after:?}",
    );
}

fn home_tab_selectors() -> Vec<&'static str> {
    let mut selectors = vec![SIDEBAR_TOGGLE_ID];
    if cfg!(not(target_os = "macos")) {
        selectors.extend(["window-minimize", "window-maximize", "window-close"]);
    }
    selectors.push(SIDEBAR_SETTINGS_ID);
    selectors.push(HOME_ADD_CONTROL_ID);
    selectors
}

#[gpui::test]
fn b60_b61_b63_home_view_tab_round_focus_mark_and_pointer_suppression(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_empty_home(cx, "home-tab");
    let selectors = home_tab_selectors();
    let before_bounds: Vec<Bounds<Pixels>> = selectors
        .iter()
        .map(|selector| visual.debug_bounds(selector).expect("initial bounds"))
        .collect();
    let (toggle_focus, settings_focus, home_focus, new_thread_focus) =
        with_main_view(&mut visual, window, |view, _window, _cx| {
            (
                view.sidebar_toggle_focus().clone(),
                view.sidebar_settings_focus().clone(),
                view.home_focus().clone(),
                view.new_thread_button_focus().clone(),
            )
        });
    let mut seen_handles: Vec<FocusHandle> = Vec::new();

    for (selector, before) in selectors.iter().zip(before_bounds.iter()) {
        support::press(&mut visual, "tab");
        support::draw(&mut visual);
        let current = focused_handle(&mut visual).expect("focused handle");
        assert!(
            shows_mark(&mut visual, &current, ControlKind::Button),
            "expected focus mark on {selector}"
        );
        if is_bordered_selector(selector) {
            assert!(
                has_focus_mark_quad(&mut visual, selector, LIGHT_PALETTE),
                "expected focus mark quad on {selector}"
            );
        }
        match *selector {
            SIDEBAR_TOGGLE_ID => assert_eq!(current, toggle_focus),
            SIDEBAR_SETTINGS_ID => assert_eq!(current, settings_focus),
            HOME_ADD_CONTROL_ID => assert_eq!(current, home_focus),
            _ => assert!(
                !seen_handles.contains(&current),
                "expected distinct top bar handle for {selector}"
            ),
        }
        seen_handles.push(current);
        assert!(
            !is_focused(&mut visual, &new_thread_focus),
            "disabled new-thread button must not receive focus"
        );
        assert!(
            !shows_mark(&mut visual, &new_thread_focus, ControlKind::Button),
            "disabled new-thread button must not show focus mark"
        );
        let after = visual.debug_bounds(selector).expect("focused bounds");
        assert_same_bounds(selector, *before, after);
    }

    // Wrap forward to the first control and backward to the last control.
    support::press(&mut visual, "tab");
    support::draw(&mut visual);
    assert!(is_focused(&mut visual, &toggle_focus));
    assert!(shows_mark(&mut visual, &toggle_focus, ControlKind::Button));

    support::press(&mut visual, "shift-tab");
    support::draw(&mut visual);
    assert!(is_focused(&mut visual, &home_focus));
    assert!(has_focus_mark_quad(
        &mut visual,
        HOME_ADD_CONTROL_ID,
        LIGHT_PALETTE
    ));

    // Clicking the sidebar toggle hides the focus mark without moving it.
    let toggle_bounds = visual
        .debug_bounds(SIDEBAR_TOGGLE_ID)
        .expect("toggle bounds");
    visual.simulate_click(toggle_bounds.center(), Modifiers::none());
    support::draw(&mut visual);
    assert!(!shows_mark(&mut visual, &toggle_focus, ControlKind::Button));
    let after_click = visual
        .debug_bounds(SIDEBAR_TOGGLE_ID)
        .expect("toggle bounds after click");
    assert_same_bounds(SIDEBAR_TOGGLE_ID, toggle_bounds, after_click);
}

#[gpui::test]
fn b60_b61_b63_welcome_gate_tab_skips_disabled_primary_and_marks_active_buttons(
    cx: &mut TestAppContext,
) {
    let (_dir, window, mut visual) = open_window(cx, "welcome-tab", DEFAULT_WIDTH, DEFAULT_HEIGHT);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(connected_snapshot(), ZERO, cx);
        view.apply_catalog_data(empty_catalog(), cx);
        view.apply_shell_event(ShellEvent::Environment(checking_environment()), ZERO, cx);
        view.poll_at(ZERO, cx);
    });
    support::draw(&mut visual);

    let (without_agent_focus, primary_focus) =
        with_main_view(&mut visual, window, |view, _window, _cx| {
            (
                view.welcome_start_without_agent_focus().clone(),
                view.welcome_start_primary_focus().clone(),
            )
        });
    assert!(is_focused(&mut visual, &without_agent_focus));
    assert!(visual.debug_bounds(WELCOME_START_PRIMARY_ID).is_some());

    let mut expected: Vec<&'static str> = Vec::new();
    if cfg!(not(target_os = "macos")) {
        expected.extend(["window-minimize", "window-maximize", "window-close"]);
    }
    expected.push(WELCOME_OPEN_PROVIDERS_ID);
    expected.push(WELCOME_START_WITHOUT_AGENT_ID);

    let before_bounds: Vec<Bounds<Pixels>> = expected
        .iter()
        .map(|selector| visual.debug_bounds(selector).expect("initial bounds"))
        .collect();
    let mut seen_handles: Vec<FocusHandle> = Vec::new();

    for (selector, before) in expected.iter().zip(before_bounds.iter()) {
        support::press(&mut visual, "tab");
        support::draw(&mut visual);
        let current = focused_handle(&mut visual).expect("focused handle");
        assert!(
            !is_focused(&mut visual, &primary_focus),
            "disabled primary button must not receive focus"
        );
        assert!(
            shows_mark(&mut visual, &current, ControlKind::Button),
            "expected focus mark on {selector}"
        );
        if is_bordered_selector(selector) {
            assert!(
                has_focus_mark_quad(&mut visual, selector, LIGHT_PALETTE),
                "expected focus mark quad on {selector}"
            );
        } else {
            assert!(
                !seen_handles.contains(&current),
                "expected distinct top bar handle for {selector}"
            );
        }
        seen_handles.push(current);
        let after = visual.debug_bounds(selector).expect("focused bounds");
        assert_same_bounds(selector, *before, after);
    }

    support::press(&mut visual, "shift-tab");
    support::draw(&mut visual);
    assert!(has_focus_mark_quad(
        &mut visual,
        WELCOME_OPEN_PROVIDERS_ID,
        LIGHT_PALETTE
    ));

    // Clicking disabled primary must not focus it.
    let primary_bounds = visual
        .debug_bounds(WELCOME_START_PRIMARY_ID)
        .expect("primary bounds");
    visual.simulate_click(primary_bounds.center(), Modifiers::none());
    support::draw(&mut visual);
    assert!(!is_focused(&mut visual, &primary_focus));
}

#[gpui::test]
fn b60_b61_add_step_traps_tab_and_skips_disabled_add_button(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_empty_home(cx, "add-step-tab");
    with_main_view(&mut visual, window, |view, window, cx| {
        add_step::open_add_project(view, window, cx);
        let step = view.add_step();
        step.update(cx, |step, cx| step.set_path_text("./child", window, cx));
    });
    support::draw(&mut visual);
    assert!(visual.debug_bounds(ADD_STEP_ROOT_ID).is_some());
    assert!(visual.debug_bounds(ADD_STEP_ADD_ID).is_some());

    let (field_focus, toggle_focus, home_focus) =
        with_main_view(&mut visual, window, |view, _window, cx| {
            let field = view
                .add_step()
                .read_with(cx, |step, cx| step.field_focus_handle(cx))
                .expect("field focus");
            (
                field,
                view.sidebar_toggle_focus().clone(),
                view.home_focus().clone(),
            )
        });
    assert!(is_focused(&mut visual, &field_focus));

    // Forward Tab cycle skips disabled Add and wraps strictly inside the dialog.
    support::press(&mut visual, "tab");
    support::draw(&mut visual);
    assert!(has_focus_mark_quad(
        &mut visual,
        ADD_STEP_FOLDER_ID,
        LIGHT_PALETTE
    ));
    assert!(!has_focus_mark_quad(
        &mut visual,
        ADD_STEP_ADD_ID,
        LIGHT_PALETTE
    ));

    support::press(&mut visual, "tab");
    support::draw(&mut visual);
    assert!(has_focus_mark_quad(
        &mut visual,
        ADD_STEP_BACK_ID,
        LIGHT_PALETTE
    ));

    support::press(&mut visual, "tab");
    support::draw(&mut visual);
    assert!(is_focused(&mut visual, &field_focus));
    assert!(!is_focused(&mut visual, &toggle_focus));
    assert!(!is_focused(&mut visual, &home_focus));

    // Shift+Tab wraps backward to Back inside the dialog.
    support::press(&mut visual, "shift-tab");
    support::draw(&mut visual);
    assert!(has_focus_mark_quad(
        &mut visual,
        ADD_STEP_BACK_ID,
        LIGHT_PALETTE
    ));
}

fn many_threads_catalog() -> CatalogData {
    let projects = vec![ProjectRow {
        project_id: "p1".to_string(),
        title: "Harbor".to_string(),
        workspace_root: "/work".to_string(),
        updated_at: "2027-01-01T00:00:00Z".parse().ok(),
    }];
    let threads: Vec<ThreadRow> = (0..MANY_THREADS_COUNT)
        .map(|index| {
            let minute = 59 - index;
            let time = format!("2027-01-01T00:{minute:02}:00Z").parse().ok();
            ThreadRow {
                thread_id: format!("t-{index:02}"),
                project_id: "p1".to_string(),
                title: format!("Thread {index:02}"),
                retired: false,
                created_at: time,
                last_person_message_at: time,
                ..Default::default()
            }
        })
        .collect();
    CatalogData {
        phase: CatalogPhase::Live,
        projects: projects.into(),
        threads: threads.into(),
    }
}

#[gpui::test]
fn b60_b61_sidebar_tab_steps_through_rows_and_scrolls_focused_row_into_view(
    cx: &mut TestAppContext,
) {
    let (_dir, window, mut visual) =
        open_window(cx, "sidebar-scroll-tab", DEFAULT_WIDTH, SHORT_WINDOW_HEIGHT);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(connected_snapshot(), ZERO, cx);
        view.apply_catalog_data(many_threads_catalog(), cx);
        view.welcome_start_without_agent(cx);
        view.poll_at(ZERO, cx);
    });
    support::draw(&mut visual);
    with_main_view(&mut visual, window, |view, window, cx| {
        let new_thread = view.new_thread_button_focus().clone();
        window.focus(&new_thread, cx);
    });
    support::draw(&mut visual);

    let list_bounds = visual.debug_bounds(SIDEBAR_LIST_ID).expect("list bounds");
    let first_row_bounds = visual
        .debug_bounds("thread-row:t-00")
        .expect("unfocused first row bounds");
    let first_visible = with_main_view(&mut visual, window, |view, _window, _cx| {
        view.thread_list_first_visible_thread()
    });
    assert_eq!(first_visible.as_deref(), Some("t-00"));

    for index in 0..MANY_THREADS_COUNT {
        support::press(&mut visual, "tab");
        support::draw(&mut visual);
        let id = format!("t-{index:02}");
        let row_key: &'static str = Box::leak(thread_row_id(&id).into_boxed_str());
        let handle = with_main_view(&mut visual, window, |view, _window, _cx| {
            view.thread_row_focus_handle(&id)
        })
        .expect("focused row handle");
        assert!(is_focused(&mut visual, &handle), "expected focus on {id}");
        assert!(
            shows_mark(&mut visual, &handle, ControlKind::Row),
            "expected focus mark on {id}"
        );
        let row_bounds = visual.debug_bounds(row_key).expect("focused row bounds");
        assert!(
            (row_bounds.size.height.as_f32() - first_row_bounds.size.height.as_f32()).abs()
                <= PLACE_TOLERANCE
                && (row_bounds.size.width.as_f32() - first_row_bounds.size.width.as_f32()).abs()
                    <= PLACE_TOLERANCE,
            "row {id} resized on focus: unfocused={first_row_bounds:?} focused={row_bounds:?}"
        );
        assert!(
            row_bounds.top().as_f32() >= list_bounds.top().as_f32() - PLACE_TOLERANCE
                && row_bounds.bottom().as_f32() <= list_bounds.bottom().as_f32() + PLACE_TOLERANCE,
            "row {id} outside list viewport: row={row_bounds:?} list={list_bounds:?}"
        );
    }

    let scrolled_first = with_main_view(&mut visual, window, |view, _window, _cx| {
        view.thread_list_first_visible_thread()
    });
    assert_ne!(scrolled_first.as_deref(), Some("t-00"));
}
