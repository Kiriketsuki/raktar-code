//! Integration tests for startup, defaults, boot icon, restart port scan and reopen.
//! Covers Group B rows 6, 7, 10, 18 and 20 of task 477.

mod support;

use std::fs;
use std::io;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, AppContext, Background, Context, Quad, TestAppContext, VisualTestContext,
    Window, rgb,
};
use raktar_app::environment_bindings::KeyboardBindings;
use raktar_app::environment_data::EnvironmentViewData;
use raktar_app::environment_parts::{EnvironmentParts, LocalAgentSettings};
use raktar_app::error_notice::ErrorOrigin;
use raktar_app::error_window::{ErrorDialog, open_error_window_with_quit};
use raktar_app::launcher::{LauncherConfig, LocalServerLauncher};
use raktar_app::local_connection::StartupNotice;
use raktar_app::main_window::{
    AppRuntime, MainWindow, install_quit_observer, open_main_window, reopen_main_window,
};
use raktar_app::preferences::DevicePreferences;
use raktar_app::route_view::CatalogData;
use raktar_app::server_binary::find_server_binary;
use raktar_app::shell_runner::{ShellEvent, ShellHandle};
use raktar_app::storage::{FileStateStore, PREFERENCES_FILE};
use raktar_app::supervision::{
    FAILED_START_LIMIT, StartupFailureKind, SupervisionEffect, SupervisionState,
};
use raktar_app::texts;
use raktar_app::theme::{APP_ICON_SIZE, Theme, WINDOW_DEFAULT_HEIGHT, WINDOW_DEFAULT_WIDTH};
use raktar_app::welcome_gate_model::LocalSettingsState;
use raktar_app::welcome_gate_view::{WELCOME_GATE_ID, WELCOME_RECOVERY_ID};
use raktar_app::window_placement::{Placement, PlacementTracker};
use raktar_client::CatalogPhase;
use serde_json::{Value, json};

const STATE_DB_FILE: &str = "state.db";
const STATE_DB_WAL_FILE: &str = "state.db-wal";
const STATE_DB_SHM_FILE: &str = "state.db-shm";
const IDENTITY_FILE: &str = "environment-identity";
const LOOPBACK_HOST: &str = "127.0.0.1";
const TEST_ENV_ID: &str = "env-task-477";
const IMAGE_ROLE: &str = "Image";
const FATAL_STARTUP_TEXT: &str = "fatal startup refusal";
const PIXEL_TOLERANCE: f32 = 1.0;
const SINGLE_WINDOW_COUNT: usize = 1;
const ZERO_RADIUS: f32 = 0.0;
const SERVER_WAIT_TIMEOUT: Duration = Duration::from_secs(30);
const POLL_INTERVAL: Duration = Duration::from_millis(20);
const ZERO_TIME: Duration = Duration::ZERO;

static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);
static LAUNCHER_LOCK: Mutex<()> = Mutex::new(());

fn lock_launcher() -> MutexGuard<'static, ()> {
    LAUNCHER_LOCK
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
}

struct TempHome {
    path: PathBuf,
}

impl TempHome {
    fn new(name: &str) -> Self {
        let id = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-app-task477-{name}-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temp home");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempHome {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

struct ReadOnlyAccess {
    path: PathBuf,
    original: fs::Permissions,
}

impl ReadOnlyAccess {
    fn take(path: &Path) -> Self {
        let original = take_write_access(path);
        Self {
            path: path.to_path_buf(),
            original,
        }
    }

    fn restore(&self) {
        fs::set_permissions(&self.path, self.original.clone()).expect("restore file permissions");
    }
}

impl Drop for ReadOnlyAccess {
    fn drop(&mut self) {
        let _ = fs::set_permissions(&self.path, self.original.clone());
    }
}

#[cfg(unix)]
fn take_write_access(path: &Path) -> fs::Permissions {
    use std::os::unix::fs::PermissionsExt;
    const WRITE_BITS: u32 = 0o222;
    let original = fs::metadata(path)
        .expect("read file metadata")
        .permissions();
    let mode = original.mode() & !WRITE_BITS;
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).expect("clear write bits");
    original
}

#[cfg(not(unix))]
fn take_write_access(path: &Path) -> fs::Permissions {
    let original = fs::metadata(path)
        .expect("read file metadata")
        .permissions();
    let mut readonly = original.clone();
    readonly.set_readonly(true);
    fs::set_permissions(path, readonly).expect("set read-only attribute");
    original
}

fn remove_if_exists(path: &Path) {
    match fs::remove_file(path) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => panic!("failed to remove {}: {error}", path.display()),
    }
}

fn default_placement() -> Placement {
    Placement {
        x: 0,
        y: 0,
        width: WINDOW_DEFAULT_WIDTH,
        height: WINDOW_DEFAULT_HEIGHT,
        maximized: false,
    }
}

fn real_launcher(home: &Path) -> LocalServerLauncher {
    let binary = find_server_binary().expect("find real server binary");
    LocalServerLauncher::with_binary(LauncherConfig::new(home.to_path_buf()), binary)
        .expect("create launcher")
}

fn wait_for_running(launcher: &mut LocalServerLauncher, sim_now: Duration) {
    let deadline = Instant::now() + SERVER_WAIT_TIMEOUT;
    loop {
        launcher.step(sim_now).expect("launcher step");
        if matches!(launcher.state(), SupervisionState::Running) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for running server, state {:?}",
            launcher.state()
        );
        thread::sleep(POLL_INTERVAL);
    }
}

fn wait_for_restart_wait(
    launcher: &mut LocalServerLauncher,
    sim_now: Duration,
) -> (Duration, Vec<SupervisionEffect>) {
    let deadline = Instant::now() + SERVER_WAIT_TIMEOUT;
    let mut effects = Vec::new();
    loop {
        effects.extend(launcher.step(sim_now).expect("launcher step"));
        if let SupervisionState::RestartWaiting { retry_at, .. } = launcher.state()
            && launcher.selected_port().is_none()
        {
            return (*retry_at, effects);
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for child exit, state {:?}",
            launcher.state()
        );
        thread::sleep(POLL_INTERVAL);
    }
}

fn run_repeated_early_exits(
    launcher: &mut LocalServerLauncher,
) -> (Duration, Vec<SupervisionEffect>) {
    let mut sim_now = ZERO_TIME;
    let mut all_effects = launcher.start(sim_now).expect("start launcher");
    for attempt in 0..FAILED_START_LIMIT {
        let (retry_at, step_effects) = wait_for_restart_wait(launcher, sim_now);
        all_effects.extend(step_effects);
        sim_now = retry_at;
        if attempt + 1 < FAILED_START_LIMIT {
            all_effects.extend(launcher.step(sim_now).expect("retry launch step"));
        }
    }
    (sim_now, all_effects)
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
                .expect("main window view");
            view.update(cx, |view, cx| change(view, window, cx))
        })
        .expect("update main window")
}

fn open_plain_main_window(
    cx: &mut TestAppContext,
    home: &Path,
    preferences: Option<DevicePreferences>,
) -> (AnyWindowHandle, VisualTestContext) {
    let store = FileStateStore::new(home);
    cx.update(|app| {
        if let Some(prefs) = preferences {
            app.set_global(prefs);
        }
        app.set_global(AppRuntime::new(
            None::<ShellHandle>,
            PlacementTracker::new(default_placement()),
            Some(store),
            Instant::now(),
        ));
        open_main_window(app);
    });
    cx.run_until_parked();
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    support::draw(&mut visual);
    (window, visual)
}

fn empty_catalog() -> CatalogData {
    CatalogData {
        phase: CatalogPhase::Live,
        projects: Vec::new().into(),
        threads: Vec::new().into(),
    }
}

fn ready_environment_data() -> EnvironmentViewData {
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
            "status": "ready",
            "found": true,
            "version": "1.0.0",
            "sign_in_status": "unknown",
            "message": "Ready",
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

fn has_image_role_with_label(tree_json: &str, expected_label: &str) -> bool {
    let parsed: Value = serde_json::from_str(tree_json).expect("valid a11y tree json");
    parsed
        .get("nodes")
        .and_then(Value::as_object)
        .into_iter()
        .flat_map(serde_json::Map::values)
        .any(|node| {
            node.pointer("/aria/role").and_then(Value::as_str) == Some(IMAGE_ROLE)
                && node.pointer("/aria/label").and_then(Value::as_str) == Some(expected_label)
        })
}

fn is_rounded_icon_quad(quad: &Quad, scale_factor: f32, expected_bg: Background) -> bool {
    let width = quad.bounds.size.width.as_f32() / scale_factor;
    let height = quad.bounds.size.height.as_f32() / scale_factor;
    let size_matches = (width - APP_ICON_SIZE).abs() <= PIXEL_TOLERANCE
        && (height - APP_ICON_SIZE).abs() <= PIXEL_TOLERANCE;
    let rounded = quad.corner_radii.top_left.as_f32() > ZERO_RADIUS;
    size_matches && rounded && quad.background == expected_bg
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

fn bind_occupied_port(port: u16) -> Option<TcpListener> {
    match TcpListener::bind((LOOPBACK_HOST, port)) {
        Ok(listener) => Some(listener),
        Err(error) if error.kind() == io::ErrorKind::AddrInUse => None,
        Err(error) => panic!("failed to bind occupied port {port}: {error}"),
    }
}

// Row 6 (03 A20, 01 E8): unwritable database reports repeated early exit and recovers.
#[gpui::test]
fn spec03_a20_01_e8_unwritable_state_shows_startup_failure_and_recovers(cx: &mut TestAppContext) {
    let _guard = lock_launcher();
    let home = TempHome::new("unwritable-state");
    let mut launcher = real_launcher(home.path());
    launcher.start(ZERO_TIME).expect("initial start");
    wait_for_running(&mut launcher, ZERO_TIME);
    launcher.quit(ZERO_TIME).expect("initial quit");

    let db_path = home.path().join(STATE_DB_FILE);
    assert!(db_path.is_file(), "initial start must create state.db");
    remove_if_exists(&home.path().join(STATE_DB_WAL_FILE));
    remove_if_exists(&home.path().join(STATE_DB_SHM_FILE));
    let readonly = ReadOnlyAccess::take(&db_path);

    let (sim_now, effects) = run_repeated_early_exits(&mut launcher);
    let failure_effect =
        SupervisionEffect::ReportStartupFailure(StartupFailureKind::RepeatedEarlyExit);
    assert!(effects.contains(&failure_effect), "effects: {effects:?}");

    let (window, mut visual) = open_plain_main_window(cx, home.path(), None);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(ShellEvent::Effects(effects), sim_now, cx);
        view.poll_at(sim_now, cx);
    });
    support::draw(&mut visual);
    assert_eq!(cx.windows().len(), SINGLE_WINDOW_COUNT);
    assert!(window.downcast::<MainWindow>().is_some());
    assert!(window.downcast::<ErrorDialog>().is_none());
    let expected_text = StartupNotice::Failure(StartupFailureKind::RepeatedEarlyExit).message();
    let tree = support::a11y_tree(&mut visual);
    assert!(
        tree.contains(expected_text),
        "missing {expected_text:?} in {tree}"
    );
    drop(visual);

    launcher.quit(sim_now).expect("quit failing launcher");
    readonly.restore();
    launcher.start(ZERO_TIME).expect("recovery start");
    wait_for_running(&mut launcher, ZERO_TIME);
    assert_eq!(launcher.state(), &SupervisionState::Running);
    launcher.quit(ZERO_TIME).expect("recovery quit");
}

// Row 7 (07 A24): missing device-preferences.json uses defaults and opens the welcome gate.
#[gpui::test]
fn spec07_a24_no_saved_settings_starts_with_defaults_and_welcome_gate(cx: &mut TestAppContext) {
    let home = TempHome::new("defaults-welcome");
    let prefs_path = home.path().join(PREFERENCES_FILE);
    assert!(!prefs_path.exists());
    let loaded = FileStateStore::new(home.path())
        .read_preferences_checked()
        .expect("missing preferences file returns defaults");
    assert_eq!(loaded, DevicePreferences::defaults());

    let (window, mut visual) = open_plain_main_window(cx, home.path(), Some(loaded));
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(support::connected_snapshot(TEST_ENV_ID), ZERO_TIME, cx);
        view.apply_catalog_data(empty_catalog(), cx);
        view.apply_shell_event(
            ShellEvent::Environment(ready_environment_data()),
            ZERO_TIME,
            cx,
        );
        view.poll_at(ZERO_TIME, cx);
    });
    support::draw(&mut visual);

    let active_prefs = cx.update(|app| *app.global::<DevicePreferences>());
    assert_eq!(active_prefs, DevicePreferences::defaults());
    let settings_state = with_main_view(&mut visual, window, |view, _window, _cx| {
        view.welcome_local_settings_state()
    });
    assert_eq!(settings_state, LocalSettingsState::Ready);
    assert!(visual.debug_bounds(WELCOME_GATE_ID).is_some());
    assert!(visual.debug_bounds(WELCOME_RECOVERY_ID).is_none());
    assert!(!prefs_path.exists());
}

// Row 10 (08 A1, B4): boot screen exposes the app icon image role and rounded accent quad.
#[gpui::test]
fn spec08_a1_b4_boot_screen_draws_app_icon_quad_and_image_role(cx: &mut TestAppContext) {
    let home = TempHome::new("boot-icon");
    let shell = support::spawn_unstarted_worker(home.path());
    support::install_shell_runtime(
        cx,
        home.path(),
        WINDOW_DEFAULT_WIDTH,
        WINDOW_DEFAULT_HEIGHT,
        shell,
    );
    cx.update(install_quit_observer);
    cx.update(open_main_window);
    cx.run_until_parked();

    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.poll_at(ZERO_TIME, cx);
    });
    support::draw(&mut visual);

    let tree = support::a11y_tree(&mut visual);
    assert!(
        has_image_role_with_label(&tree, texts::APP_ICON_LABEL),
        "boot tree missing Image role labeled {:?}: {tree}",
        texts::APP_ICON_LABEL
    );
    let theme = cx.update(|app| {
        app.try_global::<Theme>()
            .copied()
            .unwrap_or_else(Theme::light)
    });
    let expected_bg = Background::from(rgb(theme.palette.accent));
    let (quads, scale_factor) = visual.update(|window, _| {
        let scale = window.scale_factor();
        (window.painted_quads(), scale)
    });
    assert!(
        quads
            .iter()
            .any(|quad| is_rounded_icon_quad(quad, scale_factor, expected_bg)),
        "expected rounded {APP_ICON_SIZE}x{APP_ICON_SIZE} accent quad on boot screen"
    );
    drop(visual);
    cx.update(|app| app.shutdown());
}

// Row 18 (01 A15): restart picks a new free port when the previous port is occupied.
#[test]
fn spec01_a15_restart_scans_for_new_free_port_when_previous_port_occupied() {
    let _guard = lock_launcher();
    let home = TempHome::new("restart-port-scan");
    fs::create_dir(home.path().join(IDENTITY_FILE)).expect("block identity file");
    let mut launcher = real_launcher(home.path());
    let mut sim_now = ZERO_TIME;
    launcher.start(sim_now).expect("start first launch");
    let first_port = launcher.selected_port().expect("first selected port");

    let (retry_at, _effects) = wait_for_restart_wait(&mut launcher, sim_now);
    let occupied = bind_occupied_port(first_port);

    sim_now = retry_at;
    let retried = launcher.step(sim_now).expect("retry launch");
    assert!(retried.contains(&SupervisionEffect::LaunchServer));
    let second_port = launcher.selected_port().expect("second selected port");
    assert_ne!(second_port, first_port);

    launcher
        .quit(sim_now + POLL_INTERVAL)
        .expect("quit launcher");
    drop(occupied);
}

// Row 20 (08 A6, B12): reopen restores a closed main window and skips after fatal error.
#[gpui::test]
fn spec08_a6_b12_reopen_main_window_reopens_after_close_and_skips_after_fatal(
    cx: &mut TestAppContext,
) {
    let home = TempHome::new("reopen-main");
    let (_window, visual) = open_plain_main_window(cx, home.path(), None);
    assert_eq!(cx.windows().len(), SINGLE_WINDOW_COUNT);
    assert!(cx.windows()[0].downcast::<MainWindow>().is_some());

    cx.update(reopen_main_window);
    cx.run_until_parked();
    assert_eq!(cx.windows().len(), SINGLE_WINDOW_COUNT);
    drop(visual);

    close_all_windows(cx);
    assert!(cx.windows().is_empty());

    cx.update(reopen_main_window);
    cx.run_until_parked();
    assert_eq!(cx.windows().len(), SINGLE_WINDOW_COUNT);
    assert!(cx.windows()[0].downcast::<MainWindow>().is_some());

    cx.update(|app| {
        open_error_window_with_quit(
            app,
            ErrorOrigin::Startup,
            FATAL_STARTUP_TEXT.to_string(),
            Arc::new(|_| {}),
        );
    });
    cx.run_until_parked();
    close_all_windows(cx);
    assert!(cx.windows().is_empty());

    cx.update(reopen_main_window);
    cx.run_until_parked();
    assert!(cx.windows().is_empty());
}
