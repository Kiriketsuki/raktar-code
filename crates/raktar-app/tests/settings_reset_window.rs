//! GPUI window tests for the rejected settings file notice, providers banner and reset dialog.

mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, AppContext, Bounds, Modifiers, Pixels, TestAppContext, VisualTestContext,
    Window, px,
};
use raktar_app::client_ids::IdError;
use raktar_app::dialog::{Dialog, DialogView};
use raktar_app::environment_bindings::{KeyboardBindingProblem, KeyboardBindings};
use raktar_app::environment_data::EnvironmentViewData;
use raktar_app::environment_parts::EnvironmentParts;
use raktar_app::local_connection::LocalConnectionView;
use raktar_app::main_window::{AppRuntime, MainWindow, install_quit_observer, open_main_window};
use raktar_app::notices::NoticeKind;
use raktar_app::preferences::DevicePreferences;
use raktar_app::route_view::CatalogData;
use raktar_app::settings_model::SettingsPageId;
use raktar_app::settings_reset_host::SettingsResetCall;
use raktar_app::settings_reset_model::ResetDialogState;
use raktar_app::settings_reset_texts::{
    KEYBOARD_BINDING_PROBLEM_NOTICE_ID, RESET_ALREADY_CLEAR_NOTICE, RESET_CONTROL_ARIA_LABEL,
    RESET_CONTROL_LABEL, RESET_DIALOG_BUSY_LABEL, RESET_DIALOG_TEXT, RESET_DIALOG_TITLE,
    RESET_SUCCESS_NOTICE, SETTINGS_REJECTED_NOTICE_ID, SETTINGS_RESET_ALREADY_CLEAR_NOTICE_ID,
    SETTINGS_RESET_FAILED_NOTICE_ID, SETTINGS_RESET_ID_FAILED_NOTICE_ID,
    SETTINGS_RESET_SUCCESS_NOTICE_ID, reset_failed_notice,
};
use raktar_app::shell_runner::{ShellEvent, ShellHandle, ShellSnapshot};
use raktar_app::storage::FileStateStore;
use raktar_app::theme::Theme;
use raktar_app::window_placement::{Placement, PlacementTracker};
use raktar_client::{ClientError, ConnectionState, ConnectionUpdate, FailureReason};
use raktar_wire::{
    ErrorPayload, ErrorTag, PAYLOAD_FIELD_REASON, SETTINGS_FILE_NOT_REJECTED,
    SETTINGS_FILE_REJECTED,
};
use serde_json::{Map, Value, json};

const NORMAL_WIDTH: i32 = 1100;
const NORMAL_HEIGHT: i32 = 780;
const NARROW_WIDTH: i32 = 400;
const SHORT_HEIGHT: i32 = 360;
const TINY_DIALOG_WIDTH: f32 = 320.0;
const TINY_DIALOG_HEIGHT: f32 = 220.0;
const TAB_SEARCH_LIMIT: usize = 40;
const PROBLEM_TEXT: &str = "The server rejected the stored settings, so default settings apply and a save of these settings fails.";
const SECOND_PROBLEM_TEXT: &str =
    "The server rejected the stored settings again. Default settings apply.";
const PROVIDERS_BANNER_SELECTOR: &str = "providers-settings-reset-banner";
const PROVIDERS_RESET_SELECTOR: &str = "providers-settings-reset-button";
const NOTICE_ITEM_SELECTOR: &str = "notice-item-0";
const NOTICE_ACTION_SELECTOR: &str = "notice-action-0";
const NOTICE_CLOSE_SELECTOR: &str = "notice-close-0";
const NOTICE_REASON_COPY_SELECTOR: &str = "notice-reason-copy-0";
const NOTICE_ACTION_ELEMENT_ID: &str = "notice-action-settings-file-rejected";
const DIALOG_SELECTOR: &str = "shared-dialog";
const DIALOG_CANCEL_SELECTOR: &str = "dialog-cancel";
const DIALOG_CONFIRM_SELECTOR: &str = "dialog-confirm";
const BOUND_TOLERANCE: f32 = 0.5;

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-app-settings-reset-win-{name}-{}-{id}",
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

#[derive(Clone, Default)]
struct FakeResetCall {
    commands: Arc<Mutex<Vec<String>>>,
}

impl FakeResetCall {
    fn commands(&self) -> Vec<String> {
        self.commands.lock().expect("commands lock").clone()
    }
}

impl SettingsResetCall for FakeResetCall {
    fn start_server_settings_reset(&self, command_id: String) {
        self.commands
            .lock()
            .expect("commands lock")
            .push(command_id);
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

fn open_window_in_dir(
    cx: &mut TestAppContext,
    dir: &Path,
    width: i32,
    height: i32,
    with_quit_observer: bool,
) -> (AnyWindowHandle, VisualTestContext, FakeResetCall) {
    let store = FileStateStore::new(dir);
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
        if with_quit_observer {
            install_quit_observer(app);
        }
    });
    cx.update(open_main_window);
    cx.run_until_parked();
    let window = cx.windows().last().copied().expect("opened window");
    let mut visual = VisualTestContext::from_window(window, cx);
    support::activate(&mut visual);
    let reset_call = FakeResetCall::default();
    let call_ref = Arc::new(reset_call.clone());
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.set_settings_reset_call(call_ref);
        view.apply_shell_event(support::connected_snapshot("env-local"), Duration::ZERO, cx);
        view.apply_catalog_data(CatalogData::default(), cx);
        view.welcome_start_without_agent(cx);
        view.poll_at(Duration::ZERO, cx);
        cx.notify();
    });
    support::draw(&mut visual);
    (window, visual, reset_call)
}

fn open_window(
    cx: &mut TestAppContext,
    name: &str,
    width: i32,
    height: i32,
) -> (TempDir, AnyWindowHandle, VisualTestContext, FakeResetCall) {
    let dir = TempDir::new(name);
    let (window, visual, reset_call) = open_window_in_dir(cx, dir.path(), width, height, true);
    (dir, window, visual, reset_call)
}

fn environment_parts_with_providers(
    problem: Option<&str>,
    provider_records: Value,
) -> Arc<EnvironmentParts> {
    let server_settings = match problem {
        Some(message) => json!({
            "display_name": "",
            "problem": {
                "kind": SETTINGS_FILE_REJECTED,
                "message": message,
            }
        }),
        None => json!({ "display_name": "" }),
    };
    Arc::new(EnvironmentParts {
        environment_profile: Arc::new(json!({ "display_name": "Local" })),
        server_settings: Arc::new(server_settings),
        keyboard_bindings: Arc::new(KeyboardBindings::default()),
        provider_records: Arc::new(provider_records),
        local_agent_settings: Arc::new(Vec::new()),
        startup_report: Arc::new(None),
    })
}

fn environment_parts(problem: Option<&str>) -> Arc<EnvironmentParts> {
    environment_parts_with_providers(problem, json!([]))
}

fn deliver_live_parts(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    parts: Arc<EnvironmentParts>,
) {
    let data = EnvironmentViewData::Live(parts);
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_environment_data(data, cx);
        view.poll_at(Duration::ZERO, cx);
    });
    support::draw(visual);
}

fn deliver_live_environment(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    problem: Option<&str>,
) {
    deliver_live_parts(visual, window, environment_parts(problem));
}

fn deliver_not_live_environment(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    problem: Option<&str>,
) {
    let data = EnvironmentViewData::NotLive(environment_parts(problem));
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_environment_data(data, cx);
        view.poll_at(Duration::ZERO, cx);
    });
    support::draw(visual);
}

fn click(visual: &mut VisualTestContext, selector: &'static str) {
    let bounds = visual.debug_bounds(selector).expect("control bounds");
    visual.simulate_click(bounds.center(), Modifiers::none());
    support::draw(visual);
}

fn conflict_error(reason: &str) -> ClientError {
    let mut details = Map::new();
    details.insert(PAYLOAD_FIELD_REASON.to_string(), Value::from(reason));
    ClientError::server(ErrorPayload::new(ErrorTag::Conflict, "conflict").with_details(details))
}

fn assert_inside_viewport(bounds: Bounds<Pixels>, width: f32, height: f32, label: &str) {
    assert!(
        bounds.size.width > px(0.0) && bounds.size.height > px(0.0),
        "{label} must have positive size: {bounds:?}"
    );
    assert!(
        bounds.origin.x >= px(-BOUND_TOLERANCE)
            && bounds.origin.y >= px(-BOUND_TOLERANCE)
            && bounds.right() <= px(width + BOUND_TOLERANCE)
            && bounds.bottom() <= px(height + BOUND_TOLERANCE),
        "{label} must fit inside {width}x{height}, got {bounds:?}"
    );
}

fn focused_element_id(visual: &mut VisualTestContext) -> Option<String> {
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

fn tab_until_element(visual: &mut VisualTestContext, target: &str) -> bool {
    for _ in 0..TAB_SEARCH_LIMIT {
        if focused_element_id(visual).as_deref() == Some(target) {
            return true;
        }
        support::press(visual, "tab");
        support::draw(visual);
    }
    focused_element_id(visual).as_deref() == Some(target)
}

#[gpui::test]
fn a45_b164_settings_notice_shows_once_skips_reconnect_removes_on_clear_and_reappears(
    cx: &mut TestAppContext,
) {
    let (_dir, window, mut visual, _call) = open_window(cx, "b164", NORMAL_WIDTH, NORMAL_HEIGHT);
    deliver_live_environment(&mut visual, window, Some(PROBLEM_TEXT));
    let (ids, kinds) = with_main_view(&mut visual, window, |view, _, cx| {
        (view.notice_ids(cx), view.notice_kinds(cx))
    });
    assert_eq!(ids, vec![SETTINGS_REJECTED_NOTICE_ID.to_string()]);
    assert_eq!(kinds, vec![NoticeKind::Warning]);
    assert!(visual.debug_bounds(NOTICE_ACTION_SELECTOR).is_some());

    deliver_not_live_environment(&mut visual, window, Some(PROBLEM_TEXT));
    deliver_live_environment(&mut visual, window, Some(PROBLEM_TEXT));
    let ids = with_main_view(&mut visual, window, |view, _, cx| view.notice_ids(cx));
    assert_eq!(ids, vec![SETTINGS_REJECTED_NOTICE_ID.to_string()]);

    click(&mut visual, NOTICE_CLOSE_SELECTOR);
    let ids = with_main_view(&mut visual, window, |view, _, cx| view.notice_ids(cx));
    assert!(ids.is_empty());

    deliver_not_live_environment(&mut visual, window, Some(PROBLEM_TEXT));
    deliver_live_environment(&mut visual, window, Some(PROBLEM_TEXT));
    let ids = with_main_view(&mut visual, window, |view, _, cx| view.notice_ids(cx));
    assert!(ids.is_empty());

    deliver_live_environment(&mut visual, window, None);
    deliver_live_environment(&mut visual, window, Some(SECOND_PROBLEM_TEXT));
    let ids = with_main_view(&mut visual, window, |view, _, cx| view.notice_ids(cx));
    assert_eq!(ids, vec![SETTINGS_REJECTED_NOTICE_ID.to_string()]);
    deliver_live_environment(&mut visual, window, None);
    let ids = with_main_view(&mut visual, window, |view, _, cx| view.notice_ids(cx));
    assert!(ids.is_empty());
}

fn assert_selector_inside(
    visual: &mut VisualTestContext,
    selector: &'static str,
    width: f32,
    height: f32,
) {
    let bounds = visual.debug_bounds(selector).expect("selector bounds");
    assert_inside_viewport(bounds, width, height, selector);
}

fn reply_reset(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    command_id: String,
    result: Result<(), ClientError>,
) {
    with_main_view(visual, window, |view, _, cx| {
        view.apply_settings_reset_reply(command_id, result, cx);
    });
    support::draw(visual);
}

fn assert_node_disabled(tree_json: &str, target: &str) {
    let root: Value = serde_json::from_str(tree_json).expect("valid a11y tree json");
    let nodes = root
        .get("nodes")
        .and_then(Value::as_object)
        .expect("a11y nodes map");
    let found = nodes.values().find(|node| {
        node.get("element_id")
            .and_then(Value::as_str)
            .map(support::normalize_element_id)
            == Some(target)
    });
    let node = found.unwrap_or_else(|| panic!("missing a11y node {target}"));
    assert_eq!(
        node.pointer("/aria/description").and_then(Value::as_str),
        Some("Disabled"),
        "expected {target} to be disabled: {node}"
    );
}

#[gpui::test]
fn a49_b185_b186_b187_providers_page_reset_dialog_cancel_busy_and_success(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, call) = open_window(cx, "a49", NORMAL_WIDTH, NORMAL_HEIGHT);
    deliver_live_environment(&mut visual, window, Some(PROBLEM_TEXT));
    click(&mut visual, NOTICE_CLOSE_SELECTOR);
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_settings(Some(SettingsPageId::Providers), window, cx);
    });
    support::draw(&mut visual);
    let providers_tree = support::a11y_tree(&mut visual);
    assert!(
        providers_tree.contains(PROBLEM_TEXT)
            && providers_tree.contains(RESET_CONTROL_ARIA_LABEL)
            && visual.debug_bounds(PROVIDERS_BANNER_SELECTOR).is_some()
            && visual.debug_bounds(PROVIDERS_RESET_SELECTOR).is_some()
    );

    click(&mut visual, PROVIDERS_RESET_SELECTOR);
    let dialog_tree = support::a11y_tree(&mut visual);
    assert!(dialog_tree.contains(RESET_DIALOG_TITLE) && dialog_tree.contains(RESET_DIALOG_TEXT));
    click(&mut visual, DIALOG_CANCEL_SELECTOR);
    assert!(call.commands().is_empty() && visual.debug_bounds(DIALOG_SELECTOR).is_none());

    click(&mut visual, PROVIDERS_RESET_SELECTOR);
    click(&mut visual, DIALOG_CONFIRM_SELECTOR);
    assert_eq!(call.commands().len(), 1);
    let busy_tree = support::a11y_tree(&mut visual);
    assert!(busy_tree.contains(RESET_DIALOG_BUSY_LABEL));
    assert_node_disabled(&busy_tree, DIALOG_CANCEL_SELECTOR);
    assert_node_disabled(&busy_tree, DIALOG_CONFIRM_SELECTOR);
    click(&mut visual, DIALOG_CANCEL_SELECTOR);
    assert!(visual.debug_bounds(DIALOG_SELECTOR).is_some());
    click(&mut visual, DIALOG_CONFIRM_SELECTOR);
    support::press(&mut visual, "escape");
    support::draw(&mut visual);
    assert_eq!(call.commands().len(), 1);
    assert!(visual.debug_bounds(DIALOG_SELECTOR).is_some());

    reply_reset(&mut visual, window, call.commands()[0].clone(), Ok(()));
    assert!(visual.debug_bounds(DIALOG_SELECTOR).is_none());
    assert!(visual.debug_bounds(PROVIDERS_BANNER_SELECTOR).is_none());
    let (ids, texts) = with_main_view(&mut visual, window, |view, _, cx| {
        (view.notice_ids(cx), view.notice_texts(cx))
    });
    assert!(ids.contains(&SETTINGS_RESET_SUCCESS_NOTICE_ID.to_string()));
    assert!(texts.iter().any(|text| text == RESET_SUCCESS_NOTICE));
}

#[gpui::test]
fn a51_b184_b187_e25_e26_external_clear_conflict_and_failure_keep_notice_and_dialog(
    cx: &mut TestAppContext,
) {
    let (_dir, window, mut visual, call) = open_window(cx, "a51", NORMAL_WIDTH, NORMAL_HEIGHT);
    deliver_live_environment(&mut visual, window, Some(PROBLEM_TEXT));
    click(&mut visual, NOTICE_ACTION_SELECTOR);
    deliver_live_environment(&mut visual, window, None);
    assert!(visual.debug_bounds(DIALOG_SELECTOR).is_none());
    assert!(with_main_view(&mut visual, window, |v, _, cx| v.notice_ids(cx)).is_empty());

    deliver_live_environment(&mut visual, window, Some(PROBLEM_TEXT));
    click(&mut visual, NOTICE_ACTION_SELECTOR);
    click(&mut visual, DIALOG_CONFIRM_SELECTOR);
    let e25_id = call.commands().last().cloned().expect("e25 id");
    reply_reset(
        &mut visual,
        window,
        e25_id,
        Err(conflict_error(SETTINGS_FILE_NOT_REJECTED)),
    );
    assert!(visual.debug_bounds(DIALOG_SELECTOR).is_none());
    let (ids, texts) = with_main_view(&mut visual, window, |v, _, cx| {
        (v.notice_ids(cx), v.notice_texts(cx))
    });
    assert!(ids.contains(&SETTINGS_RESET_ALREADY_CLEAR_NOTICE_ID.to_string()));
    assert!(texts.iter().any(|text| text == RESET_ALREADY_CLEAR_NOTICE));

    deliver_live_environment(&mut visual, window, None);
    deliver_live_environment(&mut visual, window, Some(PROBLEM_TEXT));
    click(&mut visual, NOTICE_ACTION_SELECTOR);
    click(&mut visual, DIALOG_CONFIRM_SELECTOR);
    let e26_id = call.commands().last().cloned().expect("e26 id");
    let commit_err = ClientError::server(ErrorPayload::new(ErrorTag::InternalError, "disk busy"));
    reply_reset(&mut visual, window, e26_id, Err(commit_err));
    assert!(visual.debug_bounds(DIALOG_SELECTOR).is_some());
    let ids = with_main_view(&mut visual, window, |v, _, cx| v.notice_ids(cx));
    assert!(ids.contains(&SETTINGS_REJECTED_NOTICE_ID.to_string()));
    assert!(ids.contains(&SETTINGS_RESET_FAILED_NOTICE_ID.to_string()));

    with_main_view(&mut visual, window, |v, _, cx| {
        v.remove_notice(SETTINGS_RESET_FAILED_NOTICE_ID, cx);
    });
    support::draw(&mut visual);
    click(&mut visual, DIALOG_CONFIRM_SELECTOR);
    let drop_id = call.commands().last().cloned().expect("drop id");
    let lost = ClientError::transport(FailureReason::ConnectionBreak, "connection lost");
    let expected_lost = reset_failed_notice(&lost);
    reply_reset(&mut visual, window, drop_id, Err(lost));
    assert_eq!(
        with_main_view(&mut visual, window, |v, _, _| v
            .settings_reset_dialog_state()),
        ResetDialogState::Open
    );
    let (lost_ids, lost_texts) = with_main_view(&mut visual, window, |v, _, cx| {
        (v.notice_ids(cx), v.notice_texts(cx))
    });
    assert!(lost_ids.contains(&SETTINGS_RESET_FAILED_NOTICE_ID.to_string()));
    assert!(lost_texts.iter().any(|text| text == &expected_lost));
    deliver_not_live_environment(&mut visual, window, Some(PROBLEM_TEXT));
    deliver_live_environment(&mut visual, window, None);
    assert!(visual.debug_bounds(DIALOG_SELECTOR).is_none());
}

#[gpui::test]
fn a70_b185_b212_disconnected_providers_page_shows_only_connection_note(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, _call) = open_window(cx, "b212", NORMAL_WIDTH, NORMAL_HEIGHT);
    deliver_live_environment(&mut visual, window, Some(PROBLEM_TEXT));
    let reconnecting = LocalConnectionView::initial().apply_update(ConnectionUpdate {
        state: ConnectionState::Reconnecting,
        failure: None,
        retry_delay: Some(Duration::from_secs(2)),
        identity: Some("env-local".to_string()),
        address_generation: 0,
    });
    with_main_view(&mut visual, window, |view, window, cx| {
        view.apply_shell_event(
            ShellEvent::Snapshot(ShellSnapshot {
                view: reconnecting,
                server_ready: true,
                readiness_seen: true,
            }),
            Duration::ZERO,
            cx,
        );
        view.open_settings(Some(SettingsPageId::Providers), window, cx);
        view.poll_at(Duration::ZERO, cx);
    });
    support::draw(&mut visual);
    assert!(visual.debug_bounds(PROVIDERS_BANNER_SELECTOR).is_none());
    assert!(visual.debug_bounds(PROVIDERS_RESET_SELECTOR).is_none());
}

#[gpui::test]
fn b164_b185_b186_narrow_short_window_keeps_notice_and_dialog_controls_visible_and_tab_reachable(
    cx: &mut TestAppContext,
) {
    let (_dir, window, mut visual, _call) = open_window(cx, "narrow", NARROW_WIDTH, SHORT_HEIGHT);
    let overflow_text = [PROBLEM_TEXT; 12].join(" ");
    deliver_live_environment(&mut visual, window, Some(&overflow_text));
    let (width, height) = (NARROW_WIDTH as f32, SHORT_HEIGHT as f32);
    for selector in [
        NOTICE_ITEM_SELECTOR,
        NOTICE_ACTION_SELECTOR,
        NOTICE_CLOSE_SELECTOR,
    ] {
        assert_selector_inside(&mut visual, selector, width, height);
    }
    assert!(tab_until_element(
        &mut visual,
        "notice-action-settings-file-rejected"
    ));
    assert!(tab_until_element(
        &mut visual,
        "notice-close-settings-file-rejected"
    ));

    click(&mut visual, NOTICE_ACTION_SELECTOR);
    for selector in [
        DIALOG_SELECTOR,
        DIALOG_CANCEL_SELECTOR,
        DIALOG_CONFIRM_SELECTOR,
    ] {
        assert_selector_inside(&mut visual, selector, width, height);
    }
    assert!(tab_until_element(&mut visual, DIALOG_CANCEL_SELECTOR));
    assert!(tab_until_element(&mut visual, DIALOG_CONFIRM_SELECTOR));
}

#[gpui::test]
fn b186_overflow_dialog_body_keeps_cancel_and_confirm_inside_tiny_window(cx: &mut TestAppContext) {
    let parts = support::open_parts(cx);
    let (dialog, visual) = cx.add_window_view(|_window, cx| DialogView::new(cx, parts));
    visual.update(|window, _| {
        window.resize(gpui::size(px(TINY_DIALOG_WIDTH), px(TINY_DIALOG_HEIGHT)));
    });
    support::activate(visual);
    let long_body = [RESET_DIALOG_TEXT; 14].join(" ");
    let model = Dialog::new(RESET_DIALOG_TITLE, long_body, RESET_CONTROL_LABEL);
    dialog.update_in(visual, |view, window, cx| view.open(model, window, cx));
    support::draw(visual);
    for selector in [
        DIALOG_SELECTOR,
        DIALOG_CANCEL_SELECTOR,
        DIALOG_CONFIRM_SELECTOR,
    ] {
        assert_selector_inside(visual, selector, TINY_DIALOG_WIDTH, TINY_DIALOG_HEIGHT);
    }
    assert!(tab_until_element(visual, DIALOG_CANCEL_SELECTOR));
    assert!(tab_until_element(visual, DIALOG_CONFIRM_SELECTOR));
}

#[gpui::test]
fn b72_b187_e26_id_failure_attaches_copy_reason_and_second_confirm_sends_command(
    cx: &mut TestAppContext,
) {
    let (_dir, window, mut visual, call) = open_window(cx, "id-retry", NORMAL_WIDTH, NORMAL_HEIGHT);
    let mut attempts = 0usize;
    with_main_view(&mut visual, window, |view, _, _| {
        view.set_settings_reset_id_source(move || {
            attempts += 1;
            if attempts == 1 {
                Err(IdError::RandomSourceFailed)
            } else {
                Ok(format!("retry{attempts}"))
            }
        });
    });
    deliver_live_environment(&mut visual, window, Some(PROBLEM_TEXT));
    click(&mut visual, NOTICE_ACTION_SELECTOR);
    click(&mut visual, DIALOG_CONFIRM_SELECTOR);
    assert!(call.commands().is_empty());
    assert!(visual.debug_bounds(DIALOG_SELECTOR).is_some());
    let ids = with_main_view(&mut visual, window, |v, _, cx| v.notice_ids(cx));
    assert!(ids.contains(&SETTINGS_RESET_ID_FAILED_NOTICE_ID.to_string()));
    assert!(visual.debug_bounds(NOTICE_REASON_COPY_SELECTOR).is_some());

    click(&mut visual, DIALOG_CONFIRM_SELECTOR);
    assert_eq!(call.commands().len(), 1);
    let fail_id = call.commands()[0].clone();
    let server_err = ClientError::server(ErrorPayload::new(ErrorTag::InternalError, "raw-secret"));
    reply_reset(&mut visual, window, fail_id, Err(server_err));
    assert!(visual.debug_bounds(DIALOG_SELECTOR).is_some());
    let ids = with_main_view(&mut visual, window, |v, _, cx| v.notice_ids(cx));
    assert!(ids.contains(&SETTINGS_RESET_FAILED_NOTICE_ID.to_string()));
    assert!(visual.debug_bounds(NOTICE_REASON_COPY_SELECTOR).is_some());
}

fn assert_unrelated_update_keeps_reset_cleared(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    call: &FakeResetCall,
    reply: Result<(), ClientError>,
    provider_tag: &str,
) {
    deliver_live_environment(visual, window, Some(PROBLEM_TEXT));
    click(visual, PROVIDERS_RESET_SELECTOR);
    click(visual, DIALOG_CONFIRM_SELECTOR);
    let cmd_id = call.commands().last().cloned().expect("reset command id");
    reply_reset(visual, window, cmd_id, reply);
    assert!(visual.debug_bounds(PROVIDERS_BANNER_SELECTOR).is_none());

    let stale_with_other_part =
        environment_parts_with_providers(Some(PROBLEM_TEXT), json!([{ "id": provider_tag }]));
    deliver_live_parts(visual, window, stale_with_other_part);
    let ids = with_main_view(visual, window, |v, _, cx| v.notice_ids(cx));
    assert!(!ids.contains(&SETTINGS_REJECTED_NOTICE_ID.to_string()));
    assert!(visual.debug_bounds(PROVIDERS_BANNER_SELECTOR).is_none());
    deliver_live_environment(visual, window, None);
    assert!(visual.debug_bounds(PROVIDERS_BANNER_SELECTOR).is_none());
}

#[gpui::test]
fn b164_b184_b187_e25_unrelated_environment_update_before_clear_does_not_retrigger_notice(
    cx: &mut TestAppContext,
) {
    let (_dir, window, mut visual, call) =
        open_window(cx, "stale-part", NORMAL_WIDTH, NORMAL_HEIGHT);
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_settings(Some(SettingsPageId::Providers), window, cx);
    });
    support::draw(&mut visual);
    assert_unrelated_update_keeps_reset_cleared(&mut visual, window, &call, Ok(()), "p1");
    let e25 = Err(conflict_error(SETTINGS_FILE_NOT_REJECTED));
    assert_unrelated_update_keeps_reset_cleared(&mut visual, window, &call, e25, "p2");
    deliver_live_environment(&mut visual, window, Some(SECOND_PROBLEM_TEXT));
    assert!(visual.debug_bounds(PROVIDERS_BANNER_SELECTOR).is_some());
}

fn activate_with_key(visual: &mut VisualTestContext, target: &str, key: &'static str) {
    assert!(tab_until_element(visual, target));
    support::press(visual, key);
    support::draw(visual);
}

#[gpui::test]
fn b60_enter_and_space_activate_notice_providers_and_dialog_controls(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, call) = open_window(cx, "keys", NORMAL_WIDTH, NORMAL_HEIGHT);
    deliver_live_environment(&mut visual, window, Some(PROBLEM_TEXT));

    activate_with_key(&mut visual, NOTICE_ACTION_ELEMENT_ID, "enter");
    assert!(visual.debug_bounds(DIALOG_SELECTOR).is_some());
    activate_with_key(&mut visual, DIALOG_CANCEL_SELECTOR, "space");
    assert!(visual.debug_bounds(DIALOG_SELECTOR).is_none() && call.commands().is_empty());

    activate_with_key(&mut visual, NOTICE_ACTION_ELEMENT_ID, "space");
    assert!(visual.debug_bounds(DIALOG_SELECTOR).is_some());
    activate_with_key(&mut visual, DIALOG_CANCEL_SELECTOR, "enter");
    assert!(visual.debug_bounds(DIALOG_SELECTOR).is_none() && call.commands().is_empty());

    click(&mut visual, NOTICE_CLOSE_SELECTOR);
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_settings(Some(SettingsPageId::Providers), window, cx);
    });
    support::draw(&mut visual);

    activate_with_key(&mut visual, PROVIDERS_RESET_SELECTOR, "space");
    assert!(visual.debug_bounds(DIALOG_SELECTOR).is_some());
    activate_with_key(&mut visual, DIALOG_CONFIRM_SELECTOR, "enter");
    assert_eq!(call.commands().len(), 1);
    reply_reset(&mut visual, window, call.commands()[0].clone(), Ok(()));
    assert!(visual.debug_bounds(DIALOG_SELECTOR).is_none());

    deliver_live_environment(&mut visual, window, None);
    deliver_live_environment(&mut visual, window, Some(SECOND_PROBLEM_TEXT));
    activate_with_key(&mut visual, PROVIDERS_RESET_SELECTOR, "enter");
    assert!(visual.debug_bounds(DIALOG_SELECTOR).is_some());
    activate_with_key(&mut visual, DIALOG_CONFIRM_SELECTOR, "space");
    assert_eq!(call.commands().len(), 2);
}

fn binding_problem_parts(messages: &[&str]) -> Arc<EnvironmentParts> {
    let problems = messages
        .iter()
        .enumerate()
        .map(|(index, message)| KeyboardBindingProblem {
            kind: "unreadable-rule".to_string(),
            place: index + 1,
            message: (*message).to_string(),
        })
        .collect();
    Arc::new(EnvironmentParts {
        environment_profile: Arc::new(json!({ "display_name": "Local" })),
        server_settings: Arc::new(json!({ "display_name": "" })),
        keyboard_bindings: Arc::new(KeyboardBindings {
            effective: Vec::new(),
            problems,
        }),
        provider_records: Arc::new(json!([])),
        local_agent_settings: Arc::new(Vec::new()),
        startup_report: Arc::new(None),
    })
}

#[gpui::test]
fn a43_b159_binding_problem_notice_shows_first_message_once_and_skips_reconnect(
    cx: &mut TestAppContext,
) {
    let (_dir, window, mut visual, _call) = open_window(cx, "a43", NORMAL_WIDTH, NORMAL_HEIGHT);
    let first = "Rule 1 for new_thread has an unreadable chord.";
    let second = "Rule 2 for stop_work has an unreadable condition.";
    let parts = binding_problem_parts(&[first, second]);

    deliver_live_parts(&mut visual, window, Arc::clone(&parts));
    let (ids, texts, kinds) = with_main_view(&mut visual, window, |v, _, cx| {
        (v.notice_ids(cx), v.notice_texts(cx), v.notice_kinds(cx))
    });
    assert_eq!(ids, vec![KEYBOARD_BINDING_PROBLEM_NOTICE_ID.to_string()]);
    assert_eq!(texts, vec![first.to_string()]);
    assert_eq!(kinds, vec![NoticeKind::Warning]);

    click(&mut visual, NOTICE_CLOSE_SELECTOR);
    assert!(with_main_view(&mut visual, window, |v, _, cx| v.notice_ids(cx)).is_empty());

    let not_live = EnvironmentViewData::NotLive(Arc::clone(&parts));
    with_main_view(&mut visual, window, |v, _, cx| {
        v.apply_environment_data(not_live, cx);
    });
    deliver_live_parts(&mut visual, window, parts);
    assert!(with_main_view(&mut visual, window, |v, _, cx| v.notice_ids(cx)).is_empty());

    deliver_live_parts(&mut visual, window, binding_problem_parts(&[second]));
    let texts = with_main_view(&mut visual, window, |v, _, cx| v.notice_texts(cx));
    assert_eq!(texts, vec![second.to_string()]);
}

#[gpui::test]
fn a45_b164_rejected_settings_notice_reappears_on_second_app_start(cx: &mut TestAppContext) {
    let dir = TempDir::new("two-starts");
    let (window1, mut visual1, _call1) =
        open_window_in_dir(cx, dir.path(), NORMAL_WIDTH, NORMAL_HEIGHT, false);
    deliver_live_environment(&mut visual1, window1, Some(PROBLEM_TEXT));
    let (ids1, texts1, kinds1) = with_main_view(&mut visual1, window1, |v, _, cx| {
        (v.notice_ids(cx), v.notice_texts(cx), v.notice_kinds(cx))
    });
    assert_eq!(ids1, vec![SETTINGS_REJECTED_NOTICE_ID.to_string()]);
    assert_eq!(texts1, vec![PROBLEM_TEXT.to_string()]);
    assert_eq!(kinds1, vec![NoticeKind::Warning]);

    click(&mut visual1, NOTICE_CLOSE_SELECTOR);
    assert!(with_main_view(&mut visual1, window1, |v, _, cx| v.notice_ids(cx)).is_empty());
    visual1.update(|window, _| window.remove_window());
    cx.run_until_parked();

    let (window2, mut visual2, _call2) =
        open_window_in_dir(cx, dir.path(), NORMAL_WIDTH, NORMAL_HEIGHT, false);
    deliver_live_environment(&mut visual2, window2, Some(PROBLEM_TEXT));
    let (ids2, texts2, kinds2) = with_main_view(&mut visual2, window2, |v, _, cx| {
        (v.notice_ids(cx), v.notice_texts(cx), v.notice_kinds(cx))
    });
    assert_eq!(ids2, vec![SETTINGS_REJECTED_NOTICE_ID.to_string()]);
    assert_eq!(texts2, vec![PROBLEM_TEXT.to_string()]);
    assert_eq!(kinds2, vec![NoticeKind::Warning]);
}
