//! GPUI window tests for shortcut dispatch, unreadable notice, themes and overflow of spec 15.

use super::support;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, AppContext, KeyDownEvent, Keystroke, Modifiers, TestAppContext,
    VisualTestContext,
};
use raktar_app::binding_dispatch::default_binding_rules;
use raktar_app::catalog_data::{ProjectRow, ThreadRow};
use raktar_app::environment_bindings::{
    KeyboardBindingProblem, KeyboardBindingRule, KeyboardBindings, NEW_THREAD_ACTION,
    NEW_THREAD_DEFAULT_CONDITION, SIDEBAR_SHOW_HIDE_ACTION,
};
use raktar_app::environment_data::EnvironmentViewData;
use raktar_app::environment_parts::EnvironmentParts;
use raktar_app::keyboard_bindings_page::{
    KEYBOARD_BINDINGS_PAGE_ID, binding_clear_id, binding_record_id, binding_row_id,
};
use raktar_app::local_connection::LocalConnectionView;
use raktar_app::main_window::{AppRuntime, MainWindow, install_quit_observer, open_main_window};
use raktar_app::preferences::{AppearanceMode, DevicePreferences};
use raktar_app::route_view::{CatalogData, Route};
use raktar_app::settings_model::SettingsPageId;
use raktar_app::shell_runner::{ShellEvent, ShellHandle, ShellSnapshot};
use raktar_app::shortcuts::Platform;
use raktar_app::sidebar_view::{SIDEBAR_PANEL_ID, SIDEBAR_TOGGLE_ID};
use raktar_app::storage::FileStateStore;
use raktar_app::theme::Theme;
use raktar_app::window_placement::{Placement, PlacementTracker};
use raktar_app::work_panel_view::WORK_PANEL_PANEL_ID;
use raktar_client::ConnectionState;
use serde_json::json;

const ENV_ID: &str = "env-1";
const ENV_NAME: &str = "Workstation";
const PROJECT_ID: &str = "p1";
const THREAD_ID: &str = "t1";

static NEXT_ID: AtomicUsize = AtomicUsize::new(1);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-app-kb-disp-{name}-{}-{id}",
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

fn primary_key(suffix: &str) -> &'static str {
    match (Platform::current(), suffix) {
        (Platform::MacOs, "k") => "cmd-k",
        (Platform::MacOs, "alt-b") => "cmd-alt-b",
        (Platform::MacOs, "-") => "cmd--",
        (Platform::MacOs, "+") => "cmd-+",
        (_, "k") => "ctrl-k",
        (_, "alt-b") => "ctrl-alt-b",
        (_, "-") => "ctrl--",
        (_, "+") => "ctrl-+",
        _ => panic!("unknown key suffix {suffix}"),
    }
}

fn with_main_view<R>(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    change: impl FnOnce(&mut MainWindow, &mut gpui::Window, &mut gpui::Context<MainWindow>) -> R,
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

fn rule(action: &str, chord: &str, condition: Option<&str>) -> KeyboardBindingRule {
    KeyboardBindingRule {
        action: action.to_string(),
        chord: chord.to_string(),
        condition: condition.map(str::to_string),
    }
}

fn env_parts(
    rules: Vec<KeyboardBindingRule>,
    problems: Vec<KeyboardBindingProblem>,
) -> Arc<EnvironmentParts> {
    Arc::new(EnvironmentParts {
        environment_profile: Arc::new(json!({
            "environment_identity": ENV_ID,
            "display_name": ENV_NAME
        })),
        server_settings: Arc::new(json!({ "display_name": ENV_NAME })),
        keyboard_bindings: Arc::new(KeyboardBindings {
            effective: rules,
            problems,
        }),
        provider_records: Arc::new(json!([])),
        local_agent_settings: Arc::new(Vec::new()),
        startup_report: Arc::new(None),
    })
}

fn connected_snapshot() -> ShellSnapshot {
    ShellSnapshot {
        view: LocalConnectionView {
            state: ConnectionState::Connected,
            reason: None,
            identity: Some(ENV_ID.to_string()),
            startup_notice: None,
            caches: Default::default(),
        },
        server_ready: true,
        readiness_seen: true,
    }
}

fn sample_catalog() -> CatalogData {
    CatalogData {
        phase: raktar_client::CatalogPhase::Live,
        projects: Arc::new(vec![ProjectRow {
            project_id: PROJECT_ID.to_string(),
            title: "Harbor".to_string(),
            workspace_root: "/work".to_string(),
            updated_at: "2027-01-01T00:00:00Z".parse().ok(),
        }]),
        threads: Arc::new(vec![ThreadRow::plain(THREAD_ID, PROJECT_ID, "Release")]),
    }
}

fn open_window(
    cx: &mut TestAppContext,
    name: &str,
    width: i32,
    height: i32,
    rules: Vec<KeyboardBindingRule>,
    problems: Vec<KeyboardBindingProblem>,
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
    support::draw(&mut visual);
    with_main_view(&mut visual, window, |view, window, cx| {
        view.apply_shell_event(
            ShellEvent::Snapshot(connected_snapshot()),
            Duration::ZERO,
            cx,
        );
        view.apply_environment_data(EnvironmentViewData::Live(env_parts(rules, problems)), cx);
        view.apply_catalog_data(sample_catalog(), cx);
        view.welcome_start_without_agent(cx);
        view.open_route(
            Route::Thread {
                environment_id: ENV_ID.to_string(),
                thread_id: THREAD_ID.to_string(),
            },
            window,
            cx,
        );
        view.poll_at(Duration::ZERO, cx);
    });
    support::draw(&mut visual);
    (dir, window, visual)
}

fn draft_id(visual: &mut VisualTestContext, window: AnyWindowHandle) -> Option<String> {
    with_main_view(visual, window, |view, _, _| match view.route() {
        Route::Draft { draft_id, .. } => Some(draft_id.clone()),
        _ => None,
    })
}

fn reset_to_thread(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    with_main_view(visual, window, |view, window, cx| {
        view.open_route(
            Route::Thread {
                environment_id: ENV_ID.to_string(),
                thread_id: THREAD_ID.to_string(),
            },
            window,
            cx,
        );
        let root = view.root_focus().clone();
        window.focus(&root, cx);
    });
    support::draw(visual);
}

#[gpui::test]
fn b150_a37_last_matching_shortcut_wins_in_window(cx: &mut TestAppContext) {
    let first_rules = vec![
        rule(SIDEBAR_SHOW_HIDE_ACTION, "primary+k", None),
        rule(NEW_THREAD_ACTION, "primary+k", None),
    ];
    let (_dir, window, mut visual) = open_window(cx, "last-wins", 1100, 700, first_rules, vec![]);
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_some());
    support::press(&mut visual, primary_key("k"));
    support::draw(&mut visual);
    assert!(draft_id(&mut visual, window).is_some());
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_some());

    reset_to_thread(&mut visual, window);
    let reversed = vec![
        rule(NEW_THREAD_ACTION, "primary+k", None),
        rule(SIDEBAR_SHOW_HIDE_ACTION, "control+k", None),
    ];
    with_main_view(&mut visual, window, |view, _, cx| {
        view.apply_environment_data(EnvironmentViewData::Live(env_parts(reversed, vec![])), cx);
    });
    support::draw(&mut visual);
    support::press(&mut visual, "ctrl-k");
    support::draw(&mut visual);
    assert!(draft_id(&mut visual, window).is_none());
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_none());
}

#[gpui::test]
fn b151_b152_a42_condition_and_plus_minus_chords_work_in_window(cx: &mut TestAppContext) {
    let rules = vec![
        rule(
            NEW_THREAD_ACTION,
            "primary+-",
            Some("not preview_focused and (terminal_not_focused or editable_field_focused)"),
        ),
        rule(SIDEBAR_SHOW_HIDE_ACTION, "primary+plus", None),
    ];
    let (_dir, window, mut visual) = open_window(cx, "cond-plus-minus", 1100, 700, rules, vec![]);
    support::press(&mut visual, primary_key("-"));
    support::draw(&mut visual);
    assert!(draft_id(&mut visual, window).is_some());

    reset_to_thread(&mut visual, window);
    with_main_view(&mut visual, window, |view, window, cx| {
        view.toggle_work_panel(window, cx);
    });
    support::draw(&mut visual);
    let panel = visual
        .debug_bounds(WORK_PANEL_PANEL_ID)
        .expect("work panel bounds");
    visual.simulate_click(panel.center(), Modifiers::none());
    support::draw(&mut visual);
    let focused = with_main_view(&mut visual, window, |view, window, _| {
        view.work_panel_has_focus(window)
    });
    assert!(focused);
    support::press(&mut visual, primary_key("-"));
    support::draw(&mut visual);
    assert!(draft_id(&mut visual, window).is_none());

    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_some());
    support::press(&mut visual, primary_key("+"));
    support::draw(&mut visual);
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_none());
}

#[gpui::test]
fn b159_a43_unreadable_binding_notice_shows_once_across_reconnect(cx: &mut TestAppContext) {
    let problems = vec![
        KeyboardBindingProblem {
            kind: "unreadable-rule".to_string(),
            place: 1,
            message: "first unreadable rule problem".to_string(),
        },
        KeyboardBindingProblem {
            kind: "unreadable-rule".to_string(),
            place: 2,
            message: "second unreadable rule problem".to_string(),
        },
    ];
    let (_dir, window, mut visual) = open_window(
        cx,
        "problem-notice",
        1100,
        700,
        default_binding_rules(),
        problems.clone(),
    );
    support::draw(&mut visual);
    assert!(visual.debug_bounds("notice-item-0").is_some());
    assert!(visual.debug_bounds("notice-item-1").is_none());
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("first unreadable rule problem"));
    assert!(!tree.contains("second unreadable rule problem"));

    let parts_same = env_parts(default_binding_rules(), problems);
    with_main_view(&mut visual, window, |view, _, cx| {
        view.apply_environment_data(EnvironmentViewData::NotLive(Arc::clone(&parts_same)), cx);
        view.apply_environment_data(EnvironmentViewData::Live(parts_same), cx);
    });
    support::draw(&mut visual);
    assert!(visual.debug_bounds("notice-item-1").is_none());

    let changed = vec![KeyboardBindingProblem {
        kind: "unreadable-rule".to_string(),
        place: 1,
        message: "changed unreadable rule problem".to_string(),
    }];
    with_main_view(&mut visual, window, |view, _, cx| {
        view.apply_environment_data(
            EnvironmentViewData::Live(env_parts(default_binding_rules(), changed)),
            cx,
        );
    });
    support::draw(&mut visual);
    assert!(support::a11y_tree(&mut visual).contains("changed unreadable rule problem"));
}

#[gpui::test]
fn light_dark_theme_and_overflow_scrolling_on_keyboard_bindings_page(cx: &mut TestAppContext) {
    let mut rules = default_binding_rules();
    for index in 0..12 {
        let key = char::from(b'a' + (index as u8));
        rules.push(rule(
            NEW_THREAD_ACTION,
            &format!("primary+alt+{key}"),
            Some(NEW_THREAD_DEFAULT_CONDITION),
        ));
    }
    let (_dir, window, mut visual) = open_window(cx, "theme-overflow", 800, 420, rules, vec![]);
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_settings(Some(SettingsPageId::KeyboardBindings), window, cx);
    });
    support::draw(&mut visual);
    assert!(visual.debug_bounds(KEYBOARD_BINDINGS_PAGE_ID).is_some());
    assert!(
        visual
            .debug_bounds("scroll-bar-keyboard-bindings-page")
            .is_some()
    );
    assert!(support::bounds_of(&mut visual, &binding_row_id(0)).is_some());
    assert!(support::bounds_of(&mut visual, &binding_row_id(13)).is_some());
    assert_eq!(
        visual.update(|_, app| *app.global::<Theme>()),
        Theme::light()
    );

    let look_nav = visual.debug_bounds("settings-nav-look").expect("look nav");
    visual.simulate_click(look_nav.center(), Modifiers::none());
    support::draw(&mut visual);
    let dark_btn = visual
        .debug_bounds("settings-appearance-dark")
        .expect("dark mode");
    visual.simulate_click(dark_btn.center(), Modifiers::none());
    support::draw(&mut visual);
    assert_eq!(
        visual.update(|_, app| *app.global::<Theme>()),
        Theme::dark()
    );
    assert_eq!(
        visual
            .update(|_, app| *app.global::<DevicePreferences>())
            .appearance_mode,
        AppearanceMode::Dark
    );

    let kb_nav = visual
        .debug_bounds("settings-nav-keyboard")
        .expect("keyboard nav");
    visual.simulate_click(kb_nav.center(), Modifiers::none());
    support::draw(&mut visual);
    assert!(visual.debug_bounds(KEYBOARD_BINDINGS_PAGE_ID).is_some());
    assert!(support::bounds_of(&mut visual, &binding_row_id(0)).is_some());
}

#[gpui::test]
fn h4_h5_l3_altgr_focused_button_and_draft_empty_composer_in_window(cx: &mut TestAppContext) {
    let rules = vec![
        rule(SIDEBAR_SHOW_HIDE_ACTION, "enter", None),
        rule(
            NEW_THREAD_ACTION,
            "primary+k",
            Some("empty_composer_focused"),
        ),
        rule(
            raktar_app::environment_bindings::WORK_PANEL_SHOW_HIDE_ACTION,
            "primary+alt+b",
            None,
        ),
    ];
    let (_dir, window, mut visual) = open_window(cx, "h4-h5-l3", 1100, 700, rules, vec![]);
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_some());

    // H5: Enter on focused sidebar-toggle activates button once (does not double-toggle).
    with_main_view(&mut visual, window, |view, window, cx| {
        let toggle = view.sidebar_toggle_focus().clone();
        window.focus(&toggle, cx);
    });
    support::draw(&mut visual);
    assert!(visual.debug_bounds(SIDEBAR_TOGGLE_ID).is_some());
    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_none());

    // H4 + M1: On a ready Thread route (where work panel can open), AltGr+B with
    // prefer_character_input true yields in both focused and unfocused composer,
    // while prefer_character_input false opens the work panel in both states.
    with_main_view(&mut visual, window, |view, window, cx| {
        let composer = view.composer_view().expect("thread composer");
        composer.update(cx, |composer, cx| composer.focus(window, cx));
    });
    support::draw(&mut visual);
    visual.simulate_event(KeyDownEvent {
        keystroke: Keystroke::parse(primary_key("alt-b")).expect("altgr focused"),
        is_held: false,
        prefer_character_input: true,
    });
    support::draw(&mut visual);
    assert!(visual.debug_bounds(WORK_PANEL_PANEL_ID).is_none());

    visual.simulate_event(KeyDownEvent {
        keystroke: Keystroke::parse(primary_key("alt-b")).expect("chord focused"),
        is_held: false,
        prefer_character_input: false,
    });
    support::draw(&mut visual);
    assert!(visual.debug_bounds(WORK_PANEL_PANEL_ID).is_some());
    with_main_view(&mut visual, window, |view, window, cx| {
        view.toggle_work_panel(window, cx);
        let root = view.root_focus().clone();
        window.focus(&root, cx);
    });
    support::draw(&mut visual);
    assert!(visual.debug_bounds(WORK_PANEL_PANEL_ID).is_none());

    visual.simulate_event(KeyDownEvent {
        keystroke: Keystroke::parse(primary_key("alt-b")).expect("altgr unfocused"),
        is_held: false,
        prefer_character_input: true,
    });
    support::draw(&mut visual);
    assert!(visual.debug_bounds(WORK_PANEL_PANEL_ID).is_none());

    visual.simulate_event(KeyDownEvent {
        keystroke: Keystroke::parse(primary_key("alt-b")).expect("chord unfocused"),
        is_held: false,
        prefer_character_input: false,
    });
    support::draw(&mut visual);
    assert!(visual.debug_bounds(WORK_PANEL_PANEL_ID).is_some());

    // L3: On a Draft route with text, empty_composer_focused stays false.
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_route(Route::Home, window, cx);
    });
    support::draw(&mut visual);
    let draft_before = draft_id(&mut visual, window).expect("home opens draft");
    visual.simulate_keystrokes("hello");
    support::draw(&mut visual);
    support::press(&mut visual, primary_key("k"));
    support::draw(&mut visual);
    assert_eq!(draft_id(&mut visual, window), Some(draft_before));
}

#[gpui::test]
fn m4_clear_returns_focus_to_same_row_shortcut_control(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) =
        open_window(cx, "m4-focus", 1100, 700, default_binding_rules(), vec![]);
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_settings(Some(SettingsPageId::KeyboardBindings), window, cx);
    });
    support::draw(&mut visual);
    let clear = support::bounds_of(&mut visual, &binding_clear_id(0)).expect("clear");
    visual.simulate_click(clear.center(), Modifiers::none());
    support::draw(&mut visual);
    let record_focused = with_main_view(&mut visual, window, |view, window, cx| {
        let page = view
            .settings_screen()
            .read(cx)
            .keyboard_bindings_page()
            .clone();
        page.read(cx)
            .tab_stops()
            .first()
            .is_some_and(|handle| handle.is_focused(window))
    });
    assert!(record_focused);
    assert!(support::bounds_of(&mut visual, &binding_record_id(0)).is_some());
}
