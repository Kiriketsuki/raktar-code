mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, AppCell, AppContext, Modifiers, TestAppContext, VisualTestContext, Window,
};
use raktar_app::launcher::{LauncherConfig, LocalServerLauncher};
use raktar_app::main_window::{AppRuntime, MainWindow, install_quit_observer, open_main_window};
use raktar_app::preferences::DevicePreferences;
use raktar_app::providers_form_model::DEFAULT_PROVIDER_ID;
use raktar_app::providers_texts as texts;
use raktar_app::server_binary::find_server_binary;
use raktar_app::shell_connection::LocalConnectionShell;
use raktar_app::shell_runner::ShellHandle;
use raktar_app::shortcuts::{GPUI_PRIMARY_MACOS, GPUI_PRIMARY_OTHER, Platform};
use raktar_app::sidebar_view::SIDEBAR_SETTINGS_ID;
use raktar_app::storage::FileStateStore;
use raktar_app::theme::Theme;
use raktar_app::welcome_gate_model::WelcomeAgentStatus;
use raktar_app::welcome_gate_texts as gate_texts;
use raktar_app::welcome_gate_view::{WELCOME_OPEN_PROVIDERS_ID, WELCOME_START_PRIMARY_ID};
use raktar_app::window_placement::{Placement, PlacementTracker};
use raktar_client::{ProviderRecord, ProviderStatus, SignInStatus};
use serde_json::Value;

const WAIT_LIMIT: Duration = Duration::from_secs(60);
const POLL_STEP: Duration = Duration::from_millis(25);
const FOCUS_TAB_LIMIT: usize = 32;
const WINDOW_WIDTH: i32 = 1100;
const WINDOW_HEIGHT: i32 = 780;
const AGENT_FOLDER: &str = "agént folder";
const MISSING_AGENT_FILE: &str = "missing-agent-not-there";
const PROVIDER_NOT_FOUND_REASON: &str = "The executable is not available on the PATH.";
const PROVIDERS_PAGE_ID: &str = "settings-page-providers";
const SETTINGS_NAV_PROVIDERS_ID: &str = "settings-nav-providers";

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

struct TempHome {
    path: PathBuf,
}

impl TempHome {
    fn new(name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-app-agent-path-{name}-{}-{id}",
            std::process::id()
        ));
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

struct AppGuard {
    app: Rc<AppCell>,
}

impl AppGuard {
    fn new(cx: &TestAppContext) -> Self {
        Self {
            app: Rc::clone(&cx.app),
        }
    }
}

impl Drop for AppGuard {
    fn drop(&mut self) {
        self.app.borrow_mut().shutdown();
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

fn poll_window(visual: &mut VisualTestContext, window: AnyWindowHandle, origin: Instant) {
    with_main_view(visual, window, |view, _window, cx| {
        view.poll_at(origin.elapsed(), cx);
    });
}

fn start_app_window(
    cx: &mut TestAppContext,
    home: &TempHome,
) -> (AnyWindowHandle, VisualTestContext, Instant) {
    let launcher = LocalServerLauncher::with_binary(
        LauncherConfig::new(home.path().to_path_buf()),
        find_server_binary().expect("find server binary"),
    )
    .expect("create launcher");
    let mut shell = LocalConnectionShell::new(launcher);
    shell.start(Duration::ZERO).expect("start shell");
    let origin = Instant::now();
    let handle = ShellHandle::spawn(shell, origin).expect("spawn shell worker");
    let store = FileStateStore::new(home.path());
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
        app.set_global(AppRuntime::new(
            Some(handle),
            PlacementTracker::new(placement),
            Some(store),
            origin,
        ));
        install_quit_observer(app);
    });
    cx.update(open_main_window);
    cx.run_until_parked();
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    support::activate(&mut visual);
    support::draw(&mut visual);
    (window, visual, origin)
}

fn wait_for_page(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    origin: Instant,
    mut done: impl FnMut(&str) -> bool,
) -> String {
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        poll_window(visual, window, origin);
        let tree = support::a11y_tree(visual);
        if done(&tree) {
            return tree;
        }
        assert!(
            Instant::now() < deadline,
            "the page did not show the expected words: {tree}"
        );
        thread::sleep(POLL_STEP);
    }
}

fn wait_for_selector(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    origin: Instant,
    selector: &'static str,
) {
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        poll_window(visual, window, origin);
        support::draw(visual);
        if visual.debug_bounds(selector).is_some() {
            return;
        }
        assert!(Instant::now() < deadline, "control {selector} did not show");
        thread::sleep(POLL_STEP);
    }
}

fn click(visual: &mut VisualTestContext, selector: &'static str) {
    let bounds = visual.debug_bounds(selector).expect("control bounds");
    visual.simulate_click(bounds.center(), Modifiers::none());
    support::draw(visual);
}

fn has_aria(tree: &str, key: &str, expected: &str) -> bool {
    let Ok(root) = serde_json::from_str::<Value>(tree) else {
        return false;
    };
    let Some(nodes) = root.get("nodes").and_then(Value::as_object) else {
        return false;
    };
    nodes.values().any(|node| {
        node.get("aria")
            .and_then(|aria| aria.get(key))
            .and_then(Value::as_str)
            == Some(expected)
    })
}

fn focused_label(tree: &str) -> Option<String> {
    let root = serde_json::from_str::<Value>(tree).ok()?;
    let focus = root.get("gpui_focus")?.as_str()?;
    root.get("nodes")?
        .get(focus)?
        .get("aria")?
        .get("label")?
        .as_str()
        .map(str::to_string)
}

fn focus_field(visual: &mut VisualTestContext, label: &str) {
    for _ in 0..FOCUS_TAB_LIMIT {
        let tree = support::a11y_tree(visual);
        if focused_label(&tree).as_deref() == Some(label) {
            return;
        }
        visual.simulate_keystrokes("tab");
    }
    panic!("the field {label} did not take keyboard focus");
}

fn select_all(visual: &mut VisualTestContext) {
    let primary = match Platform::current() {
        Platform::MacOs => GPUI_PRIMARY_MACOS,
        Platform::Other => GPUI_PRIMARY_OTHER,
    };
    visual.simulate_keystrokes(&format!("{primary}-a"));
}

fn submit_executable(visual: &mut VisualTestContext, text: &str, replace: bool) {
    focus_field(visual, texts::EXECUTABLE_LABEL);
    if replace {
        select_all(visual);
    }
    visual.simulate_input(text);
    support::draw(visual);
    visual.simulate_keystrokes("enter");
    support::draw(visual);
}

fn open_providers_from_gate(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    origin: Instant,
) {
    wait_for_selector(visual, window, origin, WELCOME_OPEN_PROVIDERS_ID);
    click(visual, WELCOME_OPEN_PROVIDERS_ID);
    wait_for_selector(visual, window, origin, PROVIDERS_PAGE_ID);
    wait_for_page(visual, window, origin, |tree| {
        has_aria(tree, "label", texts::EXECUTABLE_LABEL)
    });
}

fn record_state_line(status: ProviderStatus, found: bool) -> String {
    let record = ProviderRecord {
        provider_id: DEFAULT_PROVIDER_ID.to_string(),
        status,
        found,
        version: None,
        sign_in_status: SignInStatus::Unknown,
        message: None,
        checked_at: String::new(),
        models: Vec::new(),
        permission_modes: Vec::new(),
    };
    format!(
        "{}: {}",
        texts::RECORD_STATE_LABEL,
        texts::record_state_text(&record)
    )
}

fn record_sign_in_line() -> String {
    format!(
        "{}: {}",
        texts::RECORD_SIGN_IN_LABEL,
        texts::sign_in_text(SignInStatus::Unknown)
    )
}

fn record_message_line(reason: &str) -> String {
    format!("{}: {reason}", texts::RECORD_MESSAGE_LABEL)
}

fn wait_for_ready(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    origin: Instant,
    agent_path: &str,
) {
    let state = record_state_line(ProviderStatus::Ready, true);
    let sign_in = record_sign_in_line();
    let tree = wait_for_page(visual, window, origin, |tree| {
        has_aria(tree, "value", &state)
            && has_aria(tree, "value", &sign_in)
            && has_aria(tree, "value", agent_path)
    });
    let error = record_message_line(PROVIDER_NOT_FOUND_REASON);
    assert!(
        !has_aria(&tree, "value", &error),
        "old error remains: {tree}"
    );
}

fn wait_for_error(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    origin: Instant,
    agent_path: &str,
) {
    let state = record_state_line(ProviderStatus::Error, false);
    let message = record_message_line(PROVIDER_NOT_FOUND_REASON);
    let tree = wait_for_page(visual, window, origin, |tree| {
        has_aria(tree, "value", &state)
            && has_aria(tree, "value", &message)
            && has_aria(tree, "value", agent_path)
    });
    assert!(
        has_aria(&tree, "value", &state),
        "missing error state: {tree}"
    );
    assert!(has_aria(&tree, "value", &message), "missing reason: {tree}");
}

fn wait_for_ready_gate(visual: &mut VisualTestContext, window: AnyWindowHandle, origin: Instant) {
    let status = format!(
        "{}: {}",
        gate_texts::STATUS_LABEL,
        gate_texts::agent_status_text(WelcomeAgentStatus::Ready)
    );
    let _tree = wait_for_page(visual, window, origin, |tree| {
        has_aria(tree, "value", &status)
    });
}

fn path_text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn copy_agent_to_unicode_folder(home: &TempHome) -> PathBuf {
    let source = support::find_fake_agent_binary();
    let folder = home.path().join(AGENT_FOLDER);
    fs::create_dir_all(&folder).expect("create agent folder");
    let name = source.file_name().expect("agent file name");
    let target = folder.join(name);
    fs::copy(&source, &target).expect("copy test agent");
    target
}

#[gpui::test]
fn a21_a13_a60_a74_agent_path_shows_ready_then_error_then_ready(cx: &mut TestAppContext) {
    let home = TempHome::new("form-path");
    let _guard = AppGuard::new(cx);
    let (window, mut visual, origin) = start_app_window(cx, &home);
    open_providers_from_gate(&mut visual, window, origin);
    let agent = copy_agent_to_unicode_folder(&home);
    let agent_text = path_text(&agent);
    submit_executable(&mut visual, &agent_text, false);
    wait_for_ready(&mut visual, window, origin, &agent_text);
    let missing = home.path().join(MISSING_AGENT_FILE);
    let missing_text = path_text(&missing);
    submit_executable(&mut visual, &missing_text, true);
    wait_for_error(&mut visual, window, origin, &missing_text);
    submit_executable(&mut visual, &agent_text, true);
    wait_for_ready(&mut visual, window, origin, &agent_text);
}

#[gpui::test]
fn a21_a13_b36_new_start_shows_saved_path_and_ready_agent(cx: &mut TestAppContext) {
    let home = TempHome::new("new-start");
    let _guard = AppGuard::new(cx);
    let agent_text = path_text(&support::find_fake_agent_binary());
    let (window, mut visual, origin) = start_app_window(cx, &home);
    open_providers_from_gate(&mut visual, window, origin);
    submit_executable(&mut visual, &agent_text, false);
    wait_for_ready(&mut visual, window, origin, &agent_text);
    drop(visual);
    cx.update(|app| app.shutdown());
    let (window, mut visual, origin) = start_app_window(cx, &home);
    wait_for_ready_gate(&mut visual, window, origin);
    wait_for_selector(&mut visual, window, origin, WELCOME_START_PRIMARY_ID);
    click(&mut visual, WELCOME_START_PRIMARY_ID);
    wait_for_selector(&mut visual, window, origin, SIDEBAR_SETTINGS_ID);
    click(&mut visual, SIDEBAR_SETTINGS_ID);
    click(&mut visual, SETTINGS_NAV_PROVIDERS_ID);
    wait_for_ready(&mut visual, window, origin, &agent_text);
}
