mod support;

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, AppCell, AppContext, Modifiers, Subscription, TestAppContext,
    VisualTestContext, Window,
};
use raktar_app::catalog_data::{CatalogData, PresentedRunRow, ThreadRow};
use raktar_app::environment_bindings::KeyboardBindings;
use raktar_app::environment_data::EnvironmentViewData;
use raktar_app::environment_parts::{EnvironmentParts, LocalAgentSettings, LocalAgentVariable};
use raktar_app::local_connection::LocalConnectionView;
use raktar_app::main_window::{AppRuntime, MainWindow, install_quit_observer, open_main_window};
use raktar_app::preferences::DevicePreferences;
use raktar_app::providers_form_model::{
    CheckRequest, DEFAULT_PROVIDER_ID, ProviderAction, SaveRequest,
};
use raktar_app::providers_form_rows::RowId;
use raktar_app::providers_texts as texts;
use raktar_app::shared_texts::{DISABLED_DESCRIPTION, TEXT_FIELD_READ_ONLY_DESCRIPTION};
use raktar_app::shell_runner::{ShellEvent, ShellHandle, ShellSnapshot};
use raktar_app::shortcuts::{GPUI_PRIMARY_MACOS, GPUI_PRIMARY_OTHER, Platform};
use raktar_app::sidebar_view::SIDEBAR_SETTINGS_ID;
use raktar_app::storage::FileStateStore;
use raktar_app::theme::Theme;
use raktar_app::window_placement::{Placement, PlacementTracker};
use raktar_client::{
    CheckRequestReply, ClientError, ConnectionState, ProviderModel, ProviderRecord, ProviderStatus,
    SignInStatus,
};
use raktar_wire::{ErrorPayload, ErrorReason, ErrorTag, PAYLOAD_FIELD_REASON};
use serde_json::{Map, Value, json};

const WINDOW_WIDTH: i32 = 1100;
const WINDOW_HEIGHT: i32 = 780;
const FOCUS_TAB_LIMIT: usize = 64;
const ENV_NAME: &str = "Work";
const ENV_ID: &str = "env-1";
const OLD_CHECKED_AT: &str = "2026-01-15T12:00:00Z";
const AGENT_PATH: &str = "/bin/agent";
const BAD_AGENT_PATH: &str = "/bin/bad-agent";
const OTHER_PROVIDER_ID: &str = "other-provider";

const SETTINGS_SCREEN_ID: &str = "settings-screen";
const SETTINGS_NAV_BASIC_ID: &str = "settings-nav-basic";
const SETTINGS_NAV_PROVIDERS_ID: &str = "settings-nav-providers";
const PROVIDERS_PAGE_ID: &str = "settings-page-providers";
const CHECK_ID: &str = "providers-check";
const ENABLED_ID: &str = "providers-enabled";
const ADD_VARIABLE_ID: &str = "providers-add-variable";
const NOTICE_FIRST_ID: &str = "notice-item-0";

const ARG_ONE: &str = "Argument 1";
const VAR_NAME_ONE: &str = "Variable name 1";
const VAR_VALUE_ONE: &str = "Variable value 1";
const VAR_NAME_TWO: &str = "Variable name 2";
const VAR_VALUE_TWO: &str = "Variable value 2";
const REFUSAL_WORDS: &str = "a value of the local agent settings is not valid";
const LIST_REFUSAL_PREFIX: &str = "The changes of this list are not saved:";
const RUNS_NOTE_PREFIX: &str = "A change here ends";
const SECRET_NEW_VALUE: &str = "new-secret";
const ROLE_BUTTON: &str = "Button";
const ROLE_CHECKBOX: &str = "CheckBox";
const ROLE_SWITCH: &str = "Switch";
const ROLE_TEXT_INPUT: &str = "TextInput";

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let path = std::env::temp_dir().join(format!("raktar-prov-b-{name}-{pid}-{id}"));
        fs::create_dir_all(&path).expect("create temp dir");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct AppGuard(Rc<AppCell>);

impl Drop for AppGuard {
    fn drop(&mut self) {
        self.0.borrow_mut().shutdown();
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

fn open_window(
    cx: &mut TestAppContext,
    name: &str,
    with_worker: bool,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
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
        let store = Some(FileStateStore::new(dir.path()));
        let tracker = PlacementTracker::new(placement);
        app.set_global(AppRuntime::new(
            None::<ShellHandle>,
            tracker,
            store,
            Instant::now(),
        ));
        install_quit_observer(app);
        open_main_window(app);
    });
    cx.run_until_parked();
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    support::activate(&mut visual);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_catalog_data(CatalogData::default(), cx);
        view.welcome_start_without_agent(cx);
        view.poll_at(Duration::ZERO, cx);
    });
    support::draw(&mut visual);
    if with_worker {
        let shell = support::spawn_unstarted_worker(dir.path());
        support::install_shell_runtime(cx, dir.path(), WINDOW_WIDTH, WINDOW_HEIGHT, shell);
    }
    (dir, window, visual)
}

fn var(name: &str, value: Option<&str>, sensitive: bool) -> LocalAgentVariable {
    LocalAgentVariable {
        name: name.to_string(),
        value: value.map(str::to_string),
        sensitive,
        redacted: sensitive,
    }
}

fn base_settings(arguments: Vec<String>, variables: Vec<LocalAgentVariable>) -> LocalAgentSettings {
    LocalAgentSettings {
        provider_id: DEFAULT_PROVIDER_ID.to_string(),
        enabled: true,
        display_name: Some("Agent".to_string()),
        executable: AGENT_PATH.to_string(),
        arguments,
        environment_variables: variables,
    }
}

fn ready_record(checked_at: &str) -> ProviderRecord {
    let model = ProviderModel {
        id: "default".to_string(),
        name: "Default".to_string(),
        default_flag: Some(true),
    };
    ProviderRecord {
        provider_id: DEFAULT_PROVIDER_ID.to_string(),
        status: ProviderStatus::Ready,
        found: true,
        version: Some("1.2.3".to_string()),
        sign_in_status: SignInStatus::Unknown,
        message: None,
        checked_at: checked_at.to_string(),
        models: vec![model],
        permission_modes: Vec::new(),
    }
}

fn env_data(settings: LocalAgentSettings, report: Option<Value>) -> EnvironmentViewData {
    let record_json = serde_json::to_value(ready_record(OLD_CHECKED_AT)).expect("record json");
    let profile = json!({"environment_identity": ENV_ID, "display_name": ENV_NAME});
    EnvironmentViewData::Live(Arc::new(EnvironmentParts {
        environment_profile: Arc::new(profile),
        server_settings: Arc::new(json!({"display_name": ENV_NAME})),
        keyboard_bindings: Arc::new(KeyboardBindings::default()),
        provider_records: Arc::new(json!([record_json])),
        local_agent_settings: Arc::new(vec![settings]),
        startup_report: Arc::new(report),
    }))
}

fn conn_snapshot(state: ConnectionState) -> ShellSnapshot {
    let view = LocalConnectionView {
        state,
        reason: None,
        identity: Some(ENV_ID.to_string()),
        startup_notice: None,
        caches: Default::default(),
    };
    ShellSnapshot {
        view,
        server_ready: state == ConnectionState::Connected,
        readiness_seen: true,
    }
}

fn set_conn(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    state: ConnectionState,
    env: Option<EnvironmentViewData>,
) {
    let snapshot = conn_snapshot(state);
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_shell_event(ShellEvent::Snapshot(snapshot), Duration::ZERO, cx);
        if let Some(env) = env {
            view.apply_environment_data(env, cx);
        }
        view.poll_at(Duration::ZERO, cx);
    });
    support::draw(visual);
}

fn open_providers(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    click(visual, SIDEBAR_SETTINGS_ID);
    click(visual, SETTINGS_NAV_PROVIDERS_ID);
    with_main_view(visual, window, |view, _window, cx| {
        view.poll_at(Duration::ZERO, cx)
    });
    support::draw(visual);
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

fn invalid_refusal() -> ClientError {
    let reason = Value::String(ErrorReason::InvalidRequest.as_str().to_string());
    let details = Map::from_iter([(PAYLOAD_FIELD_REASON.to_string(), reason)]);
    ClientError::server(ErrorPayload::new(ErrorTag::InvalidRequest, "hidden").with_details(details))
}

type CapturedActions = (
    Rc<RefCell<Vec<SaveRequest>>>,
    Rc<RefCell<Vec<CheckRequest>>>,
    Subscription,
);

fn capture_actions(visual: &mut VisualTestContext, window: AnyWindowHandle) -> CapturedActions {
    let saves = Rc::new(RefCell::new(Vec::new()));
    let checks = Rc::new(RefCell::new(Vec::new()));
    let saves_copy = Rc::clone(&saves);
    let checks_copy = Rc::clone(&checks);
    let sub = with_main_view(visual, window, |view, _window, cx| {
        let page = view.settings_screen().read(cx).providers_page().clone();
        cx.subscribe(
            &page,
            move |_this, _page, action: &ProviderAction, _cx| match action {
                ProviderAction::Save(req) => saves_copy.borrow_mut().push(req.clone()),
                ProviderAction::Check(req) => checks_copy.borrow_mut().push(req.clone()),
                ProviderAction::Notice(_) | ProviderAction::RequestSettingsReset => {}
            },
        )
    });
    (saves, checks, sub)
}

fn deliver_save_refusal(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    saves: &Rc<RefCell<Vec<SaveRequest>>>,
) -> SaveRequest {
    let request = saves.borrow_mut().remove(0);
    let command_id = request.command_id.clone();
    let result = Err(invalid_refusal());
    with_main_view(visual, window, |view, _window, cx| {
        let event = ShellEvent::LocalAgentSettingsUpdate { command_id, result };
        view.apply_shell_event(event, Duration::ZERO, cx);
    });
    support::draw(visual);
    request
}

fn deliver_all_refusals(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    saves: &Rc<RefCell<Vec<SaveRequest>>>,
) -> usize {
    let mut count = 0;
    while !saves.borrow().is_empty() {
        deliver_save_refusal(visual, window, saves);
        count += 1;
    }
    count
}

fn aria_str(tree: &str, role: &str, label: &str, key: &str) -> Option<String> {
    let root = serde_json::from_str::<Value>(tree).ok()?;
    root.get("nodes")?.as_object()?.values().find_map(|node| {
        let aria = node.get("aria")?;
        if aria.get("role")?.as_str() != Some(role) || aria.get("label")?.as_str() != Some(label) {
            return None;
        }
        aria.get(key)?.as_str().map(str::to_string)
    })
}

fn desc_has(tree: &str, role: &str, label: &str, word: &str) -> bool {
    aria_str(tree, role, label, "description").is_some_and(|text| text.contains(word))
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
        if focused_label(&support::a11y_tree(visual)).as_deref() == Some(label) {
            return;
        }
        visual.simulate_keystrokes("tab");
    }
    panic!("the field {label} did not take keyboard focus");
}

fn type_in(visual: &mut VisualTestContext, label: &str, text: &str, replace: bool) {
    focus_field(visual, label);
    if replace {
        let primary = match Platform::current() {
            Platform::MacOs => GPUI_PRIMARY_MACOS,
            Platform::Other => GPUI_PRIMARY_OTHER,
        };
        visual.simulate_keystrokes(&format!("{primary}-a"));
    }
    visual.simulate_input(text);
    support::draw(visual);
}

fn first_var_id(visual: &mut VisualTestContext, window: AnyWindowHandle) -> RowId {
    with_main_view(visual, window, |view, _window, cx| {
        let page = view.settings_screen().read(cx).providers_page().clone();
        page.read_with(cx, |page, _| page.model().variables()[0].id)
    })
}

fn has_label(tree: &str, label: &str) -> bool {
    let Ok(root) = serde_json::from_str::<Value>(tree) else {
        return false;
    };
    root.get("nodes")
        .and_then(Value::as_object)
        .into_iter()
        .flat_map(|nodes| nodes.values())
        .any(|node| {
            node.get("aria")
                .and_then(|aria| aria.get("label"))
                .and_then(Value::as_str)
                == Some(label)
        })
}

fn assert_check_ui(visual: &mut VisualTestContext, busy: bool) -> String {
    let tree = support::a11y_tree(visual);
    let expected = if busy {
        texts::CHECK_BUSY_LABEL
    } else {
        texts::CHECK_ARIA_LABEL
    };
    let absent = if busy {
        texts::CHECK_ARIA_LABEL
    } else {
        texts::CHECK_BUSY_LABEL
    };
    assert!(
        has_label(&tree, expected),
        "missing check control label {expected:?}: {tree}"
    );
    assert!(
        !has_label(&tree, absent),
        "unexpected check control label {absent:?}: {tree}"
    );
    assert_eq!(
        desc_has(&tree, ROLE_BUTTON, expected, DISABLED_DESCRIPTION),
        busy
    );
    tree
}

fn deliver_check_ok(visual: &mut VisualTestContext, window: AnyWindowHandle, command_id: String) {
    let now = jiff::Timestamp::now().to_string();
    let reply = CheckRequestReply {
        cursor: 2,
        provider_records: vec![ready_record(&now)],
    };
    with_main_view(visual, window, |view, _window, cx| {
        let event = ShellEvent::CheckRequest {
            command_id,
            result: Ok(reply),
        };
        view.apply_shell_event(event, Duration::ZERO, cx);
    });
    support::draw(visual);
}

fn run_row(id: &str, provider: &str, status: &str) -> ThreadRow {
    let mut row = ThreadRow::plain(id, "proj-1", id);
    row.provider = provider.to_string();
    row.presented_run = Some(PresentedRunRow {
        run_id: format!("run-{id}"),
        status: status.to_string(),
        ..PresentedRunRow::default()
    });
    row
}

fn assert_threads_note(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    threads: Vec<ThreadRow>,
    expected: Option<usize>,
) {
    with_main_view(visual, window, |view, _window, cx| {
        let data = CatalogData {
            threads: Arc::new(threads),
            ..CatalogData::default()
        };
        view.apply_catalog_data(data, cx);
        view.poll_at(Duration::ZERO, cx);
    });
    support::draw(visual);
    let tree = support::a11y_tree(visual);
    match expected {
        Some(count) => assert!(tree.contains(&texts::runs_in_flight_note(count)), "{tree}"),
        None => assert!(!tree.contains(RUNS_NOTE_PREFIX), "{tree}"),
    }
}

// Set up the agent. Check redacted variable lock and unlock. 15 A57, B200.
#[gpui::test]
fn a57_b200_redacted_variable_locks_name_and_sensitive_until_value_typed(cx: &mut TestAppContext) {
    let _guard = AppGuard(Rc::clone(&cx.app));
    let (_dir, window, mut visual) = open_window(cx, "redacted-lock", false);
    let env = env_data(
        base_settings(Vec::new(), vec![var("TOKEN", None, true)]),
        None,
    );
    set_conn(&mut visual, window, ConnectionState::Connected, Some(env));
    open_providers(&mut visual, window);
    let sens = format!(
        "providers-variable-sensitive-{}",
        first_var_id(&mut visual, window)
    );
    assert_redacted_locked(&mut visual, &sens);
    type_in(&mut visual, VAR_VALUE_ONE, SECRET_NEW_VALUE, false);
    assert_redacted_unlocked(&mut visual, &sens);
}

fn assert_redacted_locked(visual: &mut VisualTestContext, sensitive_id: &str) {
    let tree = support::a11y_tree(visual);
    assert!(tree.contains(texts::REDACTED_MARK));
    assert!(desc_has(
        &tree,
        ROLE_TEXT_INPUT,
        VAR_NAME_ONE,
        TEXT_FIELD_READ_ONLY_DESCRIPTION
    ));
    assert!(desc_has(
        &tree,
        ROLE_CHECKBOX,
        texts::VARIABLE_SENSITIVE_LABEL,
        DISABLED_DESCRIPTION
    ));
    let sens_label = texts::VARIABLE_SENSITIVE_LABEL;
    assert_eq!(
        aria_str(&tree, ROLE_CHECKBOX, sens_label, "toggled").as_deref(),
        Some("True")
    );
    click(visual, sensitive_id);
    type_in(visual, VAR_NAME_ONE, "X", false);
    let after = support::a11y_tree(visual);
    assert_eq!(
        aria_str(&after, ROLE_TEXT_INPUT, VAR_NAME_ONE, "value").as_deref(),
        Some("TOKEN")
    );
    assert_eq!(
        aria_str(&after, ROLE_CHECKBOX, sens_label, "toggled").as_deref(),
        Some("True")
    );
}

fn assert_redacted_unlocked(visual: &mut VisualTestContext, sensitive_id: &str) {
    let tree = support::a11y_tree(visual);
    assert!(!tree.contains(texts::REDACTED_MARK));
    assert!(!tree.contains(SECRET_NEW_VALUE));
    assert!(!desc_has(
        &tree,
        ROLE_TEXT_INPUT,
        VAR_NAME_ONE,
        TEXT_FIELD_READ_ONLY_DESCRIPTION
    ));
    let sens_label = texts::VARIABLE_SENSITIVE_LABEL;
    assert!(!desc_has(
        &tree,
        ROLE_CHECKBOX,
        sens_label,
        DISABLED_DESCRIPTION
    ));
    type_in(visual, VAR_NAME_ONE, "API_TOKEN", true);
    click(visual, sensitive_id);
    let after = support::a11y_tree(visual);
    assert_eq!(
        aria_str(&after, ROLE_TEXT_INPUT, VAR_NAME_ONE, "value").as_deref(),
        Some("API_TOKEN")
    );
    assert_eq!(
        aria_str(&after, ROLE_CHECKBOX, sens_label, "toggled").as_deref(),
        Some("False")
    );
}

// Set up the agent. Check refused save after Escape closes settings. 15 A45, A70, B215, E28.
#[gpui::test]
fn a45_b215_e28_refused_save_after_escape_shows_error_notice(cx: &mut TestAppContext) {
    let _guard = AppGuard(Rc::clone(&cx.app));
    let (_dir, window, mut visual) = open_window(cx, "escape-refusal", true);
    let env = env_data(base_settings(Vec::new(), Vec::new()), None);
    set_conn(&mut visual, window, ConnectionState::Connected, Some(env));
    open_providers(&mut visual, window);
    let (saves, _checks, _sub) = capture_actions(&mut visual, window);
    type_in(&mut visual, texts::EXECUTABLE_LABEL, BAD_AGENT_PATH, true);
    support::press(&mut visual, "escape");
    support::draw(&mut visual);
    assert!(visual.debug_bounds(SETTINGS_SCREEN_ID).is_none());
    assert_eq!(saves.borrow().len(), 1);
    let request = deliver_save_refusal(&mut visual, window, &saves);
    assert_eq!(request.input.executable, BAD_AGENT_PATH);
    assert!(visual.debug_bounds(NOTICE_FIRST_ID).is_some());
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(&texts::save_refusal_notice(REFUSAL_WORDS)));
    open_providers(&mut visual, window);
    let reopened = support::a11y_tree(&mut visual);
    assert_eq!(
        aria_str(&reopened, ROLE_TEXT_INPUT, texts::EXECUTABLE_LABEL, "value").as_deref(),
        Some(AGENT_PATH)
    );
}

// Set up the agent. Check open page refusals revert or keep rows. 15 A70, E28.
#[gpui::test]
fn a70_e28_open_page_refusals_revert_switch_and_keep_list_rows_with_notes(cx: &mut TestAppContext) {
    let _guard = AppGuard(Rc::clone(&cx.app));
    let (_dir, window, mut visual) = open_window(cx, "open-refusals", true);
    let settings = base_settings(
        vec!["--one".to_string()],
        vec![var("API", Some("v1"), false)],
    );
    set_conn(
        &mut visual,
        window,
        ConnectionState::Connected,
        Some(env_data(settings, None)),
    );
    open_providers(&mut visual, window);
    let (saves, _checks, _sub) = capture_actions(&mut visual, window);
    refuse_switch_and_executable(&mut visual, window, &saves);
    refuse_argument_and_variable(&mut visual, window, &saves);
    click(&mut visual, SETTINGS_NAV_BASIC_ID);
    click(&mut visual, SETTINGS_NAV_PROVIDERS_ID);
    let reset = support::a11y_tree(&mut visual);
    assert_eq!(
        aria_str(&reset, ROLE_TEXT_INPUT, ARG_ONE, "value").as_deref(),
        Some("--one")
    );
    assert!(!reset.contains(LIST_REFUSAL_PREFIX));
}

fn refuse_switch_and_executable(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    saves: &Rc<RefCell<Vec<SaveRequest>>>,
) {
    click(visual, ENABLED_ID);
    deliver_save_refusal(visual, window, saves);
    let after_switch = support::a11y_tree(visual);
    assert!(after_switch.contains(&texts::save_refusal_notice(REFUSAL_WORDS)));
    assert_eq!(
        aria_str(&after_switch, ROLE_SWITCH, texts::ENABLED_LABEL, "toggled").as_deref(),
        Some("True")
    );
    type_in(visual, texts::EXECUTABLE_LABEL, BAD_AGENT_PATH, true);
    visual.simulate_keystrokes("enter");
    support::draw(visual);
    deliver_save_refusal(visual, window, saves);
    let after_exec = support::a11y_tree(visual);
    assert_eq!(
        aria_str(
            &after_exec,
            ROLE_TEXT_INPUT,
            texts::EXECUTABLE_LABEL,
            "value"
        )
        .as_deref(),
        Some(AGENT_PATH)
    );
}

fn refuse_argument_and_variable(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    saves: &Rc<RefCell<Vec<SaveRequest>>>,
) {
    type_in(visual, ARG_ONE, "--changed", true);
    visual.simulate_keystrokes("enter");
    support::draw(visual);
    assert!(deliver_all_refusals(visual, window, saves) > 0);
    click(visual, ADD_VARIABLE_ID);
    type_in(visual, VAR_NAME_TWO, "EXTRA", false);
    visual.simulate_keystrokes("tab");
    support::draw(visual);
    assert!(deliver_all_refusals(visual, window, saves) > 0);
    type_in(visual, VAR_VALUE_TWO, "v2", false);
    visual.simulate_keystrokes("enter");
    support::draw(visual);
    assert!(deliver_all_refusals(visual, window, saves) > 0);
    let tree = support::a11y_tree(visual);
    assert_eq!(
        aria_str(&tree, ROLE_TEXT_INPUT, ARG_ONE, "value").as_deref(),
        Some("--changed")
    );
    assert_eq!(
        aria_str(&tree, ROLE_TEXT_INPUT, VAR_NAME_TWO, "value").as_deref(),
        Some("EXTRA")
    );
    let value_prefix = format!("\"value\": \"{LIST_REFUSAL_PREFIX}");
    assert_eq!(tree.matches(&value_prefix).count(), 2);
}

// Set up the agent. Check button state and screen reader label while check runs. 15 A61, B211, 08 B70.
#[gpui::test]
fn a61_b211_check_control_disables_while_running_and_shows_checked_time(cx: &mut TestAppContext) {
    let _guard = AppGuard(Rc::clone(&cx.app));
    let (_dir, window, mut visual) = open_window(cx, "check-busy", true);
    let env = env_data(base_settings(Vec::new(), Vec::new()), None);
    set_conn(&mut visual, window, ConnectionState::Connected, Some(env));
    open_providers(&mut visual, window);
    let (_saves, checks, _sub) = capture_actions(&mut visual, window);
    assert_check_ui(&mut visual, false);
    click(&mut visual, CHECK_ID);
    assert_eq!(checks.borrow().len(), 1);
    assert_check_ui(&mut visual, true);
    click(&mut visual, CHECK_ID);
    assert_eq!(checks.borrow().len(), 1, "second check fired while busy");
    let command_id = checks.borrow()[0].command_id.clone();
    deliver_check_ok(&mut visual, window, command_id);
    let done = assert_check_ui(&mut visual, false);
    assert!(
        done.contains("Checked just now"),
        "missing checked time: {done}"
    );
}

// Set up the agent. Check disconnected page shows only the connection note. 15 A62, A76, B212.
#[gpui::test]
fn a62_a76_b212_disconnected_page_shows_only_connection_note(cx: &mut TestAppContext) {
    let _guard = AppGuard(Rc::clone(&cx.app));
    let (_dir, window, mut visual) = open_window(cx, "disconnected-only", false);
    let env = env_data(base_settings(Vec::new(), Vec::new()), None);
    set_conn(
        &mut visual,
        window,
        ConnectionState::Reconnecting,
        Some(env.clone()),
    );
    open_providers(&mut visual, window);
    assert_only_connection_note(&mut visual);
    set_conn(&mut visual, window, ConnectionState::Connected, Some(env));
    assert!(visual.debug_bounds(ENABLED_ID).is_some());
    assert!(visual.debug_bounds(CHECK_ID).is_some());
    let connected = support::a11y_tree(&mut visual);
    assert!(!connected.contains(&texts::not_connected_note(ENV_NAME)));
    assert!(connected.contains(texts::DISPLAY_NAME_LABEL));
    set_conn(&mut visual, window, ConnectionState::Reconnecting, None);
    assert_only_connection_note(&mut visual);
}

fn assert_only_connection_note(visual: &mut VisualTestContext) {
    assert!(visual.debug_bounds(ENABLED_ID).is_none());
    assert!(visual.debug_bounds(CHECK_ID).is_none());
    assert!(visual.debug_bounds(ADD_VARIABLE_ID).is_none());
    let tree = support::a11y_tree(visual);
    assert!(tree.contains(&texts::not_connected_note(ENV_NAME)));
    assert!(!tree.contains(texts::DISPLAY_NAME_LABEL));
    assert!(!tree.contains(texts::RECORD_HEADING));
    assert!(!tree.contains(RUNS_NOTE_PREFIX));
}

// Set up the agent. Check active run count note. 15 A77, B237.
#[gpui::test]
fn a77_b237_runs_in_flight_note_tracks_active_local_runs(cx: &mut TestAppContext) {
    let _guard = AppGuard(Rc::clone(&cx.app));
    let (_dir, window, mut visual) = open_window(cx, "runs-note", false);
    let env = env_data(base_settings(Vec::new(), Vec::new()), None);
    set_conn(&mut visual, window, ConnectionState::Connected, Some(env));
    open_providers(&mut visual, window);
    assert_threads_note(&mut visual, window, Vec::new(), None);
    let one = vec![
        run_row("thread-1", DEFAULT_PROVIDER_ID, "running"),
        run_row("thread-2", DEFAULT_PROVIDER_ID, "completed"),
        run_row("thread-other", OTHER_PROVIDER_ID, "running"),
    ];
    assert_threads_note(&mut visual, window, one, Some(1));
    let two = vec![
        run_row("thread-1", DEFAULT_PROVIDER_ID, "running"),
        run_row("thread-2", DEFAULT_PROVIDER_ID, "preparing"),
    ];
    assert_threads_note(&mut visual, window, two, Some(2));
    let done = vec![
        run_row("thread-1", DEFAULT_PROVIDER_ID, "failed"),
        run_row("thread-2", DEFAULT_PROVIDER_ID, "completed"),
    ];
    assert_threads_note(&mut visual, window, done, None);
}

fn apply_conn_tick(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    state: ConnectionState,
) -> String {
    with_main_view(visual, window, |view, _window, cx| {
        let event = ShellEvent::Snapshot(conn_snapshot(state));
        view.apply_shell_event(event, Duration::ZERO, cx);
        view.poll_at(Duration::ZERO, cx);
    });
    support::draw(visual);
    visual
        .update(|window, _| window.debug_a11y_tree_json())
        .unwrap_or_default()
}

// Set up the agent. Check snapshot changes update the page in one poll. 15 A62, B212.
#[gpui::test]
fn a62_b212_snapshot_updates_providers_page_in_same_poll(cx: &mut TestAppContext) {
    let _guard = AppGuard(Rc::clone(&cx.app));
    let (_dir, window, mut visual) = open_window(cx, "late-snapshot", false);
    let env = env_data(base_settings(Vec::new(), Vec::new()), None);
    set_conn(&mut visual, window, ConnectionState::Connected, Some(env));
    open_providers(&mut visual, window);
    let initial = support::a11y_tree(&mut visual);
    assert!(visual.debug_bounds(CHECK_ID).is_some());
    assert!(initial.contains(texts::EXECUTABLE_LABEL));
    let note = texts::not_connected_note(ENV_NAME);
    let disconnected = apply_conn_tick(&mut visual, window, ConnectionState::Connecting);
    assert!(visual.debug_bounds(CHECK_ID).is_none());
    assert!(disconnected.contains(&note));
    assert!(!disconnected.contains(texts::EXECUTABLE_LABEL));
    let restored = apply_conn_tick(&mut visual, window, ConnectionState::Connected);
    assert!(visual.debug_bounds(CHECK_ID).is_some());
    assert!(restored.contains(texts::EXECUTABLE_LABEL));
    assert!(!restored.contains(&note));
}
