mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, AppContext, Context, Modifiers, ScrollDelta, ScrollEvent, TestAppContext,
    VisualTestContext, Window, point,
};
use raktar_app::draft_view::DRAFT_VIEW_ID;
use raktar_app::environment_bindings::KeyboardBindings;
use raktar_app::environment_data::EnvironmentViewData;
use raktar_app::environment_parts::{EnvironmentParts, LocalAgentSettings};
use raktar_app::home_view::HOME_ADD_CONTROL_ID;
use raktar_app::launcher::{LauncherConfig, LocalServerLauncher};
use raktar_app::local_connection::LocalConnectionView;
use raktar_app::main_window::{AppRuntime, MainWindow, open_main_window};
use raktar_app::route_view::{CatalogData, ProjectRow, Route};
use raktar_app::shell_runner::{ShellEvent, ShellHandle, ShellSnapshot};
use raktar_app::shortcuts::{GPUI_PRIMARY_MACOS, GPUI_PRIMARY_OTHER, Platform};
use raktar_app::sidebar_view::{SIDEBAR_PANEL_ID, SIDEBAR_TOGGLE_ID};
use raktar_app::storage::{FileStateStore, PREFERENCES_FILE};
use raktar_app::supervision::{StartupFailureKind, SupervisionEffect};
use raktar_app::text_field::Position;
use raktar_app::welcome_gate_model::{LocalSettingsState, WelcomeOutput};
use raktar_app::welcome_gate_texts as gate_texts;
use raktar_app::welcome_gate_view::{
    WELCOME_AGENT_CHECKING_ID, WELCOME_COLUMN_MAX_WIDTH, WELCOME_GATE_ID,
    WELCOME_OPEN_PROVIDERS_ID, WELCOME_PENDING_ID, WELCOME_RECOVERY_COLUMN_ID, WELCOME_RECOVERY_ID,
    WELCOME_RELOAD_ID, WELCOME_RETRY_ID, WELCOME_START_PRIMARY_ID, WELCOME_START_WITHOUT_AGENT_ID,
};
use raktar_app::window_placement::{Placement, PlacementTracker};
use raktar_client::{CatalogPhase, ConnectionState, ConnectionUpdate};
use serde_json::{Value, json};

static NEXT_ID: AtomicU64 = AtomicU64::new(0);
const WAIT_LIMIT: Duration = Duration::from_secs(5);
const WAIT_STEP: Duration = Duration::from_millis(10);
const ZERO: Duration = Duration::ZERO;

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-app-gate-{name}-{}-{id}",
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
    prepare: impl FnOnce(&Path),
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let dir = TempDir::new(name);
    prepare(dir.path());
    open_window_in(cx, dir, width, height, None)
}
fn open_window_with_shell(
    cx: &mut TestAppContext,
    name: &str,
    width: i32,
    height: i32,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let dir = TempDir::new(name);
    let launcher = LocalServerLauncher::with_binary(
        LauncherConfig::new(dir.path().to_path_buf()),
        PathBuf::from("unused-server.exe"),
    )
    .expect("create launcher");
    let shell = raktar_app::shell_connection::LocalConnectionShell::new(launcher);
    let handle = ShellHandle::spawn(shell, Instant::now()).expect("spawn shell worker");
    support::wait_for_first_worker_snapshot(&handle);
    open_window_in(cx, dir, width, height, Some(handle))
}
fn open_window_in(
    cx: &mut TestAppContext,
    dir: TempDir,
    width: i32,
    height: i32,
    shell: Option<ShellHandle>,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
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
            shell,
            PlacementTracker::new(placement),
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
fn click(visual: &mut VisualTestContext, selector: &'static str) {
    let bounds = visual.debug_bounds(selector).expect("control bounds");
    visual.simulate_click(bounds.center(), Modifiers::none());
    support::draw(visual);
}

fn poll_at(visual: &mut VisualTestContext, window: AnyWindowHandle, now: Duration) {
    with_main_view(visual, window, |view, _window, cx| {
        view.poll_at(now, cx);
    });
    support::draw(visual);
}

fn connected_snapshot() -> ShellEvent {
    let view = LocalConnectionView::initial().apply_update(ConnectionUpdate {
        state: ConnectionState::Connected,
        failure: None,
        retry_delay: None,
        identity: Some("env-1".to_string()),
    });
    ShellEvent::Snapshot(ShellSnapshot {
        view,
        server_ready: true,
        readiness_seen: true,
    })
}
fn connect(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_shell_event(connected_snapshot(), ZERO, cx);
        view.poll_at(ZERO, cx);
    });
    support::draw(visual);
}

fn empty_catalog() -> CatalogData {
    CatalogData {
        phase: CatalogPhase::Live,
        projects: Vec::new().into(),
        threads: Vec::new().into(),
    }
}

fn project_catalog() -> CatalogData {
    CatalogData {
        phase: CatalogPhase::Live,
        projects: vec![ProjectRow {
            project_id: "p1".to_string(),
            title: "Harbor Notes".to_string(),
            workspace_root: "/work".to_string(),
            updated_at: "2027-01-01T00:00:00Z".parse().ok(),
        }]
        .into(),
        threads: Vec::new().into(),
    }
}

fn apply_catalog(visual: &mut VisualTestContext, window: AnyWindowHandle, data: CatalogData) {
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_catalog_data(data, cx);
    });
    support::draw(visual);
}

fn record(
    status: &str,
    found: bool,
    message: Option<&str>,
    version: Option<&str>,
    sign_in: &str,
) -> Value {
    json!({
        "provider_id": "local-acp",
        "status": status,
        "found": found,
        "version": version,
        "sign_in_status": sign_in,
        "message": message,
        "checked_at": "2027-01-01T00:00:00Z",
        "models": [{"id": "default", "name": "Default", "default_flag": true}]
    })
}

fn ready_record() -> Value {
    record(
        "ready",
        true,
        Some("Ready to work"),
        Some("1.2.3"),
        "unknown",
    )
}

fn checking_record() -> Value {
    record("warning", false, None, None, "unknown")
}

fn agent_settings(display_name: Option<&str>) -> LocalAgentSettings {
    LocalAgentSettings {
        provider_id: "local-acp".to_string(),
        enabled: true,
        display_name: display_name.map(str::to_string),
        executable: String::new(),
        arguments: Vec::new(),
        environment_variables: Vec::new(),
    }
}

fn environment_data(record: Value, display_name: Option<&str>) -> EnvironmentViewData {
    environment_data_with_report(
        record,
        display_name,
        json!({"start_folder": "/work", "start_folder_name": "work"}),
    )
}

fn environment_data_with_report(
    record: Value,
    display_name: Option<&str>,
    report: Value,
) -> EnvironmentViewData {
    let parts = EnvironmentParts {
        environment_profile: Arc::new(json!({
            "environment_identity": "env-1",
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
        provider_records: Arc::new(json!([record])),
        local_agent_settings: Arc::new(vec![agent_settings(display_name)]),
        startup_report: Arc::new(Some(report)),
    };
    EnvironmentViewData::Live(Arc::new(parts))
}

fn primary_key(key: &str) -> String {
    let primary = match Platform::current() {
        Platform::MacOs => GPUI_PRIMARY_MACOS,
        Platform::Other => GPUI_PRIMARY_OTHER,
    };
    format!("{primary}-{key}")
}

fn deliver_gate_facts(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    record: Value,
    display_name: Option<&str>,
) {
    apply_catalog(visual, window, empty_catalog());
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_shell_event(
            ShellEvent::Environment(environment_data(record, display_name)),
            ZERO,
            cx,
        );
        view.poll_at(ZERO, cx);
    });
    support::draw(visual);
}

fn deliver_environment(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    record: Value,
    display_name: Option<&str>,
) {
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_shell_event(
            ShellEvent::Environment(environment_data(record, display_name)),
            ZERO,
            cx,
        );
        view.poll_at(ZERO, cx);
    });
    support::draw(visual);
}

fn wait_for(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    now: Duration,
    mut done: impl FnMut(&MainWindow) -> bool,
) -> bool {
    let started = Instant::now();
    while started.elapsed() < WAIT_LIMIT {
        poll_at(visual, window, now);
        let ready = with_main_view(visual, window, |view, _window, _cx| done(view));
        if ready {
            return true;
        }
        std::thread::sleep(WAIT_STEP);
    }
    false
}

fn a11y(visual: &mut VisualTestContext) -> String {
    support::a11y_tree(visual)
}

#[gpui::test]
fn b16_a9_pending_shows_home_loading_and_never_flashes_the_empty_home_view(
    cx: &mut TestAppContext,
) {
    let (_dir, window, mut visual) = open_window(cx, "pending", 1100, 780, |_| {});
    connect(&mut visual, window);
    assert!(visual.debug_bounds(WELCOME_PENDING_ID).is_some());
    assert!(visual.debug_bounds(WELCOME_GATE_ID).is_none());
    assert!(visual.debug_bounds(HOME_ADD_CONTROL_ID).is_none());
    assert!(a11y(&mut visual).contains(raktar_app::texts::ROUTE_LOADING_TEXT));
    apply_catalog(&mut visual, window, empty_catalog());
    assert!(visual.debug_bounds(WELCOME_PENDING_ID).is_some());
    assert!(visual.debug_bounds(HOME_ADD_CONTROL_ID).is_none());
    assert!(visual.debug_bounds(WELCOME_GATE_ID).is_none());
    deliver_environment(&mut visual, window, checking_record(), Some("Agent"));
    assert!(visual.debug_bounds(WELCOME_GATE_ID).is_some());
    assert!(visual.debug_bounds(WELCOME_PENDING_ID).is_none());
    assert!(visual.debug_bounds(HOME_ADD_CONTROL_ID).is_none());
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_none());
    assert!(visual.debug_bounds(SIDEBAR_TOGGLE_ID).is_none());
}

#[gpui::test]
fn b17_b19_a9_workspace_with_a_project_skips_without_a_gate_flash(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "skip", 1100, 780, |_| {});
    connect(&mut visual, window);
    apply_catalog(&mut visual, window, project_catalog());
    assert!(visual.debug_bounds(WELCOME_PENDING_ID).is_some());
    assert!(visual.debug_bounds(WELCOME_GATE_ID).is_none());
    deliver_environment(&mut visual, window, checking_record(), Some("Agent"));
    assert!(visual.debug_bounds(WELCOME_GATE_ID).is_none());
    assert!(visual.debug_bounds(DRAFT_VIEW_ID).is_some());
    let route = with_main_view(&mut visual, window, |view, _window, _cx| {
        view.route().clone()
    });
    assert!(matches!(route, Route::Draft { .. }));
}

#[gpui::test]
fn b21_b22_b23_b24_b26_e15_agent_fields_update_and_focus_moves(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "agent-update", 1100, 780, |_| {});
    connect(&mut visual, window);
    deliver_gate_facts(&mut visual, window, checking_record(), Some("Agent"));
    assert!(visual.debug_bounds(WELCOME_AGENT_CHECKING_ID).is_some());
    assert!(a11y(&mut visual).contains(gate_texts::CHECKING_NOTE));
    assert!(a11y(&mut visual).contains("Status: Checking"));
    assert!(
        visual
            .debug_bounds(WELCOME_START_WITHOUT_AGENT_ID)
            .is_some()
    );
    assert!(visual.debug_bounds(WELCOME_OPEN_PROVIDERS_ID).is_some());
    let focused = with_main_view(&mut visual, window, |view, window, _cx| {
        view.welcome_start_without_agent_focus().is_focused(window)
    });
    assert!(focused);
    deliver_environment(&mut visual, window, ready_record(), Some("Agent"));
    assert!(visual.debug_bounds(WELCOME_AGENT_CHECKING_ID).is_none());
    assert!(
        visual
            .debug_bounds(WELCOME_START_WITHOUT_AGENT_ID)
            .is_none()
    );
    assert!(visual.debug_bounds(WELCOME_OPEN_PROVIDERS_ID).is_none());
    let tree = a11y(&mut visual);
    assert!(tree.contains("Status: Ready"));
    assert!(tree.contains("Message: Ready to work"));
    assert!(tree.contains("Version: 1.2.3"));
    assert!(tree.contains("Sign-in: Unknown"));
    let focused = with_main_view(&mut visual, window, |view, window, _cx| {
        view.welcome_start_primary_focus().is_focused(window)
    });
    assert!(focused);
}

#[gpui::test]
fn b21_e15_warning_record_shows_words_and_start_without_agent_leaves(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "warning", 1100, 780, |_| {});
    connect(&mut visual, window);
    let warning = record(
        "warning",
        true,
        Some("Sign-in is needed"),
        Some("2.0.1"),
        "unauthenticated",
    );
    deliver_gate_facts(&mut visual, window, warning, Some("My Agent"));
    let tree = a11y(&mut visual);
    assert!(tree.contains("My Agent"));
    assert!(tree.contains("Status: Warning"));
    assert!(tree.contains("Sign-in: Sign-in required"));
    assert!(tree.contains("Message: Sign-in is needed"));
    assert!(tree.contains("Version: 2.0.1"));
    assert!(visual.debug_bounds(WELCOME_START_PRIMARY_ID).is_some());
    click(&mut visual, WELCOME_START_PRIMARY_ID);
    assert!(visual.debug_bounds(WELCOME_GATE_ID).is_some());
    click(&mut visual, WELCOME_START_WITHOUT_AGENT_ID);
    assert!(visual.debug_bounds(WELCOME_GATE_ID).is_none());
    assert!(visual.debug_bounds(HOME_ADD_CONTROL_ID).is_some());
}

#[gpui::test]
fn b23_b25_primary_start_leaves_the_gate_for_the_empty_home_view(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "primary", 1100, 780, |_| {});
    connect(&mut visual, window);
    deliver_gate_facts(&mut visual, window, ready_record(), Some("Agent"));
    click(&mut visual, WELCOME_START_PRIMARY_ID);
    assert!(visual.debug_bounds(WELCOME_GATE_ID).is_none());
    assert!(visual.debug_bounds(HOME_ADD_CONTROL_ID).is_some());
    apply_catalog(&mut visual, window, empty_catalog());
    assert!(visual.debug_bounds(WELCOME_GATE_ID).is_none());
    assert!(visual.debug_bounds(HOME_ADD_CONTROL_ID).is_some());
}

#[gpui::test]
fn b51_a21_open_providers_control_returns_to_gate_with_new_state(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "providers", 1100, 780, |_| {});
    connect(&mut visual, window);
    deliver_gate_facts(&mut visual, window, checking_record(), Some("Agent"));
    click(&mut visual, WELCOME_OPEN_PROVIDERS_ID);
    assert!(visual.debug_bounds("settings-screen").is_some());
    assert!(visual.debug_bounds("settings-page-providers").is_some());
    let history = with_main_view(&mut visual, window, |view, _window, _cx| {
        view.route_history().entries().len()
    });
    assert_eq!(history, 1);
    click(&mut visual, "settings-close");
    poll_at(&mut visual, window, ZERO);
    assert!(visual.debug_bounds(WELCOME_GATE_ID).is_some());
    deliver_environment(&mut visual, window, ready_record(), Some("Agent"));
    assert!(visual.debug_bounds(WELCOME_OPEN_PROVIDERS_ID).is_none());
    assert!(a11y(&mut visual).contains("Status: Ready"));
}

#[gpui::test]
fn e13_a24_unreadable_settings_offer_retry_and_retry_reads_again(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_window(cx, "settings-retry", 1100, 780, |path| {
        fs::create_dir(path.join(PREFERENCES_FILE)).expect("unreadable settings");
    });
    assert_eq!(
        with_main_view(&mut visual, window, |view, _window, _cx| {
            view.welcome_local_settings_state()
        }),
        LocalSettingsState::Failed
    );
    connect(&mut visual, window);
    deliver_gate_facts(&mut visual, window, checking_record(), Some("Agent"));
    assert!(visual.debug_bounds(WELCOME_RETRY_ID).is_some());
    assert!(a11y(&mut visual).contains(gate_texts::SETTINGS_RECOVERY_HEADING));
    let focused = with_main_view(&mut visual, window, |view, window, _cx| {
        view.welcome_retry_focus().is_focused(window)
    });
    assert!(focused);
    click(&mut visual, WELCOME_RETRY_ID);
    let reading = with_main_view(&mut visual, window, |view, _window, _cx| {
        (
            view.welcome_local_settings_state(),
            view.welcome_gate_output(),
        )
    });
    assert_eq!(reading.0, LocalSettingsState::Reading);
    assert_eq!(
        reading.1,
        WelcomeOutput::RecoveryRetry {
            retry_enabled: false
        }
    );
    assert!(wait_for(&mut visual, window, ZERO, |view| matches!(
        view.welcome_gate_output(),
        WelcomeOutput::RecoveryRetry {
            retry_enabled: true
        }
    )));
    let prefs_path = dir.path().join(PREFERENCES_FILE);
    fs::remove_dir(&prefs_path).expect("remove unreadable dir");
    fs::write(&prefs_path, br#"{"appearance_mode":"dark"}"#).expect("write settings");
    click(&mut visual, WELCOME_RETRY_ID);
    assert!(wait_for(&mut visual, window, ZERO, |view| matches!(
        view.welcome_gate_output(),
        WelcomeOutput::Gate(_)
    )));
    assert!(visual.debug_bounds(WELCOME_GATE_ID).is_some());
    assert!(visual.debug_bounds(WELCOME_RECOVERY_ID).is_none());
}

#[gpui::test]
fn e13_unreadable_settings_block_a_preference_write(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_window(cx, "settings-block", 1100, 780, |path| {
        fs::write(path.join(PREFERENCES_FILE), b"{not json").expect("broken settings");
    });
    connect(&mut visual, window);
    let prefs_path = dir.path().join(PREFERENCES_FILE);
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_settings(None, window, cx);
    });
    support::draw(&mut visual);
    click(&mut visual, "settings-nav-look");
    click(&mut visual, "settings-appearance-dark");
    assert_eq!(fs::read(&prefs_path).expect("file stays"), b"{not json");
    click(&mut visual, "settings-close");
    poll_at(&mut visual, window, ZERO);
    assert!(visual.debug_bounds(WELCOME_RETRY_ID).is_some());
}

#[gpui::test]
fn e14_a11_reload_clears_recovery_and_times_out_again(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "reload", 1100, 780, |_| {});
    connect(&mut visual, window);
    assert!(visual.debug_bounds(WELCOME_PENDING_ID).is_some());
    poll_at(&mut visual, window, Duration::from_secs(3));
    assert!(visual.debug_bounds(WELCOME_PENDING_ID).is_some());
    poll_at(&mut visual, window, Duration::from_secs(4));
    assert!(visual.debug_bounds(WELCOME_RELOAD_ID).is_some());
    assert!(a11y(&mut visual).contains(gate_texts::CONNECTION_RECOVERY_HEADING));
    click(&mut visual, WELCOME_RELOAD_ID);
    assert!(visual.debug_bounds(WELCOME_RELOAD_ID).is_none());
    assert!(visual.debug_bounds(WELCOME_PENDING_ID).is_some());
    let four = Duration::from_secs(4);
    assert!(wait_for(&mut visual, window, four, |view| {
        view.welcome_local_settings_state() == LocalSettingsState::Ready
    }));
    poll_at(&mut visual, window, four);
    assert!(visual.debug_bounds(WELCOME_PENDING_ID).is_some());
    poll_at(&mut visual, window, Duration::from_secs(8));
    assert!(visual.debug_bounds(WELCOME_RELOAD_ID).is_some());
    click(&mut visual, WELCOME_RELOAD_ID);
    assert!(visual.debug_bounds(WELCOME_RELOAD_ID).is_none());
    deliver_gate_facts(&mut visual, window, checking_record(), Some("Agent"));
    assert!(wait_for(
        &mut visual,
        window,
        Duration::from_secs(8),
        |view| { matches!(view.welcome_gate_output(), WelcomeOutput::Gate(_)) }
    ));
    assert!(visual.debug_bounds(WELCOME_RELOAD_ID).is_none());
    assert!(visual.debug_bounds(WELCOME_GATE_ID).is_some());
}

#[gpui::test]
fn e14_reload_ignores_old_facts_until_the_retry_mark(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window_with_shell(cx, "reload-order", 1100, 780);
    connect(&mut visual, window);
    let four = Duration::from_secs(4);
    poll_at(&mut visual, window, four);
    assert!(visual.debug_bounds(WELCOME_RELOAD_ID).is_some());
    click(&mut visual, WELCOME_RELOAD_ID);
    apply_catalog(&mut visual, window, empty_catalog());
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(
            ShellEvent::Environment(environment_data(checking_record(), Some("Agent"))),
            ZERO,
            cx,
        );
    });
    assert!(wait_for(&mut visual, window, four, |view| {
        view.welcome_local_settings_state() == LocalSettingsState::Ready
            && !view.welcome_reload_waiting()
    }));
    poll_at(&mut visual, window, four);
    assert!(visual.debug_bounds(WELCOME_PENDING_ID).is_some());
    apply_catalog(&mut visual, window, empty_catalog());
    deliver_environment(&mut visual, window, checking_record(), Some("Agent"));
    assert!(wait_for(&mut visual, window, four, |view| {
        matches!(view.welcome_gate_output(), WelcomeOutput::Gate(_))
    }));
    assert!(visual.debug_bounds(WELCOME_GATE_ID).is_some());
}

#[gpui::test]
fn e14_startup_failure_shows_shell_error_view_and_not_the_reload_notice(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "startup-failure", 1100, 780, |_| {});
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(
            ShellEvent::Effects(vec![SupervisionEffect::ReportStartupFailure(
                StartupFailureKind::RepeatedEarlyExit,
            )]),
            Duration::from_secs(10),
            cx,
        );
        view.poll_at(Duration::from_secs(10), cx);
    });
    support::draw(&mut visual);
    let output = with_main_view(&mut visual, window, |view, _window, _cx| {
        view.welcome_gate_output()
    });
    assert_eq!(output, WelcomeOutput::RecoveryReload);
    assert!(visual.debug_bounds(WELCOME_RELOAD_ID).is_none());
    assert!(visual.debug_bounds(WELCOME_GATE_ID).is_none());
    assert!(visual.debug_bounds(WELCOME_PENDING_ID).is_none());
}

#[gpui::test]
fn b52_a22_small_window_scrolls_and_keeps_primary_action_last(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "small", 400, 360, |_| {});
    connect(&mut visual, window);
    let long = "x".repeat(160);
    let record = record("warning", true, Some(&long), Some(&long), "unauthenticated");
    deliver_gate_facts(&mut visual, window, record, Some(&long));
    assert!(visual.debug_bounds(WELCOME_GATE_ID).is_some());
    assert!(visual.debug_bounds("top-bar-drag").is_some());
    if cfg!(not(target_os = "macos")) {
        assert!(visual.debug_bounds("window-close").is_some());
    }
    assert!(visual.debug_bounds(SIDEBAR_PANEL_ID).is_none());
    let providers = visual
        .debug_bounds(WELCOME_OPEN_PROVIDERS_ID)
        .expect("providers control");
    let without = visual
        .debug_bounds(WELCOME_START_WITHOUT_AGENT_ID)
        .expect("without agent control");
    let primary = visual
        .debug_bounds(WELCOME_START_PRIMARY_ID)
        .expect("primary control");
    assert!(providers.origin.y < without.origin.y);
    assert!(without.origin.y < primary.origin.y);
    let column = visual.debug_bounds("welcome-gate-column").expect("column");
    let before = visual
        .debug_bounds(WELCOME_START_PRIMARY_ID)
        .expect("primary before scroll");
    visual.simulate_mouse_move(
        column.center(),
        None::<gpui::MouseButton>,
        Modifiers::none(),
    );
    support::draw(&mut visual);
    visual.simulate_event(ScrollEvent {
        position: column.center(),
        delta: ScrollDelta::Lines(point(0.0, -20.0)),
        ..Default::default()
    });
    support::draw(&mut visual);
    let after = visual
        .debug_bounds(WELCOME_START_PRIMARY_ID)
        .expect("primary after scroll");
    assert!(after.origin.y < before.origin.y);
}

#[gpui::test]
fn o1_o2_app_mark_keeps_the_gate_hidden_after_skip_and_empty_catalog(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "o1-skip", 1100, 780, |_| {});
    connect(&mut visual, window);
    apply_catalog(&mut visual, window, project_catalog());
    deliver_environment(&mut visual, window, checking_record(), Some("Agent"));
    assert!(visual.debug_bounds(WELCOME_GATE_ID).is_none());
    let route = with_main_view(&mut visual, window, |view, _window, _cx| {
        view.route().clone()
    });
    assert!(matches!(route, Route::Draft { .. }));
    apply_catalog(&mut visual, window, empty_catalog());
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(connected_snapshot(), ZERO, cx);
        view.poll_at(ZERO, cx);
    });
    with_main_view(&mut visual, window, |view, window, cx| {
        view.replace_route(Route::Home, window, cx);
        view.poll_at(ZERO, cx);
    });
    support::draw(&mut visual);
    let output = with_main_view(&mut visual, window, |view, _window, _cx| {
        view.welcome_gate_output()
    });
    assert_eq!(output, WelcomeOutput::Skipped);
    assert!(visual.debug_bounds(WELCOME_GATE_ID).is_none());
    assert!(visual.debug_bounds(WELCOME_PENDING_ID).is_none());
    assert!(visual.debug_bounds(HOME_ADD_CONTROL_ID).is_some());
}

#[gpui::test]
fn o3_open_settings_blocks_the_home_draft_until_the_gate_mark(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "o3-settings", 1100, 780, |_| {});
    connect(&mut visual, window);
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_settings(None, window, cx);
    });
    support::draw(&mut visual);
    apply_catalog(&mut visual, window, project_catalog());
    let report = json!({
        "start_folder": "/work",
        "start_folder_name": "work",
        "startup_project": "p1",
        "startup_project_created": true
    });
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(
            ShellEvent::Environment(environment_data_with_report(
                checking_record(),
                Some("Agent"),
                report,
            )),
            ZERO,
            cx,
        );
        view.poll_at(ZERO, cx);
    });
    support::draw(&mut visual);
    assert!(visual.debug_bounds("settings-screen").is_some());
    let route = with_main_view(&mut visual, window, |view, _window, _cx| {
        view.route().clone()
    });
    assert_eq!(route, Route::Home);
    assert!(visual.debug_bounds(DRAFT_VIEW_ID).is_none());
    click(&mut visual, "settings-close");
    poll_at(&mut visual, window, ZERO);
    assert!(visual.debug_bounds(WELCOME_GATE_ID).is_some());
    assert!(visual.debug_bounds(DRAFT_VIEW_ID).is_none());
}

#[gpui::test]
fn e13_o4_unreadable_settings_notice_names_path_and_copies_it(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = open_window(cx, "o4-path", 1100, 780, |path| {
        fs::create_dir(path.join(PREFERENCES_FILE)).expect("unreadable settings");
    });
    connect(&mut visual, window);
    assert!(visual.debug_bounds(WELCOME_RECOVERY_ID).is_some());
    let root = visual
        .debug_bounds(WELCOME_RECOVERY_ID)
        .expect("recovery root");
    let column = visual
        .debug_bounds(WELCOME_RECOVERY_COLUMN_ID)
        .expect("recovery column");
    assert!(column.size.width.as_f32() <= WELCOME_COLUMN_MAX_WIDTH);
    assert!((column.center().x.as_f32() - root.center().x.as_f32()).abs() <= 1.0);
    let expected = dir
        .path()
        .join(PREFERENCES_FILE)
        .to_string_lossy()
        .into_owned();
    let tree = a11y(&mut visual);
    assert!(tree.contains(gate_texts::SETTINGS_PATH_LABEL));
    assert!(tree.contains("delete it to start with the default values"));
    let escaped = expected.replace('\\', "\\\\").replace('"', "\\\"");
    assert!(tree.contains(&escaped));
    let field = with_main_view(&mut visual, window, |view, _window, _cx| {
        view.welcome_settings_path_field()
    })
    .expect("path field");
    assert_eq!(field.read_with(&visual, |view, _cx| view.value()), expected);
    assert_eq!(
        field.read_with(&visual, |view, _cx| view.cursor()),
        Position::new(0, 0)
    );
    field.update_in(&mut visual, |field, window, cx| {
        field.focus(window, cx);
    });
    support::draw(&mut visual);
    let keys = format!("{} {}", primary_key("a"), primary_key("c"));
    visual.simulate_keystrokes(&keys);
    support::draw(&mut visual);
    let copied = visual.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some(expected.as_str()));
}
