mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, AppCell, AppContext, Modifiers, MouseButton, ScrollDelta, ScrollEvent,
    TestAppContext, VisualTestContext, Window, point,
};
use raktar_app::environment_bindings::KeyboardBindings;
use raktar_app::environment_data::EnvironmentViewData;
use raktar_app::environment_parts::{EnvironmentParts, LocalAgentSettings, LocalAgentVariable};
use raktar_app::launcher::{LauncherConfig, LocalServerLauncher};
use raktar_app::local_connection::LocalConnectionView;
use raktar_app::main_window::{AppRuntime, MainWindow, install_quit_observer, open_main_window};
use raktar_app::preferences::DevicePreferences;
use raktar_app::providers_form_model::DEFAULT_PROVIDER_ID;
use raktar_app::providers_form_rows::RowId;
use raktar_app::providers_texts as texts;
use raktar_app::route_view::CatalogData;
use raktar_app::server_binary::find_server_binary;
use raktar_app::shell_connection::LocalConnectionShell;
use raktar_app::shell_runner::{ShellEvent, ShellHandle, ShellSnapshot};
use raktar_app::shortcuts::{GPUI_PRIMARY_MACOS, GPUI_PRIMARY_OTHER, Platform};
use raktar_app::sidebar_view::SIDEBAR_SETTINGS_ID;
use raktar_app::storage::FileStateStore;
use raktar_app::theme::Theme;
use raktar_app::welcome_gate_view::WELCOME_OPEN_PROVIDERS_ID;
use raktar_app::window_placement::{Placement, PlacementTracker};
use raktar_client::{ConnectionState, ProviderRecord, ProviderStatus, SignInStatus};
use serde_json::{Value, json};

const WAIT_LIMIT: Duration = Duration::from_secs(60);
const POLL_STEP: Duration = Duration::from_millis(25);
const FOCUS_TAB_LIMIT: usize = 64;
const WINDOW_WIDTH: i32 = 1100;
const WINDOW_HEIGHT: i32 = 780;
const BOUNDS_TOLERANCE: f32 = 1.0;
const SCROLL_LINES: f32 = -20.0;
const OVERFLOW_ARGUMENT_COUNT: usize = 12;
const OVERFLOW_VARIABLE_COUNT: usize = 6;

const PROVIDERS_PAGE_ID: &str = "settings-page-providers";
const SETTINGS_NAV_PROVIDERS_ID: &str = "settings-nav-providers";
const ADD_ARGUMENT_ID: &str = "providers-add-argument";
const ADD_VARIABLE_ID: &str = "providers-add-variable";
const ENABLED_ID: &str = "providers-enabled";

const ARGUMENT_ONE_LABEL: &str = "Argument 1";
const ARGUMENT_TWO_LABEL: &str = "Argument 2";
const ARGUMENT_THREE_LABEL: &str = "Argument 3";
const VARIABLE_NAME_ONE_LABEL: &str = "Variable name 1";
const VARIABLE_VALUE_ONE_LABEL: &str = "Variable value 1";

const MODELS_FLAG: &str = "--models";
const CUSTOM_MODEL_ARG: &str = "custom=Custom";
const CUSTOM_MODEL_ID: &str = "custom";
const BOGUS_ARG: &str = "--bogus-first";
const REQUIRE_ENV_FLAG: &str = "--require-env";
const STEP_ENV_NAME: &str = "RAKTAR_STEP_KEY";
const ROLE_SWITCH: &str = "Switch";
const ROLE_TEXT_INPUT: &str = "TextInput";
const STEP_ENV_VALUE: &str = "step-ok";
const STEP_ENV_PAIR: &str = "RAKTAR_STEP_KEY=step-ok";

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

struct TempHome {
    path: PathBuf,
}

impl TempHome {
    fn new(name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-app-providers-steps-{name}-{}-{id}",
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

fn runtime_with_shell(home: &TempHome, shell: Option<ShellHandle>, origin: Instant) -> AppRuntime {
    let placement = Placement {
        x: 0,
        y: 0,
        width: WINDOW_WIDTH,
        height: WINDOW_HEIGHT,
        maximized: false,
    };
    AppRuntime::new(
        shell,
        PlacementTracker::new(placement),
        Some(FileStateStore::new(home.path())),
        origin,
    )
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
    cx.update(|app| {
        app.set_global(DevicePreferences::defaults());
        app.set_global(Theme::light());
        app.set_global(runtime_with_shell(home, Some(handle), origin));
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

fn open_mock_window(
    cx: &mut TestAppContext,
    home: &TempHome,
) -> (AnyWindowHandle, VisualTestContext) {
    cx.update(|app| {
        app.set_global(DevicePreferences::defaults());
        app.set_global(Theme::light());
        app.set_global(runtime_with_shell(home, None, Instant::now()));
        install_quit_observer(app);
    });
    cx.update(open_main_window);
    cx.run_until_parked();
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    support::draw(&mut visual);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_catalog_data(CatalogData::default(), cx);
        view.welcome_start_without_agent(cx);
        view.poll_at(Duration::ZERO, cx);
        cx.notify();
    });
    support::draw(&mut visual);
    (window, visual)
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
            "the page did not reach the expected state: {tree}"
        );
        thread::sleep(POLL_STEP);
    }
}

fn wait_for_selector(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    origin: Instant,
    selector: &str,
) {
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        poll_window(visual, window, origin);
        support::draw(visual);
        if support::bounds_of(visual, selector).is_some() {
            return;
        }
        assert!(Instant::now() < deadline, "control {selector} did not show");
        thread::sleep(POLL_STEP);
    }
}

fn wait_for_model(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    origin: Instant,
    mut done: impl FnMut(&LocalAgentSettings, Option<&ProviderRecord>) -> bool,
) {
    let deadline = Instant::now() + WAIT_LIMIT;
    loop {
        poll_window(visual, window, origin);
        support::draw(visual);
        let (matched, summary) = with_main_view(visual, window, |view, _window, cx| {
            let page = view.settings_screen().read(cx).providers_page().clone();
            page.read_with(cx, |page, _| {
                let stored = page.model().stored();
                let record = page.model().record();
                let state = format!(
                    "enabled={} args={:?} vars={} record={:?}",
                    stored.enabled,
                    stored.arguments,
                    stored.environment_variables.len(),
                    record.map(|r| (r.status, r.found, r.message.as_deref()))
                );
                (done(stored, record), state)
            })
        });
        if matched {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "the server state did not match the expected values: {summary}"
        );
        thread::sleep(POLL_STEP);
    }
}

fn click(visual: &mut VisualTestContext, selector: &str) {
    if selector.starts_with("providers-") {
        support::scroll_into_view_and_click(visual, PROVIDERS_PAGE_ID, selector);
        return;
    }
    let bounds = support::bounds_of(visual, selector).expect("control bounds");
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

fn node_toggled(tree: &str, label: &str) -> Option<String> {
    let root = serde_json::from_str::<Value>(tree).ok()?;
    root.get("nodes")?.as_object()?.values().find_map(|node| {
        let aria = node.get("aria")?;
        if aria.get("role")?.as_str() != Some(ROLE_SWITCH)
            || aria.get("label")?.as_str() != Some(label)
        {
            return None;
        }
        aria.get("toggled")?.as_str().map(str::to_string)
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

fn submit_field(visual: &mut VisualTestContext, label: &str, text: &str, replace: bool) {
    focus_field(visual, label);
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

fn state_line(status: ProviderStatus, found: bool) -> String {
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

fn set_ready_agent(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    origin: Instant,
) -> String {
    let agent_text = support::find_fake_agent_binary()
        .to_string_lossy()
        .into_owned();
    submit_field(visual, texts::EXECUTABLE_LABEL, &agent_text, false);
    let ready = state_line(ProviderStatus::Ready, true);
    wait_for_page(visual, window, origin, |tree| {
        has_aria(tree, "value", &ready) && has_aria(tree, "value", &agent_text)
    });
    agent_text
}

fn add_typed_argument(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    origin: Instant,
    label: &str,
    value: &str,
) {
    click(visual, ADD_ARGUMENT_ID);
    wait_for_page(visual, window, origin, |tree| {
        has_aria(tree, "label", label)
    });
    submit_field(visual, label, value, false);
}

fn first_argument_id(visual: &mut VisualTestContext, window: AnyWindowHandle) -> RowId {
    with_main_view(visual, window, |view, _window, cx| {
        let page = view.settings_screen().read(cx).providers_page().clone();
        page.read_with(cx, |page, _| page.model().arguments()[0].id)
    })
}

fn overflow_environment() -> EnvironmentViewData {
    let arguments = (0..OVERFLOW_ARGUMENT_COUNT)
        .map(|index| format!("--arg-{index}"))
        .collect();
    let variables = (0..OVERFLOW_VARIABLE_COUNT)
        .map(|index| LocalAgentVariable {
            name: format!("VAR_{index}"),
            value: Some(format!("value-{index}")),
            sensitive: false,
            redacted: false,
        })
        .collect();
    let settings = LocalAgentSettings {
        provider_id: DEFAULT_PROVIDER_ID.to_string(),
        enabled: true,
        display_name: Some("Agent".to_string()),
        executable: "agent".to_string(),
        arguments,
        environment_variables: variables,
    };
    EnvironmentViewData::Live(Arc::new(EnvironmentParts {
        environment_profile: Arc::new(json!({
            "environment_identity": "env-1",
            "display_name": "Work"
        })),
        server_settings: Arc::new(json!({"display_name": "Work"})),
        keyboard_bindings: Arc::new(KeyboardBindings::default()),
        provider_records: Arc::new(json!([])),
        local_agent_settings: Arc::new(vec![settings]),
        startup_report: Arc::new(None),
    }))
}

fn connect_mock(
    view: &mut MainWindow,
    env: EnvironmentViewData,
    cx: &mut gpui::Context<MainWindow>,
) {
    let snapshot = ShellSnapshot {
        view: LocalConnectionView {
            state: ConnectionState::Connected,
            reason: None,
            identity: Some("env-1".to_string()),
            startup_notice: None,
            caches: Default::default(),
        },
        server_ready: true,
        readiness_seen: true,
    };
    view.apply_shell_event(ShellEvent::Snapshot(snapshot), Duration::ZERO, cx);
    view.apply_environment_data(env, cx);
    view.poll_at(Duration::ZERO, cx);
}

fn argument_ids(visual: &mut VisualTestContext, window: AnyWindowHandle) -> Vec<RowId> {
    with_main_view(visual, window, |view, _window, cx| {
        let page = view.settings_screen().read(cx).providers_page().clone();
        page.read_with(cx, |page, _| {
            page.model().arguments().iter().map(|row| row.id).collect()
        })
    })
}

fn assert_argument_rows_stack_down(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    let ids = argument_ids(visual, window);
    assert_eq!(ids.len(), OVERFLOW_ARGUMENT_COUNT);
    let mut previous_bottom: Option<f32> = None;
    for id in ids {
        let selector = format!("providers-remove-argument-{id}");
        let bounds = support::bounds_of(visual, &selector).expect("argument remove bounds");
        let top = bounds.origin.y.as_f32();
        let bottom = bounds.bottom().as_f32();
        if let Some(prev) = previous_bottom {
            assert!(
                top + BOUNDS_TOLERANCE >= prev,
                "argument row overlapped: previous_bottom={prev} current_top={top}"
            );
        }
        previous_bottom = Some(bottom);
    }
}

fn scroll_page_down(visual: &mut VisualTestContext) {
    let page = visual.debug_bounds(PROVIDERS_PAGE_ID).expect("page bounds");
    let at = point(page.center().x, page.center().y);
    visual.simulate_mouse_move(at, None::<MouseButton>, Modifiers::default());
    support::draw(visual);
    visual.simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Lines(point(0.0, SCROLL_LINES)),
        ..Default::default()
    });
    support::draw(visual);
}

// Set up the agent. Check typed argument save and ready state. 15 B208, A60.
#[gpui::test]
fn b208_a60_real_server_typed_argument_saves_and_checks_ready(cx: &mut TestAppContext) {
    let home = TempHome::new("typed-arg");
    let _guard = AppGuard::new(cx);
    let (window, mut visual, origin) = start_app_window(cx, &home);
    open_providers_from_gate(&mut visual, window, origin);
    set_ready_agent(&mut visual, window, origin);
    add_typed_argument(&mut visual, window, origin, ARGUMENT_ONE_LABEL, MODELS_FLAG);
    add_typed_argument(
        &mut visual,
        window,
        origin,
        ARGUMENT_TWO_LABEL,
        CUSTOM_MODEL_ARG,
    );
    wait_for_model(&mut visual, window, origin, |stored, record| {
        stored.arguments == vec![MODELS_FLAG, CUSTOM_MODEL_ARG]
            && record.is_some_and(|record| {
                record.status == ProviderStatus::Ready
                    && record
                        .models
                        .iter()
                        .any(|model| model.id == CUSTOM_MODEL_ID)
            })
    });
    let ready = state_line(ProviderStatus::Ready, true);
    let tree = support::a11y_tree(&mut visual);
    assert!(
        has_aria(&tree, "value", &ready),
        "missing ready state: {tree}"
    );
    assert!(
        has_aria(&tree, "value", MODELS_FLAG),
        "missing flag: {tree}"
    );
    assert!(
        has_aria(&tree, "value", CUSTOM_MODEL_ARG),
        "missing model argument: {tree}"
    );
}

// Set up the agent. Check remove, variable and switch. 15 A60, B206, B207, B208, B209.
#[gpui::test]
fn a60_b206_b208_b209_real_server_remove_arg_add_var_and_toggle_switch(cx: &mut TestAppContext) {
    let home = TempHome::new("arg-var-switch");
    let _guard = AppGuard::new(cx);
    let (window, mut visual, origin) = start_app_window(cx, &home);
    open_providers_from_gate(&mut visual, window, origin);
    set_ready_agent(&mut visual, window, origin);
    add_typed_argument(&mut visual, window, origin, ARGUMENT_ONE_LABEL, BOGUS_ARG);
    add_typed_argument(
        &mut visual,
        window,
        origin,
        ARGUMENT_TWO_LABEL,
        REQUIRE_ENV_FLAG,
    );
    add_typed_argument(
        &mut visual,
        window,
        origin,
        ARGUMENT_THREE_LABEL,
        STEP_ENV_PAIR,
    );
    remove_first_argument_and_check_error(&mut visual, window, origin);
    add_step_variable_and_check_ready(&mut visual, window, origin);
    toggle_enabled_off_and_back_on(&mut visual, window, origin);
}

fn is_failed_check(record: Option<&ProviderRecord>) -> bool {
    record.is_some_and(|record| {
        record.status == ProviderStatus::Warning && record.found && record.message.is_some()
    })
}

fn remove_first_argument_and_check_error(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    origin: Instant,
) {
    wait_for_model(visual, window, origin, |stored, record| {
        stored.arguments == vec![BOGUS_ARG, REQUIRE_ENV_FLAG, STEP_ENV_PAIR]
            && is_failed_check(record)
    });
    let remove_id = format!(
        "providers-remove-argument-{}",
        first_argument_id(visual, window)
    );
    click(visual, &remove_id);
    wait_for_model(visual, window, origin, |stored, record| {
        stored.arguments == vec![REQUIRE_ENV_FLAG, STEP_ENV_PAIR] && is_failed_check(record)
    });
    let warning = state_line(ProviderStatus::Warning, true);
    let tree = support::a11y_tree(visual);
    assert!(
        has_aria(&tree, "value", &warning),
        "missing warning state: {tree}"
    );
    assert!(
        !has_aria(&tree, "value", BOGUS_ARG),
        "removed argument stayed: {tree}"
    );
}

fn add_step_variable_and_check_ready(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    origin: Instant,
) {
    click(visual, ADD_VARIABLE_ID);
    wait_for_page(visual, window, origin, |tree| {
        has_aria(tree, "label", VARIABLE_NAME_ONE_LABEL)
    });
    focus_field(visual, VARIABLE_NAME_ONE_LABEL);
    visual.simulate_input(STEP_ENV_NAME);
    support::draw(visual);
    visual.simulate_keystrokes("tab");
    support::draw(visual);
    submit_field(visual, VARIABLE_VALUE_ONE_LABEL, STEP_ENV_VALUE, false);
    wait_for_model(visual, window, origin, |stored, record| {
        let has_var = stored
            .environment_variables
            .iter()
            .any(|var| var.name == STEP_ENV_NAME && var.sensitive && var.redacted);
        has_var && record.is_some_and(|record| record.status == ProviderStatus::Ready)
    });
    let tree = support::a11y_tree(visual);
    assert!(
        tree.contains(texts::REDACTED_MARK),
        "missing redacted mark: {tree}"
    );
    assert_secret_hidden(&tree);
}

fn assert_secret_hidden(tree: &str) {
    let root = serde_json::from_str::<Value>(tree).expect("parse a11y tree");
    let nodes = root
        .get("nodes")
        .and_then(Value::as_object)
        .expect("a11y nodes");
    let mut saw_value_field = false;
    for node in nodes.values() {
        let role = node
            .get("aria")
            .and_then(|aria| aria.get("role"))
            .and_then(Value::as_str);
        let label = node
            .get("aria")
            .and_then(|aria| aria.get("label"))
            .and_then(Value::as_str);
        if role == Some(ROLE_TEXT_INPUT) && label == Some(VARIABLE_VALUE_ONE_LABEL) {
            saw_value_field = true;
            assert!(
                node.get("aria")
                    .and_then(|aria| aria.get("value"))
                    .is_none(),
                "sensitive variable field exposed an aria value: {node}"
            );
        }
        if label != Some(ARGUMENT_TWO_LABEL) {
            assert!(
                !node.to_string().contains(STEP_ENV_VALUE),
                "secret value leaked into node: {node}"
            );
        }
    }
    assert!(saw_value_field, "missing {VARIABLE_VALUE_ONE_LABEL} node");
}

fn toggle_enabled_off_and_back_on(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    origin: Instant,
) {
    let disabled = state_line(ProviderStatus::Disabled, true);
    let ready = state_line(ProviderStatus::Ready, true);
    click(visual, ENABLED_ID);
    wait_for_model(visual, window, origin, |stored, record| {
        !stored.enabled && record.is_some_and(|record| record.status == ProviderStatus::Disabled)
    });
    let tree = support::a11y_tree(visual);
    assert!(
        has_aria(&tree, "value", &disabled),
        "missing disabled state: {tree}"
    );
    assert_eq!(
        node_toggled(&tree, texts::ENABLED_LABEL).as_deref(),
        Some("False")
    );
    click(visual, ENABLED_ID);
    wait_for_model(visual, window, origin, |stored, record| {
        stored.enabled && record.is_some_and(|record| record.status == ProviderStatus::Ready)
    });
    let tree = support::a11y_tree(visual);
    assert!(
        has_aria(&tree, "value", &ready),
        "missing ready state: {tree}"
    );
    assert_eq!(
        node_toggled(&tree, texts::ENABLED_LABEL).as_deref(),
        Some("True")
    );
}

// Set up the agent. Check scroll overflow with many rows. 15 B206, B208, B209.
#[gpui::test]
fn b206_b208_b209_providers_page_overflows_scroll_container_with_many_rows(
    cx: &mut TestAppContext,
) {
    let home = TempHome::new("overflow");
    let _guard = AppGuard::new(cx);
    let (window, mut visual) = open_mock_window(cx, &home);
    with_main_view(&mut visual, window, |view, _window, cx| {
        connect_mock(view, overflow_environment(), cx);
    });
    support::draw(&mut visual);
    click(&mut visual, SIDEBAR_SETTINGS_ID);
    click(&mut visual, SETTINGS_NAV_PROVIDERS_ID);
    support::draw(&mut visual);
    assert_argument_rows_stack_down(&mut visual, window);
    let page = visual.debug_bounds(PROVIDERS_PAGE_ID).expect("page bounds");
    let before = visual
        .debug_bounds(ADD_VARIABLE_ID)
        .expect("add variable bounds");
    assert!(
        before.bottom().as_f32() > page.bottom().as_f32() + BOUNDS_TOLERANCE,
        "content did not overflow: add_variable_bottom={} page_bottom={}",
        before.bottom().as_f32(),
        page.bottom().as_f32()
    );
    scroll_page_down(&mut visual);
    let after = visual
        .debug_bounds(ADD_VARIABLE_ID)
        .expect("add variable bounds after scroll");
    assert!(
        after.origin.y.as_f32() + BOUNDS_TOLERANCE < before.origin.y.as_f32(),
        "page did not scroll: before_y={} after_y={}",
        before.origin.y.as_f32(),
        after.origin.y.as_f32()
    );
}
