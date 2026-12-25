//! GPUI window tests for the keyboard bindings settings page of spec 15.

use super::support;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, AppContext, KeyDownEvent, Keystroke, Modifiers, TestAppContext,
    VisualTestContext,
};
use raktar_app::binding_dispatch::default_binding_rules;
use raktar_app::catalog_data::{ProjectRow, ThreadRow};
use raktar_app::environment_bindings::{
    KeyboardBindingRule, KeyboardBindings, NEW_THREAD_ACTION, NEW_THREAD_DEFAULT_CHORD,
    NEW_THREAD_DEFAULT_CONDITION, SIDEBAR_SHOW_HIDE_ACTION, STOP_WORK_ACTION,
};
use raktar_app::environment_data::EnvironmentViewData;
use raktar_app::environment_parts::EnvironmentParts;
use raktar_app::keyboard_bindings_model::{
    KeyboardBindingsEnvironment, KeyboardBindingsEvent, ResetBindingRequest, SaveBindingRequest,
};
use raktar_app::keyboard_bindings_page::{
    KEYBOARD_BINDINGS_BUSY_NOTE_ID, KEYBOARD_BINDINGS_CONNECTION_NOTE_ID,
    KEYBOARD_BINDINGS_PAGE_ID, KEYBOARD_BINDINGS_READ_ONLY_NOTE_ID, binding_clear_id,
    binding_condition_id, binding_conflict_id, binding_record_id, binding_reset_id, binding_row_id,
    binding_save_id,
};
use raktar_app::keyboard_bindings_texts as texts;
use raktar_app::keyboard_bindings_wiring::BindingCall;
use raktar_app::local_connection::LocalConnectionView;
use raktar_app::main_window::{AppRuntime, MainWindow, install_quit_observer, open_main_window};
use raktar_app::preferences::{AppearanceMode, DevicePreferences};
use raktar_app::route_view::{CatalogData, Route};
use raktar_app::settings_texts;
use raktar_app::shared_texts::DISABLED_DESCRIPTION;
use raktar_app::shell_runner::{ShellEvent, ShellHandle, ShellSnapshot};
use raktar_app::shortcuts::Platform;
use raktar_app::sidebar_view::SIDEBAR_PANEL_ID;
use raktar_app::storage::FileStateStore;
use raktar_app::theme::Theme;
use raktar_app::window_placement::{Placement, PlacementTracker};
use raktar_client::{BindingReply, BindingRule, ClientError, ConnectionState, FailureReason};
use raktar_wire::{ErrorPayload, ErrorTag, PAYLOAD_FIELD_REASON};
use serde_json::{Map, Value, json};

const ENV_ID: &str = "env-1";
const ENV_NAME: &str = "Workstation";
const PROJECT_ID: &str = "p1";
const THREAD_ID: &str = "t1";
const WINDOW_WIDTH: i32 = 1100;
const WINDOW_HEIGHT: i32 = 720;

static NEXT_ID: AtomicUsize = AtomicUsize::new(1);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-app-kb-win-{name}-{}-{id}",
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

#[derive(Default)]
struct RecordedCalls {
    saves: Mutex<Vec<SaveBindingRequest>>,
    resets: Mutex<Vec<ResetBindingRequest>>,
}

impl RecordedCalls {
    fn saves(&self) -> Vec<SaveBindingRequest> {
        self.saves.lock().expect("saves").clone()
    }

    fn resets(&self) -> Vec<ResetBindingRequest> {
        self.resets.lock().expect("resets").clone()
    }
}

impl BindingCall for RecordedCalls {
    fn start_save(&self, request: SaveBindingRequest) {
        self.saves.lock().expect("saves").push(request);
    }

    fn start_reset(&self, request: ResetBindingRequest) {
        self.resets.lock().expect("resets").push(request);
    }
}

fn primary_key(suffix: &str) -> &'static str {
    match (Platform::current(), suffix) {
        (Platform::MacOs, "b") => "cmd-b",
        (Platform::MacOs, "n") => "cmd-n",
        (Platform::MacOs, "k") => "cmd-k",
        (Platform::MacOs, "j") => "cmd-j",
        (Platform::MacOs, "shift-o") => "cmd-shift-o",
        (_, "b") => "ctrl-b",
        (_, "n") => "ctrl-n",
        (_, "k") => "ctrl-k",
        (_, "j") => "ctrl-j",
        (_, "shift-o") => "ctrl-shift-o",
        _ => panic!("unknown key suffix {suffix}"),
    }
}

fn primary_label(key: &str) -> String {
    match Platform::current() {
        Platform::MacOs => format!("Command+{key}"),
        Platform::Other => format!("Control+{key}"),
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

fn disconnected_snapshot() -> ShellSnapshot {
    ShellSnapshot {
        view: LocalConnectionView {
            state: ConnectionState::Reconnecting,
            reason: Some(FailureReason::NetworkFailure),
            identity: Some(ENV_ID.to_string()),
            startup_notice: None,
            caches: Default::default(),
        },
        server_ready: true,
        readiness_seen: true,
    }
}

fn live_environment(rules: Vec<KeyboardBindingRule>) -> EnvironmentViewData {
    EnvironmentViewData::Live(Arc::new(EnvironmentParts {
        environment_profile: Arc::new(json!({
            "environment_identity": ENV_ID,
            "display_name": ENV_NAME
        })),
        server_settings: Arc::new(json!({ "display_name": ENV_NAME })),
        keyboard_bindings: Arc::new(KeyboardBindings {
            effective: rules,
            problems: Vec::new(),
        }),
        provider_records: Arc::new(json!([])),
        local_agent_settings: Arc::new(Vec::new()),
        startup_report: Arc::new(None),
    }))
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

fn open_connected(
    cx: &mut TestAppContext,
    name: &str,
) -> (
    TempDir,
    AnyWindowHandle,
    VisualTestContext,
    Arc<RecordedCalls>,
) {
    let dir = TempDir::new(name);
    let store = FileStateStore::new(dir.path());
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
    let calls = Arc::new(RecordedCalls::default());
    let call_ref = Arc::clone(&calls);
    with_main_view(&mut visual, window, |view, window, cx| {
        view.set_binding_call(call_ref);
        view.apply_shell_event(
            ShellEvent::Snapshot(connected_snapshot()),
            Duration::ZERO,
            cx,
        );
        view.apply_environment_data(live_environment(default_binding_rules()), cx);
        view.apply_catalog_data(sample_catalog(), cx);
        view.open_route(
            Route::Thread {
                environment_id: ENV_ID.to_string(),
                thread_id: THREAD_ID.to_string(),
            },
            window,
            cx,
        );
        view.welcome_start_without_agent(cx);
        view.poll_at(Duration::ZERO, cx);
    });
    support::draw(&mut visual);
    (dir, window, visual, calls)
}

fn click(visual: &mut VisualTestContext, selector: &str) {
    let bounds = support::bounds_of(visual, selector)
        .unwrap_or_else(|| panic!("missing element {selector}"));
    visual.simulate_click(bounds.center(), Modifiers::none());
    support::draw(visual);
}

fn has_selector(visual: &mut VisualTestContext, selector: &str) -> bool {
    support::bounds_of(visual, selector).is_some()
}

fn open_keyboard_page(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    with_main_view(visual, window, |view, window, cx| {
        view.open_settings(None, window, cx);
    });
    support::draw(visual);
    click(visual, "settings-nav-keyboard");
}

fn draft_id(visual: &mut VisualTestContext, window: AnyWindowHandle) -> Option<String> {
    with_main_view(visual, window, |view, _, _| match view.route() {
        Route::Draft { draft_id, .. } => Some(draft_id.clone()),
        _ => None,
    })
}

fn open_thread_route(visual: &mut VisualTestContext, window: AnyWindowHandle) {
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

fn to_wire(rules: &[KeyboardBindingRule]) -> Vec<BindingRule> {
    rules
        .iter()
        .map(|rule| BindingRule {
            action: rule.action.clone(),
            chord: rule.chord.clone(),
            condition: rule.condition.clone(),
        })
        .collect()
}

fn reply_with_rules(rules: Vec<KeyboardBindingRule>) -> BindingReply {
    BindingReply {
        cursor: 2,
        effective: to_wire(&rules),
        problems: Vec::new(),
    }
}

fn error_with_reason(tag: ErrorTag, reason: &str, message: &str) -> ClientError {
    let mut details = Map::new();
    details.insert(
        PAYLOAD_FIELD_REASON.to_string(),
        Value::String(reason.to_string()),
    );
    let payload = ErrorPayload::new(tag, message).with_details(details);
    ClientError::server(payload)
}

#[gpui::test]
fn b217_b31_b32_a12_a37_open_page_lists_new_thread_rows_and_conditions(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, _calls) = open_connected(cx, "open-page");
    open_keyboard_page(&mut visual, window);
    assert!(has_selector(&mut visual, "settings-nav-basic"));
    assert!(has_selector(&mut visual, "settings-nav-look"));
    assert!(has_selector(&mut visual, "settings-nav-composer"));
    assert!(has_selector(&mut visual, "settings-nav-keyboard"));
    assert!(has_selector(&mut visual, "settings-nav-providers"));
    assert!(has_selector(&mut visual, KEYBOARD_BINDINGS_PAGE_ID));
    assert!(has_selector(&mut visual, &binding_row_id(0)));
    assert!(has_selector(&mut visual, &binding_row_id(1)));
    assert!(!has_selector(&mut visual, &binding_row_id(2)));
    assert!(has_selector(&mut visual, &binding_condition_id(0)));
    assert!(!has_selector(&mut visual, &binding_save_id(0)));
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(settings_texts::PAGE_KEYBOARD_TITLE));
    assert!(tree.contains(texts::action_label(NEW_THREAD_ACTION)));
    assert!(tree.contains(&texts::condition_label(Some(NEW_THREAD_DEFAULT_CONDITION))));
    assert!(!tree.contains(texts::action_label(SIDEBAR_SHOW_HIDE_ACTION)));
    assert!(!tree.contains(texts::action_label(STOP_WORK_ACTION)));
}

#[gpui::test]
fn b219_a66_recording_rules_in_window(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, _calls) = open_connected(cx, "recording");
    open_keyboard_page(&mut visual, window);
    assert!(has_selector(&mut visual, SIDEBAR_PANEL_ID));

    click(&mut visual, &binding_record_id(0));
    assert!(support::a11y_tree(&mut visual).contains(texts::RECORD_PROMPT));
    let mut dead = Keystroke::parse("^").expect("dead key");
    dead.key_char = Some("^".to_string());
    visual.simulate_event(KeyDownEvent {
        keystroke: dead,
        is_held: false,
        prefer_character_input: true,
    });
    support::draw(&mut visual);
    assert!(support::a11y_tree(&mut visual).contains(texts::RECORD_PROMPT));
    click(&mut visual, "settings-header");
    assert!(!support::a11y_tree(&mut visual).contains(texts::RECORD_PROMPT));
    assert!(!has_selector(&mut visual, &binding_save_id(0)));

    click(&mut visual, &binding_record_id(0));
    support::press(&mut visual, "shift");
    support::draw(&mut visual);
    assert!(support::a11y_tree(&mut visual).contains(texts::RECORD_PROMPT));
    support::key_down(&mut visual, primary_key("k"), true);
    support::draw(&mut visual);
    assert!(support::a11y_tree(&mut visual).contains(texts::RECORD_PROMPT));
    support::press(&mut visual, "escape");
    support::draw(&mut visual);
    assert!(has_selector(&mut visual, "settings-screen"));
    assert!(!has_selector(&mut visual, &binding_save_id(0)));

    click(&mut visual, &binding_record_id(0));
    support::press(&mut visual, primary_key("b"));
    support::draw(&mut visual);
    assert!(has_selector(&mut visual, SIDEBAR_PANEL_ID));
    assert!(has_selector(&mut visual, &binding_save_id(0)));

    click(&mut visual, &binding_record_id(0));
    support::press(&mut visual, "tab");
    support::draw(&mut visual);
    assert!(support::a11y_tree(&mut visual).contains("Tab"));

    click(&mut visual, &binding_record_id(0));
    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    assert!(support::a11y_tree(&mut visual).contains("Enter"));
}

#[gpui::test]
fn b35_e8_a19_clear_shows_disabled_save_and_sends_no_call(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, calls) = open_connected(cx, "empty-save");
    open_keyboard_page(&mut visual, window);
    click(&mut visual, &binding_clear_id(0));
    assert!(has_selector(&mut visual, &binding_save_id(0)));
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(texts::EMPTY_CHORD_TEXT));
    assert!(tree.contains(DISABLED_DESCRIPTION));
    click(&mut visual, &binding_save_id(0));
    assert!(calls.saves().is_empty());
}

#[gpui::test]
fn b37_b38_e4_a14_conflict_warning_names_active_binding_and_allows_save(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, calls) = open_connected(cx, "conflict");
    open_keyboard_page(&mut visual, window);
    click(&mut visual, &binding_record_id(0));
    support::press(&mut visual, primary_key("b"));
    support::draw(&mut visual);
    assert!(has_selector(&mut visual, &binding_conflict_id(0)));
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(texts::action_label(SIDEBAR_SHOW_HIDE_ACTION)));
    click(&mut visual, &binding_save_id(0));
    assert_eq!(calls.saves().len(), 1);
}

#[gpui::test]
fn b33_b34_b35_b36_a13_a41_save_use_new_shortcut_and_reset_flow(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, calls) = open_connected(cx, "save-reset");
    open_keyboard_page(&mut visual, window);
    click(&mut visual, &binding_record_id(0));
    support::press(&mut visual, primary_key("k"));
    support::draw(&mut visual);
    click(&mut visual, &binding_save_id(0));
    let save = calls.saves().pop().expect("save request");
    assert_eq!(save.binding.chord, "primary+k");
    assert_eq!(
        save.binding.condition.as_deref(),
        Some(NEW_THREAD_DEFAULT_CONDITION)
    );
    assert!(support::a11y_tree(&mut visual).contains(texts::SAVE_BUSY_LABEL));
    assert!(has_selector(&mut visual, KEYBOARD_BINDINGS_BUSY_NOTE_ID));
    support::press(&mut visual, "escape");
    support::draw(&mut visual);
    open_keyboard_page(&mut visual, window);
    assert!(support::a11y_tree(&mut visual).contains(texts::SAVE_BUSY_LABEL));
    assert!(has_selector(&mut visual, KEYBOARD_BINDINGS_BUSY_NOTE_ID));

    let mut after_save = default_binding_rules();
    after_save.retain(|rule| {
        !(rule.action == NEW_THREAD_ACTION && rule.chord == NEW_THREAD_DEFAULT_CHORD)
    });
    after_save.push(KeyboardBindingRule {
        action: NEW_THREAD_ACTION.to_string(),
        chord: "primary+k".to_string(),
        condition: Some(NEW_THREAD_DEFAULT_CONDITION.to_string()),
    });
    deliver_save_reply(
        &mut visual,
        window,
        save.command_id,
        Ok(reply_with_rules(after_save)),
    );

    support::press(&mut visual, "escape");
    support::draw(&mut visual);
    assert!(visual.debug_bounds("settings-screen").is_none());
    verify_saved_shortcuts_in_window(&mut visual, window);

    open_keyboard_page(&mut visual, window);
    click(&mut visual, &binding_reset_id(1));
    let reset = calls.resets().pop().expect("reset request");
    assert_eq!(reset.default_binding.chord, NEW_THREAD_DEFAULT_CHORD);
    assert_eq!(reset.replaced_binding.chord, "primary+k");
    deliver_reset_reply(
        &mut visual,
        window,
        reset.command_id,
        Ok(reply_with_rules(default_binding_rules())),
    );
    support::press(&mut visual, "escape");
    support::draw(&mut visual);
    open_thread_route(&mut visual, window);
    support::press(&mut visual, primary_key("n"));
    support::draw(&mut visual);
    assert!(draft_id(&mut visual, window).is_some());
}

fn verify_saved_shortcuts_in_window(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    open_thread_route(visual, window);
    support::press(visual, primary_key("n"));
    support::draw(visual);
    assert!(draft_id(visual, window).is_none());

    support::press(visual, primary_key("k"));
    support::draw(visual);
    assert!(draft_id(visual, window).is_some());

    open_thread_route(visual, window);
    support::press(visual, primary_key("shift-o"));
    support::draw(visual);
    assert!(draft_id(visual, window).is_some());
}

// The app syncs the page in its poll after events.
fn deliver_and_poll(visual: &mut VisualTestContext, window: AnyWindowHandle, event: ShellEvent) {
    with_main_view(visual, window, |view, _, cx| {
        view.apply_shell_event(event, Duration::ZERO, cx);
    });
    support::draw(visual);
    with_main_view(visual, window, |view, _, cx| {
        view.poll_at(Duration::ZERO, cx);
    });
    support::draw(visual);
}

fn deliver_save_reply(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    command_id: String,
    result: Result<BindingReply, ClientError>,
) {
    deliver_and_poll(
        visual,
        window,
        ShellEvent::KeyboardBindingSave { command_id, result },
    );
}

fn deliver_reset_reply(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    command_id: String,
    result: Result<BindingReply, ClientError>,
) {
    deliver_and_poll(
        visual,
        window,
        ShellEvent::KeyboardBindingReset { command_id, result },
    );
}

#[gpui::test]
fn b35_e3_e21_e22_a17_a38_a40_refused_save_keeps_draft_and_old_shortcut(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, calls) = open_connected(cx, "refused-save");
    open_keyboard_page(&mut visual, window);
    click(&mut visual, &binding_record_id(0));
    support::press(&mut visual, primary_key("k"));
    support::draw(&mut visual);
    click(&mut visual, &binding_save_id(0));
    let first = calls.saves().pop().expect("first save");
    let invalid = ClientError::server(ErrorPayload::new(ErrorTag::InvalidRequest, "bad chord"));
    deliver_save_reply(&mut visual, window, first.command_id, Err(invalid));
    support::draw(&mut visual);
    assert!(visual.debug_bounds("notice-item-0").is_some());
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(&primary_label("K")));
    assert!(has_selector(&mut visual, &binding_save_id(0)));

    click(&mut visual, &binding_record_id(0));
    support::press(&mut visual, primary_key("j"));
    support::draw(&mut visual);
    click(&mut visual, &binding_save_id(0));
    let second = calls.saves().pop().expect("second save");
    let full = error_with_reason(ErrorTag::Conflict, "binding-list-full", "list full");
    deliver_save_reply(&mut visual, window, second.command_id, Err(full));
    support::draw(&mut visual);
    assert!(support::a11y_tree(&mut visual).contains("saved binding list is full"));
    assert!(support::a11y_tree(&mut visual).contains(&primary_label("J")));

    support::press(&mut visual, "escape");
    support::draw(&mut visual);
    open_thread_route(&mut visual, window);
    support::press(&mut visual, primary_key("k"));
    support::draw(&mut visual);
    assert!(draft_id(&mut visual, window).is_none());
    support::press(&mut visual, primary_key("n"));
    support::draw(&mut visual);
    assert!(draft_id(&mut visual, window).is_some());
}

#[gpui::test]
fn b212_b215_e5_e6_a18_a62_a64_disconnect_read_only_and_escape_discards(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, calls) = open_connected(cx, "disconnect");
    open_keyboard_page(&mut visual, window);
    click(&mut visual, &binding_record_id(0));
    assert!(support::a11y_tree(&mut visual).contains(texts::RECORD_PROMPT));

    with_main_view(&mut visual, window, |view, _, cx| {
        view.apply_shell_event(
            ShellEvent::Snapshot(disconnected_snapshot()),
            Duration::ZERO,
            cx,
        );
    });
    support::draw(&mut visual);
    assert!(
        visual
            .debug_bounds(KEYBOARD_BINDINGS_CONNECTION_NOTE_ID)
            .is_some()
    );
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(ENV_NAME));
    assert!(!tree.contains(texts::RECORD_PROMPT));
    click(&mut visual, &binding_record_id(0));
    assert!(!support::a11y_tree(&mut visual).contains(texts::RECORD_PROMPT));

    click(&mut visual, "settings-nav-look");
    click(&mut visual, "settings-appearance-dark");
    assert_eq!(
        visual
            .update(|_, app| *app.global::<DevicePreferences>())
            .appearance_mode,
        AppearanceMode::Dark
    );

    reconnect_and_check_escape_and_read_only(&mut visual, window, &calls);
}

fn reconnect_and_check_escape_and_read_only(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    calls: &Arc<RecordedCalls>,
) {
    with_main_view(visual, window, |view, _, cx| {
        view.apply_shell_event(
            ShellEvent::Snapshot(connected_snapshot()),
            Duration::ZERO,
            cx,
        );
    });
    support::draw(visual);
    click(visual, "settings-nav-keyboard");
    click(visual, &binding_record_id(0));
    support::press(visual, primary_key("k"));
    support::draw(visual);
    assert!(has_selector(visual, &binding_save_id(0)));
    support::press(visual, "escape");
    support::draw(visual);
    assert!(visual.debug_bounds("settings-screen").is_none());

    open_keyboard_page(visual, window);
    assert!(!has_selector(visual, &binding_save_id(0)));

    click(visual, &binding_record_id(0));
    support::press(visual, primary_key("k"));
    support::draw(visual);
    click(visual, &binding_save_id(0));
    let save = calls.saves().pop().expect("save");
    let lost = ClientError::transport(FailureReason::NetworkFailure, "connection dropped");
    deliver_save_reply(visual, window, save.command_id, Err(lost));
    support::draw(visual);
    assert!(support::a11y_tree(visual).contains(texts::SAVE_UNKNOWN_NOTICE));

    with_main_view(visual, window, |view, _, cx| {
        let page = view
            .settings_screen()
            .read(cx)
            .keyboard_bindings_page()
            .clone();
        page.update(cx, |page, cx| {
            page.apply_from_main(
                KeyboardBindingsEvent::Environment(KeyboardBindingsEnvironment {
                    connected: true,
                    can_update: false,
                    environment_name: ENV_NAME.to_string(),
                    platform: Platform::current(),
                }),
                cx,
            );
        });
    });
    support::draw(visual);
    assert!(
        visual
            .debug_bounds(KEYBOARD_BINDINGS_READ_ONLY_NOTE_ID)
            .is_some()
    );
    assert!(support::a11y_tree(visual).contains(texts::READ_ONLY_NOTE));
}
