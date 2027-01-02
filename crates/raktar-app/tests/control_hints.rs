mod support;

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, Modifiers, MouseButton, ScrollDelta, ScrollEvent, TestAppContext, TouchPhase,
    VisualTestContext, point, px,
};
use raktar_app::catalog_data::{CatalogData, ProjectRow, ThreadData, ThreadRow};
use raktar_app::control_hint::{
    CONTROL_HINT_SELECTOR, active_control_hint_id, active_control_hint_text,
    has_pending_control_hint_timer, registered_control_hints,
};
use raktar_app::control_hint_rule::HINT_HOVER_DELAY;
use raktar_app::draft_rows_view::draft_row_id;
use raktar_app::environment_bindings::KeyboardBindings;
use raktar_app::environment_data::EnvironmentViewData;
use raktar_app::environment_parts::{EnvironmentParts, LocalAgentSettings};
use raktar_app::local_connection::LocalConnectionView;
use raktar_app::local_state::{Draft, SavedThreadTexts, ThreadTextEntry};
use raktar_app::main_window::{AppRuntime, open_main_window};
use raktar_app::preferences::DevicePreferences;
use raktar_app::route_view::Route;
use raktar_app::shell_runner::{ShellEvent, ShellHandle, ShellSnapshot};
use raktar_app::sidebar_discard_host::{draft_discard_id, thread_discard_id};
use raktar_app::sidebar_view::SIDEBAR_TOGGLE_ID;
use raktar_app::storage::{FileStateStore, LocalStateStore};
use raktar_app::theme::Theme;
use raktar_app::thread_list_view::{SIDEBAR_NEW_THREAD_ID, thread_row_id};
use raktar_app::window_placement::{Placement, PlacementTracker};
use raktar_app::work_panel_view::{WORK_PANEL_TOGGLE_ID, work_panel_tab_close_id};
use raktar_client::{
    CatalogPhase, ConnectionState, ConnectionUpdate, FileContentResult, ThreadPhase,
};
use serde_json::{Value, json};
use support::composer::{TempDir, with_main_view};

const WIDTH: i32 = 1100;
const HEIGHT: i32 = 740;
const ENV_ID: &str = "env-local";
const ZERO: Duration = Duration::ZERO;
const ONE_MS: Duration = Duration::from_millis(1);
const HALF_DELAY: Duration = Duration::from_millis(300);
const MAX_TAB_STEPS: usize = 48;
const SYMBOL_LITERALS: &[&str] = &["\"×\"", "\"−\"", "\"□\"", "\"☰\"", "\"▤\"", "\"✕\""];

fn seed_hint_store(dir: &TempDir) -> FileStateStore {
    let store = FileStateStore::new(dir.path());
    let draft = Draft {
        draft_id: "d1".to_string(),
        environment_id: ENV_ID.to_string(),
        project_id: "p1".to_string(),
        created_at_ms: 1_767_225_600_000,
        text: "unsent draft row".to_string(),
        configured_provider: None,
        model: None,
        permission_mode: None,
        promotion_target: None,
        first_message_id: None,
        promotion_started_this_run: false,
    };
    let _ = store.save_drafts(&BTreeMap::from([("d1".to_string(), draft)]));
    let threads = BTreeMap::from([(
        "t2".to_string(),
        vec![ThreadTextEntry {
            text: "unsent thread reply".to_string(),
            message_id: None,
            notice_offered: false,
            sent_this_run: false,
        }],
    )]);
    let _ = store.save_thread_texts(&SavedThreadTexts {
        environments: BTreeMap::from([(ENV_ID.to_string(), threads)]),
    });
    store
}

fn open_hint_window(
    cx: &mut TestAppContext,
    name: &str,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let dir = TempDir::new(name);
    let store = seed_hint_store(&dir);
    let placement = Placement {
        x: 0,
        y: 0,
        width: WIDTH,
        height: HEIGHT,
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
    });
    cx.update(open_main_window);
    cx.run_until_parked();
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    support::activate(&mut visual);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(connected_snapshot(), ZERO, cx);
        view.apply_shell_event(ShellEvent::Environment(ready_environment()), ZERO, cx);
        view.welcome_start_without_agent(cx);
        view.poll_at(ZERO, cx);
    });
    support::draw(&mut visual);
    (dir, window, visual)
}

fn connected_snapshot() -> ShellEvent {
    let view = LocalConnectionView::initial().apply_update(ConnectionUpdate {
        state: ConnectionState::Connected,
        failure: None,
        retry_delay: None,
        identity: Some(ENV_ID.to_string()),
        address_generation: 0,
    });
    ShellEvent::Snapshot(ShellSnapshot {
        view,
        server_ready: true,
        readiness_seen: true,
    })
}

fn ready_environment() -> EnvironmentViewData {
    let record = json!({
        "provider_id": "local-acp",
        "status": "ready",
        "found": true,
        "version": "1.0",
        "sign_in_status": "signed_in",
        "message": null,
        "checked_at": "2027-01-01T00:00:00Z",
        "models": [{"id": "model-a", "name": "Model A", "default_flag": true}]
    });
    let profile = json!({
        "environment_identity": ENV_ID,
        "display_name": "Workstation",
        "platform": {"os": "windows", "architecture": "x86_64"},
        "server_version": env!("CARGO_PKG_VERSION"),
        "protocol_version": 1
    });
    let settings = LocalAgentSettings {
        provider_id: "local-acp".to_string(),
        enabled: true,
        display_name: Some("Local ACP".to_string()),
        executable: "/bin/agent".to_string(),
        arguments: Vec::new(),
        environment_variables: Vec::new(),
    };
    EnvironmentViewData::Live(Arc::new(EnvironmentParts {
        environment_profile: Arc::new(profile),
        server_settings: Arc::new(json!({"display_name": "Workstation"})),
        keyboard_bindings: Arc::new(KeyboardBindings {
            effective: Vec::new(),
            problems: Vec::new(),
        }),
        provider_records: Arc::new(json!([record])),
        local_agent_settings: Arc::new(vec![settings]),
        startup_report: Arc::new(Some(
            json!({"start_folder": "/work", "start_folder_name": "work"}),
        )),
    }))
}

fn hint_catalog(include_project: bool) -> CatalogData {
    let projects = if include_project {
        vec![ProjectRow {
            project_id: "p1".to_string(),
            title: "Harbor".to_string(),
            workspace_root: "/work".to_string(),
            updated_at: "2027-01-01T00:00:00Z".parse().ok(),
        }]
    } else {
        Vec::new()
    };
    CatalogData {
        phase: CatalogPhase::Live,
        projects: projects.into(),
        threads: vec![
            ThreadRow {
                thread_id: "t1".to_string(),
                project_id: "p1".to_string(),
                title: "Main thread".to_string(),
                retired: false,
                created_at: "2027-01-01T00:00:00Z".parse().ok(),
                last_person_message_at: None,
                ..Default::default()
            },
            ThreadRow {
                thread_id: "t2".to_string(),
                project_id: "p1".to_string(),
                title: "Second thread".to_string(),
                retired: false,
                created_at: "2027-01-01T00:00:01Z".parse().ok(),
                last_person_message_at: None,
                ..Default::default()
            },
        ]
        .into(),
    }
}

fn live_thread_data() -> ThreadData {
    ThreadData {
        environment_id: Some(ENV_ID.to_string()),
        thread_id: "t1".to_string(),
        revision: 1,
        phase: ThreadPhase::Live,
        has_projection: true,
        failure: None,
        absent: false,
        title: Some("Main thread".to_string()),
        note: None,
        projection: Some(Arc::new(json!({
            "thread": {"thread_id": "t1", "title": "Main thread"},
            "runs": [],
            "pending_requests": [],
            "items": []
        }))),
        item_overrides: None,
    }
}

fn open_thread_with_work_panel_and_discard(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
) {
    with_main_view(visual, window, |view, window, cx| {
        view.apply_catalog_data(hint_catalog(true), cx);
        view.open_route(
            Route::Thread {
                environment_id: ENV_ID.to_string(),
                thread_id: "t1".to_string(),
            },
            window,
            cx,
        );
        view.apply_thread_data(Some(live_thread_data()), cx);
        view.toggle_work_panel(window, cx);
        view.open_work_panel_preview("src/lib.rs", None, window, cx);
    });
    support::draw(visual);
    let read_id = with_main_view(visual, window, |view, _, _| {
        view.current_work_panel_state()
            .tabs()
            .iter()
            .find_map(|tab| tab.file_preview().map(|preview| preview.read_number))
            .expect("preview read id")
    });
    with_main_view(visual, window, |view, _, cx| {
        view.apply_work_panel_preview_result(
            read_id,
            Ok(FileContentResult {
                file_path: "src/lib.rs".to_string(),
                contents: "pub fn ok() {}\n".to_string(),
                size_in_bytes: 15,
                is_truncated: false,
                is_read_only: None,
            }),
            cx,
        );
    });
    support::draw(visual);
}

fn button_labels_by_id(tree_json: &str) -> BTreeMap<String, String> {
    let root: Value = serde_json::from_str(tree_json).expect("valid a11y json");
    let mut map = BTreeMap::new();
    let Some(nodes) = root.get("nodes").and_then(Value::as_object) else {
        return map;
    };
    for node in nodes.values() {
        if node.pointer("/aria/role").and_then(Value::as_str) != Some("Button") {
            continue;
        }
        let Some(raw_id) = node.get("element_id").and_then(Value::as_str) else {
            continue;
        };
        let id = support::normalize_element_id(raw_id).to_string();
        let label = node
            .pointer("/aria/label")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        map.insert(id, label);
    }
    map
}

fn advance(visual: &mut VisualTestContext, duration: Duration) {
    visual.executor().advance_clock(duration);
    visual.run_until_parked();
    support::draw(visual);
}

fn tab_until_hint(visual: &mut VisualTestContext, target_id: &str) -> String {
    for _ in 0..MAX_TAB_STEPS {
        support::press(visual, "tab");
        support::draw(visual);
        let current = visual.update(|window, cx| active_control_hint_id(window, cx));
        if current.as_deref() == Some(target_id) {
            return visual
                .update(|window, cx| active_control_hint_text(window, cx))
                .expect("hint text");
        }
    }
    panic!("Tab did not reach hint control {target_id}");
}

fn assert_hints_match_labels(visual: &mut VisualTestContext, expected_ids: &[String]) {
    let buttons = button_labels_by_id(&support::a11y_tree(visual));
    let hints: BTreeMap<String, String> = visual
        .update(|window, cx| registered_control_hints(window, cx))
        .into_iter()
        .collect();
    for id in expected_ids {
        let label = buttons
            .get(id)
            .unwrap_or_else(|| panic!("expected button {id} in a11y tree: {buttons:?}"));
        let hint = hints
            .get(id)
            .unwrap_or_else(|| panic!("sign-only control {id} ({label}) has no registered hint"));
        assert!(
            hint.starts_with(label),
            "hint {hint:?} for {id} diverged from screen reader name {label:?}"
        );
    }
}

fn split_rust_functions(prod: &str) -> Vec<String> {
    let mut chunks = Vec::new();
    let mut current = String::new();
    for line in prod.lines() {
        let trimmed = line.trim_start();
        let starts_fn = trimmed.starts_with("fn ")
            || trimmed.starts_with("pub fn ")
            || trimmed.starts_with("pub(crate) fn ")
            || trimmed.starts_with("pub(super) fn ");
        if starts_fn && !current.is_empty() {
            chunks.push(std::mem::take(&mut current));
        }
        current.push_str(line);
        current.push('\n');
    }
    if !current.is_empty() {
        chunks.push(current);
    }
    chunks
}

fn assert_source_guard_for_sign_buttons() {
    let src_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    for entry in fs::read_dir(&src_dir).expect("read src dir").flatten() {
        let path = entry.path();
        let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
        if path.extension().and_then(|e| e.to_str()) != Some("rs") || name.ends_with("texts.rs") {
            continue;
        }
        let source = fs::read_to_string(&path).expect("read source file");
        let prod = source.split("#[cfg(test)]").next().unwrap_or(&source);
        for body in split_rust_functions(prod) {
            if !body.contains("Role::Button") {
                continue;
            }
            let symbol_count = body.matches("_SYMBOL)").count()
                + body.matches("_ICON)").count()
                + SYMBOL_LITERALS
                    .iter()
                    .map(|lit| body.matches(&format!(".child({lit})")).count())
                    .sum::<usize>();
            if symbol_count > 0 {
                let hint_calls = body.matches("with_sign_control_hint(").count();
                assert!(
                    hint_calls >= symbol_count,
                    "{} has {symbol_count} sign buttons in one fn but {hint_calls} hint calls",
                    path.display()
                );
            }
        }
    }
}

#[gpui::test]
fn b65_a34_every_sign_only_control_has_matching_hint_from_screen_reader_name(
    cx: &mut TestAppContext,
) {
    let (_dir, window, mut visual) = open_hint_window(cx, "hint-inventory");
    open_thread_with_work_panel_and_discard(&mut visual, window);
    let row = support::bounds_of(&mut visual, &thread_row_id("t2")).expect("second thread row");
    visual.simulate_mouse_move(row.center(), None::<MouseButton>, Modifiers::none());
    support::draw(&mut visual);

    let mut expected = vec![
        SIDEBAR_TOGGLE_ID.to_string(),
        WORK_PANEL_TOGGLE_ID.to_string(),
        work_panel_tab_close_id(0),
        thread_discard_id("t2"),
    ];
    if cfg!(not(target_os = "macos")) {
        expected.extend([
            "window-minimize".to_string(),
            "window-maximize".to_string(),
            "window-close".to_string(),
        ]);
    }
    assert_hints_match_labels(&mut visual, &expected);

    let draft = support::bounds_of(&mut visual, &draft_row_id("d1")).expect("draft row");
    visual.simulate_mouse_move(draft.center(), None::<MouseButton>, Modifiers::none());
    support::draw(&mut visual);
    assert_hints_match_labels(&mut visual, &[draft_discard_id("d1")]);
    assert_source_guard_for_sign_buttons();
}

#[gpui::test]
fn b65_a34_pointer_hover_waits_600ms_restarts_on_move_and_closes_on_leave(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_hint_window(cx, "hint-hover");
    open_thread_with_work_panel_and_discard(&mut visual, window);
    let bounds = support::bounds_of(&mut visual, SIDEBAR_TOGGLE_ID).expect("sidebar toggle");

    assert!(!visual.update(|w, cx| has_pending_control_hint_timer(w, cx)));
    visual.simulate_mouse_move(bounds.center(), None::<MouseButton>, Modifiers::none());
    support::draw(&mut visual);
    assert!(visual.update(|w, cx| has_pending_control_hint_timer(w, cx)));

    advance(&mut visual, HALF_DELAY);
    assert_eq!(visual.update(|w, cx| active_control_hint_text(w, cx)), None);

    let shifted = point(bounds.center().x + px(4.0), bounds.center().y);
    visual.simulate_mouse_move(shifted, None::<MouseButton>, Modifiers::none());
    support::draw(&mut visual);
    advance(&mut visual, HINT_HOVER_DELAY - ONE_MS);
    assert_eq!(visual.update(|w, cx| active_control_hint_text(w, cx)), None);

    advance(&mut visual, ONE_MS);
    let text = visual
        .update(|w, cx| active_control_hint_text(w, cx))
        .expect("hint after 600 ms rest");
    assert!(text.starts_with("Hide sidebar"));
    assert!(support::bounds_of(&mut visual, CONTROL_HINT_SELECTOR).is_some());
    assert!(!visual.update(|w, cx| has_pending_control_hint_timer(w, cx)));

    visual.simulate_mouse_move(
        point(px(600.0), px(400.0)),
        None::<MouseButton>,
        Modifiers::none(),
    );
    support::draw(&mut visual);
    assert_eq!(visual.update(|w, cx| active_control_hint_text(w, cx)), None);
    assert!(support::bounds_of(&mut visual, CONTROL_HINT_SELECTOR).is_none());
    assert!(!visual.update(|w, cx| has_pending_control_hint_timer(w, cx)));
}

#[gpui::test]
fn b65_a34_keyboard_focus_opens_immediately_and_pointer_press_opens_none(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_hint_window(cx, "hint-keyboard");
    open_thread_with_work_panel_and_discard(&mut visual, window);

    let text = tab_until_hint(&mut visual, SIDEBAR_TOGGLE_ID);
    assert!(text.starts_with("Hide sidebar"));
    assert!(support::bounds_of(&mut visual, CONTROL_HINT_SELECTOR).is_some());
    let sidebar_focus = visual.update(|w, cx| w.focused(cx)).expect("sidebar focus");
    assert!(!visual.update(|w, cx| has_pending_control_hint_timer(w, cx)));

    // Tab away to a non-sign control: keyboard hint closes.
    for _ in 0..MAX_TAB_STEPS {
        support::press(&mut visual, "tab");
        support::draw(&mut visual);
        if visual
            .update(|w, cx| active_control_hint_text(w, cx))
            .is_none()
        {
            break;
        }
    }
    assert_eq!(visual.update(|w, cx| active_control_hint_text(w, cx)), None);

    // Click the focusable sign control: it takes focus, opens no hint, and stays quiet for 600 ms.
    let toggle = support::bounds_of(&mut visual, SIDEBAR_TOGGLE_ID).expect("sidebar toggle");
    visual.simulate_click(toggle.center(), Modifiers::none());
    support::draw(&mut visual);
    assert_eq!(
        visual.update(|w, cx| w.focused(cx)),
        Some(sidebar_focus),
        "clicked sidebar toggle should hold focus"
    );
    assert_eq!(visual.update(|w, cx| active_control_hint_text(w, cx)), None);
    advance(&mut visual, HINT_HOVER_DELAY);
    assert_eq!(visual.update(|w, cx| active_control_hint_text(w, cx)), None);
}

#[gpui::test]
fn b65_a34_closes_on_escape_scroll_and_overlay_escape(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_hint_window(cx, "hint-close");
    open_thread_with_work_panel_and_discard(&mut visual, window);

    let close_id = work_panel_tab_close_id(0);
    assert_eq!(tab_until_hint(&mut visual, &close_id), "Close lib.rs");
    support::press(&mut visual, "escape");
    support::draw(&mut visual);
    assert_eq!(visual.update(|w, cx| active_control_hint_text(w, cx)), None);

    let toggle = support::bounds_of(&mut visual, SIDEBAR_TOGGLE_ID).expect("sidebar toggle");
    visual.simulate_mouse_move(toggle.center(), None::<MouseButton>, Modifiers::none());
    advance(&mut visual, HINT_HOVER_DELAY);
    assert!(
        visual
            .update(|w, cx| active_control_hint_text(w, cx))
            .is_some()
    );
    visual.simulate_event(ScrollEvent {
        position: point(px(500.0), px(300.0)),
        delta: ScrollDelta::Lines(point(0.0, -2.0)),
        modifiers: Modifiers::none(),
        touch_phase: TouchPhase::Moved,
        ..Default::default()
    });
    support::draw(&mut visual);
    assert_eq!(visual.update(|w, cx| active_control_hint_text(w, cx)), None);

    visual.simulate_resize(gpui::size(px(500.0), px(640.0)));
    support::draw(&mut visual);
    with_main_view(&mut visual, window, |view, window, cx| {
        view.toggle_sidebar(window, cx);
    });
    support::draw(&mut visual);
    assert_eq!(
        tab_until_hint(&mut visual, &thread_discard_id("t2")),
        "Discard unsent text"
    );
    support::press(&mut visual, "escape");
    support::draw(&mut visual);
    assert_eq!(visual.update(|w, cx| active_control_hint_text(w, cx)), None);
    assert!(!with_main_view(&mut visual, window, |view, _, _| {
        view.sidebar_frame().overlay_open()
    }));
}

#[gpui::test]
fn b65_a34_pointer_hint_closes_when_hovered_control_unmounts(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_hint_window(cx, "hint-unmount");
    open_thread_with_work_panel_and_discard(&mut visual, window);
    let close_id = work_panel_tab_close_id(0);
    let close_bounds = support::bounds_of(&mut visual, &close_id).expect("tab close bounds");

    visual.simulate_mouse_move(
        close_bounds.center(),
        None::<MouseButton>,
        Modifiers::none(),
    );
    advance(&mut visual, HINT_HOVER_DELAY);
    assert_eq!(
        visual
            .update(|w, cx| active_control_hint_id(w, cx))
            .as_deref(),
        Some(close_id.as_str())
    );
    with_main_view(&mut visual, window, |view, window, cx| {
        view.close_work_panel_tab(0, window, cx);
    });
    support::draw(&mut visual);
    assert_eq!(visual.update(|w, cx| active_control_hint_id(w, cx)), None);
}

#[gpui::test]
fn g2_inactive_window_closes_hints_cancels_timer_and_waits_for_new_input(cx: &mut TestAppContext) {
    // Run on Route::Home so reactivation does not move focus to a composer.
    let (_dir, _window, mut visual) = open_hint_window(cx, "hint-inactive");

    assert!(tab_until_hint(&mut visual, SIDEBAR_TOGGLE_ID).starts_with("Hide sidebar"));
    let sidebar_focus = visual.update(|w, cx| w.focused(cx)).expect("sidebar focus");
    visual.deactivate_window();
    support::draw(&mut visual);
    assert_eq!(visual.update(|w, cx| active_control_hint_text(w, cx)), None);

    // Sidebar toggle keeps focus on reactivation, and no hint reopens until a new step.
    support::activate(&mut visual);
    support::draw(&mut visual);
    assert_eq!(
        visual.update(|w, cx| w.focused(cx)),
        Some(sidebar_focus),
        "sidebar toggle must keep focus across reactivation on Home"
    );
    assert_eq!(visual.update(|w, cx| active_control_hint_text(w, cx)), None);

    let toggle = support::bounds_of(&mut visual, SIDEBAR_TOGGLE_ID).expect("sidebar toggle");
    visual.simulate_mouse_move(toggle.center(), None::<MouseButton>, Modifiers::none());
    support::draw(&mut visual);
    assert!(visual.update(|w, cx| has_pending_control_hint_timer(w, cx)));
    visual.deactivate_window();
    support::draw(&mut visual);
    assert!(!visual.update(|w, cx| has_pending_control_hint_timer(w, cx)));
    advance(&mut visual, HINT_HOVER_DELAY);
    assert_eq!(visual.update(|w, cx| active_control_hint_text(w, cx)), None);

    support::activate(&mut visual);
    support::draw(&mut visual);
    assert_eq!(visual.update(|w, cx| active_control_hint_text(w, cx)), None);
    let moved = point(toggle.center().x + px(2.0), toggle.center().y);
    visual.simulate_mouse_move(moved, None::<MouseButton>, Modifiers::none());
    advance(&mut visual, HINT_HOVER_DELAY);
    assert!(
        visual
            .update(|w, cx| active_control_hint_text(w, cx))
            .is_some_and(|text| text.starts_with("Hide sidebar"))
    );
}

#[gpui::test]
fn g3_pointer_focus_allows_other_control_pointer_hint(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_hint_window(cx, "hint-g3-pointer");
    open_thread_with_work_panel_and_discard(&mut visual, window);

    let _ = tab_until_hint(&mut visual, SIDEBAR_TOGGLE_ID);
    let sidebar_focus = visual.update(|w, cx| w.focused(cx)).expect("sidebar focus");
    let sidebar = support::bounds_of(&mut visual, SIDEBAR_TOGGLE_ID).expect("sidebar toggle");
    visual.simulate_click(sidebar.center(), Modifiers::none());
    support::draw(&mut visual);
    assert_eq!(
        visual.update(|w, cx| w.focused(cx)),
        Some(sidebar_focus.clone())
    );

    let panel = support::bounds_of(&mut visual, WORK_PANEL_TOGGLE_ID).expect("work panel toggle");
    visual.simulate_mouse_move(panel.center(), None::<MouseButton>, Modifiers::none());
    advance(&mut visual, HINT_HOVER_DELAY);
    assert_eq!(visual.update(|w, cx| w.focused(cx)), Some(sidebar_focus));
    assert_eq!(
        visual
            .update(|w, cx| active_control_hint_id(w, cx))
            .as_deref(),
        Some(WORK_PANEL_TOGGLE_ID)
    );
}

#[gpui::test]
fn g3_keyboard_focus_allows_other_control_pointer_hint(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_hint_window(cx, "hint-g3-keyboard");
    open_thread_with_work_panel_and_discard(&mut visual, window);

    let _ = tab_until_hint(&mut visual, SIDEBAR_TOGGLE_ID);
    let panel = support::bounds_of(&mut visual, WORK_PANEL_TOGGLE_ID).expect("work panel toggle");
    visual.simulate_mouse_move(panel.center(), None::<MouseButton>, Modifiers::none());
    advance(&mut visual, HINT_HOVER_DELAY);
    assert_eq!(
        visual
            .update(|w, cx| active_control_hint_id(w, cx))
            .as_deref(),
        Some(WORK_PANEL_TOGGLE_ID)
    );
    support::draw(&mut visual);
    assert_eq!(
        visual
            .update(|w, cx| active_control_hint_id(w, cx))
            .as_deref(),
        Some(WORK_PANEL_TOGGLE_ID)
    );
}

#[gpui::test]
fn g10_route_change_dismisses_active_pointer_hint(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_hint_window(cx, "hint-route");
    open_thread_with_work_panel_and_discard(&mut visual, window);
    let sidebar = support::bounds_of(&mut visual, SIDEBAR_TOGGLE_ID).expect("sidebar toggle");
    visual.simulate_mouse_move(sidebar.center(), None::<MouseButton>, Modifiers::none());
    advance(&mut visual, HINT_HOVER_DELAY);
    assert_eq!(
        visual
            .update(|w, cx| active_control_hint_id(w, cx))
            .as_deref(),
        Some(SIDEBAR_TOGGLE_ID)
    );
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_route(Route::Home, window, cx);
    });
    support::draw(&mut visual);
    assert_eq!(visual.update(|w, cx| active_control_hint_text(w, cx)), None);
}

#[gpui::test]
fn n1_disabled_control_keeps_pointer_hint_and_is_no_tab_stop(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_hint_window(cx, "hint-disabled");
    with_main_view(&mut visual, window, |view, window, cx| {
        view.apply_catalog_data(hint_catalog(false), cx);
        view.open_route(
            Route::Thread {
                environment_id: ENV_ID.to_string(),
                thread_id: "t1".to_string(),
            },
            window,
            cx,
        );
        view.apply_thread_data(Some(live_thread_data()), cx);
    });
    support::draw(&mut visual);

    for _ in 0..MAX_TAB_STEPS {
        support::press(&mut visual, "tab");
        support::draw(&mut visual);
        assert_ne!(
            visual
                .update(|w, cx| active_control_hint_id(w, cx))
                .as_deref(),
            Some(WORK_PANEL_TOGGLE_ID),
            "disabled work panel toggle must not be a Tab stop"
        );
    }

    let toggle = support::bounds_of(&mut visual, WORK_PANEL_TOGGLE_ID).expect("disabled toggle");
    visual.simulate_mouse_move(toggle.center(), None::<MouseButton>, Modifiers::none());
    advance(&mut visual, HINT_HOVER_DELAY);
    assert_eq!(
        visual
            .update(|w, cx| active_control_hint_id(w, cx))
            .as_deref(),
        Some(WORK_PANEL_TOGGLE_ID)
    );
}

#[gpui::test]
fn b65_a36_hint_stays_in_window_passes_pointer_through_and_screen_reader_reads_once(
    cx: &mut TestAppContext,
) {
    let (_dir, window, mut visual) = open_hint_window(cx, "hint-bounds");
    open_thread_with_work_panel_and_discard(&mut visual, window);

    let edge_id = if cfg!(not(target_os = "macos")) {
        "window-close"
    } else {
        WORK_PANEL_TOGGLE_ID
    };
    let text = tab_until_hint(&mut visual, edge_id);
    let hint_bounds = support::bounds_of(&mut visual, CONTROL_HINT_SELECTOR).expect("hint bounds");
    let viewport = visual.update(|window, _| window.viewport_size());
    assert!(
        hint_bounds.origin.x >= px(0.0)
            && hint_bounds.right() <= viewport.width
            && hint_bounds.origin.y >= px(0.0)
            && hint_bounds.bottom() <= viewport.height,
        "hint bounds {hint_bounds:?} overflowed viewport {viewport:?}"
    );

    let tree = support::a11y_tree(&mut visual);
    let needle = format!("\"label\": \"{text}\"");
    assert_eq!(tree.matches(&needle).count(), 1);

    let _ = tab_until_hint(&mut visual, SIDEBAR_TOGGLE_ID);
    assert!(support::bounds_of(&mut visual, CONTROL_HINT_SELECTOR).is_some());
    let new_thread = support::bounds_of(&mut visual, SIDEBAR_NEW_THREAD_ID).expect("new thread");
    visual.simulate_click(new_thread.center(), Modifiers::none());
    support::draw(&mut visual);
    assert!(with_main_view(&mut visual, window, |view, _, _| {
        view.route().draft_id().is_some()
    }));
}
