mod support;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::{AnyWindowHandle, Modifiers, TestAppContext, VisualTestContext, point, px, size};
use raktar_app::chooser_texts;
use raktar_app::composer_texts;
use raktar_app::environment_data::EnvironmentViewData;
use raktar_app::environment_parts::{EnvironmentParts, LocalAgentSettings};
use raktar_app::local_state::Draft;
use raktar_app::permission_mode_view::SetPermissionModeCall;
use raktar_app::route_view::Route;
use raktar_app::shell_runner::ShellEvent;
use raktar_app::storage::{FileStateStore, LocalStateStore};
use raktar_client::{
    ClientError, PermissionMode, SetThreadPermissionModeInput, SetThreadPermissionModeReply,
};
use serde_json::{Value, json};
use support::composer::*;

const DRAFT_ID: &str = "draft-1";
const LOCAL_MODES: [&str; 3] = ["ask_first", "accept_edits", "unrestricted"];

fn draft(provider: Option<&str>, model: Option<&str>, mode: Option<&str>, text: &str) -> Draft {
    Draft {
        draft_id: DRAFT_ID.to_string(),
        environment_id: ENVIRONMENT_ID.to_string(),
        project_id: PROJECT_ID.to_string(),
        created_at_ms: 1,
        text: text.to_string(),
        configured_provider: provider.map(str::to_string),
        model: model.map(str::to_string),
        permission_mode: mode.map(str::to_string),
        promotion_target: None,
        first_message_id: None,
        promotion_started_this_run: false,
    }
}

fn save_drafts(dir: &TempDir, drafts: &[Draft]) {
    let map: BTreeMap<String, Draft> = drafts
        .iter()
        .map(|draft| (draft.draft_id.clone(), draft.clone()))
        .collect();
    FileStateStore::new(dir.path())
        .save_drafts(&map)
        .expect("save drafts");
}

fn local_environment_with_models(
    status: &str,
    message: Option<&str>,
    enabled: bool,
    models: &[(&str, &str, bool)],
) -> EnvironmentViewData {
    let models: Vec<Value> = models
        .iter()
        .map(|(id, name, default)| json!({"id": id, "name": name, "default_flag": default}))
        .collect();
    let record = json!({
        "provider_id": "local",
        "status": status,
        "found": status == "ready",
        "version": null,
        "sign_in_status": "unknown",
        "message": message,
        "checked_at": "2027-01-01T00:00:00Z",
        "models": models,
        "permission_modes": LOCAL_MODES
    });
    let settings = LocalAgentSettings {
        provider_id: "local".to_string(),
        enabled,
        display_name: Some("Local agent".to_string()),
        executable: String::new(),
        arguments: Vec::new(),
        environment_variables: Vec::new(),
    };
    let parts = EnvironmentParts {
        environment_profile: Arc::new(json!({})),
        server_settings: Arc::new(json!({})),
        keyboard_bindings: Arc::new(Default::default()),
        provider_records: Arc::new(Value::Array(vec![record])),
        local_agent_settings: Arc::new(vec![settings]),
        startup_report: Arc::new(None),
    };
    EnvironmentViewData::Live(Arc::new(parts))
}

fn local_environment(status: &str, message: Option<&str>, enabled: bool) -> EnvironmentViewData {
    local_environment_with_models(
        status,
        message,
        enabled,
        &[("m1", "First", false), ("m2", "Second", false)],
    )
}

fn send_event(visual: &mut VisualTestContext, window: AnyWindowHandle, event: ShellEvent) {
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_shell_event(event, Duration::ZERO, cx);
        cx.notify();
    });
    support::draw(visual);
}

fn setup_draft(
    cx: &mut TestAppContext,
    name: &str,
    seeded: Draft,
    environment: Option<EnvironmentViewData>,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let (dir, window, mut visual) = open_window(cx, name, move |dir| {
        save_drafts(dir, &[seeded]);
    });
    send_event(&mut visual, window, connected_snapshot());
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_catalog_data(live_catalog(&[]), cx);
    });
    if let Some(environment) = environment {
        send_event(&mut visual, window, ShellEvent::Environment(environment));
    }
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_route(
            Route::Draft {
                draft_id: DRAFT_ID.to_string(),
            },
            window,
            cx,
        );
    });
    support::draw(&mut visual);
    support::activate(&mut visual);
    support::draw(&mut visual);
    (dir, window, visual)
}

fn click(visual: &mut VisualTestContext, selector: &'static str) {
    let bounds = visual.debug_bounds(selector).expect(selector);
    visual.simulate_click(bounds.center(), Modifiers::none());
    support::draw(visual);
    support::draw(visual);
}

fn open_mode_list(visual: &mut VisualTestContext) {
    if visual
        .debug_bounds(chooser_texts::MODE_CONTROL_ID)
        .is_some()
    {
        click(visual, chooser_texts::MODE_CONTROL_ID);
    } else {
        click(visual, chooser_texts::CHOOSER_CONTROL_ID);
        click(visual, chooser_texts::CHOOSER_MODE_CONTROL_ID);
    }
}

#[gpui::test]
fn draft_chooser_modes_last_choice_and_narrow_row(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = setup_draft(
        cx,
        "draft-chooser",
        draft(None, None, None, "hello"),
        Some(local_environment("ready", None, true)),
    );
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("Local agent"));
    click(&mut visual, chooser_texts::CHOOSER_CONTROL_ID);
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("Ready"), "{tree}");
    assert!(tree.contains("First") && tree.contains("Second"));
    assert!(visual.debug_bounds("chooser-model-selected").is_some());
    click(&mut visual, "chooser-model-1");
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("Local agent: Second"));
    assert!(composer_focused(&mut visual, window));
    click(&mut visual, chooser_texts::MODE_CONTROL_ID);
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("Ask first") && tree.contains("Accept edits"));
    click(&mut visual, "permission-mode-row-0");
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("Ask first"));
    assert!(composer_focused(&mut visual, window));
    let saved = wait_for(|| {
        settle_poll(&mut visual, window);
        let state = FileStateStore::new(dir.path()).load_state();
        let draft = state.drafts.get(DRAFT_ID);
        let choice = state.last_model_choice.as_ref();
        draft.is_some_and(|draft| {
            draft.configured_provider.as_deref() == Some("local")
                && draft.model.as_deref() == Some("m2")
                && draft.permission_mode.as_deref() == Some("ask_first")
        }) && choice.is_some_and(|choice| {
            choice.provider_id == "local" && choice.model.as_deref() == Some("m2")
        })
    });
    assert!(saved, "the choice reaches the draft and the last choice");
    visual.simulate_resize(size(px(400.0), px(600.0)));
    support::draw(&mut visual);
    let send = visual.debug_bounds("composer-send").expect("send control");
    assert!(send.right().as_f32() <= 400.0 + 0.5);
    assert!(send.left().as_f32() >= 0.0);
}

#[gpui::test]
fn w1_open_list_updates_when_marked_model_leaves(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = setup_draft(
        cx,
        "list-marked-leaves",
        draft(None, None, None, "hello"),
        Some(local_environment("ready", None, true)),
    );
    click(&mut visual, chooser_texts::CHOOSER_CONTROL_ID);
    support::press(&mut visual, "down");
    send_event(
        &mut visual,
        window,
        ShellEvent::Environment(local_environment_with_models(
            "ready",
            None,
            true,
            &[("m1", "First", false)],
        )),
    );
    let tree = support::a11y_tree(&mut visual);
    assert!(!tree.contains("Second"));
    assert!(tree.contains("First"));
    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("Local agent: First"));
}

#[gpui::test]
fn w9_list_starts_at_control_left_and_stays_above_the_field(cx: &mut TestAppContext) {
    let (_dir, _window, mut visual) = setup_draft(
        cx,
        "list-anchor-and-field",
        draft(None, None, None, "hello"),
        Some(local_environment("ready", None, true)),
    );
    click(&mut visual, chooser_texts::CHOOSER_CONTROL_ID);
    let control = visual
        .debug_bounds(chooser_texts::CHOOSER_CONTROL_ID)
        .expect("chooser control");
    let list = visual
        .debug_bounds(chooser_texts::CHOOSER_LIST_ID)
        .expect("model list");
    let field = visual.debug_bounds("text-field").expect("text field");
    assert!((list.left().as_f32() - control.left().as_f32()).abs() < 0.5);
    assert!(list.bottom().as_f32() <= field.top().as_f32() + 0.5);
    support::press(&mut visual, "escape");
    support::draw(&mut visual);
    click(&mut visual, chooser_texts::MODE_CONTROL_ID);
    let control = visual
        .debug_bounds(chooser_texts::MODE_CONTROL_ID)
        .expect("mode control");
    let list = visual
        .debug_bounds(chooser_texts::MODE_LIST_ID)
        .expect("mode list");
    let field = visual.debug_bounds("text-field").expect("text field");
    assert!((list.left().as_f32() - control.left().as_f32()).abs() < 0.5);
    assert!(list.bottom().as_f32() <= field.top().as_f32() + 0.5);
}

#[gpui::test]
fn w10_send_right_edge_matches_the_text_field(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = setup_draft(
        cx,
        "row-right-edge",
        draft(None, None, None, "hello"),
        Some(local_environment("ready", None, true)),
    );
    let send = visual.debug_bounds("composer-send").expect("send control");
    let field = visual.debug_bounds("text-field").expect("text field");
    assert!((send.right().as_f32() - field.right().as_f32()).abs() < 0.5);
    send_event(
        &mut visual,
        window,
        ShellEvent::Environment(local_environment("ready", None, false)),
    );
    let send = visual
        .debug_bounds("composer-send")
        .expect("disabled send control");
    let field = visual.debug_bounds("text-field").expect("text field");
    assert!((send.right().as_f32() - field.right().as_f32()).abs() < 0.5);
    let (_thread_dir, thread_window, mut thread_visual) =
        open_window(cx, "thread-right-edge", |_| {});
    setup_thread(
        &mut thread_visual,
        thread_window,
        json!({"runs": [], "items": []}),
    );
    send_event(
        &mut thread_visual,
        thread_window,
        ShellEvent::Environment(local_environment("ready", None, true)),
    );
    let send = thread_visual
        .debug_bounds("composer-send")
        .expect("thread send control");
    let field = thread_visual
        .debug_bounds("text-field")
        .expect("thread text field");
    assert!((send.right().as_f32() - field.right().as_f32()).abs() < 0.5);
}

#[gpui::test]
fn w1_open_list_updates_when_another_model_leaves(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = setup_draft(
        cx,
        "list-other-leaves",
        draft(None, None, None, "hello"),
        Some(local_environment("ready", None, true)),
    );
    click(&mut visual, chooser_texts::CHOOSER_CONTROL_ID);
    support::press(&mut visual, "down");
    send_event(
        &mut visual,
        window,
        ShellEvent::Environment(local_environment_with_models(
            "ready",
            None,
            true,
            &[("m2", "Second", false)],
        )),
    );
    let tree = support::a11y_tree(&mut visual);
    assert!(!tree.contains("First"));
    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("Local agent: Second"));
}

#[gpui::test]
fn w1_open_list_closes_when_the_route_changes(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = setup_draft(
        cx,
        "list-route-change",
        draft(None, None, None, "hello"),
        Some(local_environment("ready", None, true)),
    );
    click(&mut visual, chooser_texts::CHOOSER_CONTROL_ID);
    assert!(
        visual
            .debug_bounds(chooser_texts::CHOOSER_LIST_ID)
            .is_some()
    );
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_route(Route::Home, window, cx);
    });
    support::draw(&mut visual);
    support::draw(&mut visual);
    assert!(
        visual
            .debug_bounds(chooser_texts::CHOOSER_LIST_ID)
            .is_none()
    );
    assert!(composer_focused(&mut visual, window));
    visual.simulate_input("x");
    support::draw(&mut visual);
    assert_eq!(composer_text(&mut visual, window).as_deref(), Some("x"));
}

#[gpui::test]
fn z1_thread_without_data_disables_send_and_data_does_not_send_itself(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "thread-loading-mode", |_| {});
    send_event(&mut visual, window, connected_snapshot());
    let mut catalog = live_catalog(&[THREAD_ID]);
    Arc::make_mut(&mut catalog.threads)[0].provider = "local".to_string();
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_catalog_data(catalog, cx);
    });
    send_event(
        &mut visual,
        window,
        ShellEvent::Environment(local_environment("ready", None, true)),
    );
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_route(thread_route(THREAD_ID), window, cx);
    });
    support::draw(&mut visual);
    support::activate(&mut visual);
    support::draw(&mut visual);
    let tree = support::a11y_tree(&mut visual);
    assert!(!tree.contains("Unrestricted"), "{tree}");
    assert!(!tree.contains("Ask first"), "{tree}");
    assert!(tree.contains("Permission mode"), "{tree}");
    let send_call = Arc::new(RecordingSendCall::new(std::env::temp_dir().as_path()));
    with_main_view(&mut visual, window, |view, _window, _cx| {
        view.set_send_call(send_call.clone());
    });
    set_composer_text(&mut visual, window, "waits");
    click(&mut visual, "text-field");
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(composer_texts::SEND_DISABLED_THREAD_LOADING));
    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    assert!(send_call.requests().is_empty());
    assert_eq!(composer_text(&mut visual, window).as_deref(), Some("waits"));
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_thread_data(
            Some(thread_data(THREAD_ID, thread_projection("ask_first"))),
            cx,
        );
    });
    support::draw(&mut visual);
    assert!(send_call.requests().is_empty());
    assert_eq!(composer_text(&mut visual, window).as_deref(), Some("waits"));
    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    let requests = wait_send_calls(&mut visual, window, &send_call, 1);
    assert_eq!(requests[0].1.text, "waits");
    assert_eq!(composer_text(&mut visual, window).as_deref(), Some(""));
    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    assert_eq!(send_call.requests().len(), 1);
}

#[gpui::test]
fn loading_hides_agent_name_and_lists_return_focus(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) =
        setup_draft(cx, "draft-loading", draft(None, None, None, "hello"), None);
    let tree = support::a11y_tree(&mut visual);
    assert!(!tree.contains("Local agent"));
    assert!(
        visual
            .debug_bounds(chooser_texts::CHOOSER_CONTROL_ID)
            .is_some()
    );
    send_event(
        &mut visual,
        window,
        ShellEvent::Environment(local_environment("ready", None, true)),
    );
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("Local agent"));
    click(&mut visual, chooser_texts::CHOOSER_CONTROL_ID);
    assert!(
        visual
            .debug_bounds(chooser_texts::CHOOSER_LIST_ID)
            .is_some()
    );
    support::press(&mut visual, "escape");
    support::draw(&mut visual);
    assert!(
        visual
            .debug_bounds(chooser_texts::CHOOSER_LIST_ID)
            .is_none()
    );
    assert!(composer_focused(&mut visual, window));
    click(&mut visual, chooser_texts::CHOOSER_CONTROL_ID);
    visual.simulate_click(point(px(12.0), px(300.0)), Modifiers::none());
    support::draw(&mut visual);
    assert!(
        visual
            .debug_bounds(chooser_texts::CHOOSER_LIST_ID)
            .is_none()
    );
    assert!(composer_focused(&mut visual, window));
    click(&mut visual, chooser_texts::MODE_CONTROL_ID);
    click(&mut visual, "permission-mode-row-1");
    assert!(visual.debug_bounds(chooser_texts::MODE_LIST_ID).is_none());
    assert!(composer_focused(&mut visual, window));
}

#[gpui::test]
fn unsupported_draft_mode_shows_ask_first(cx: &mut TestAppContext) {
    let (_dir, _window, mut visual) = setup_draft(
        cx,
        "draft-mode",
        draft(None, None, Some("routine_actions"), "hello"),
        Some(local_environment("ready", None, true)),
    );
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("Permission mode: Ask first"));
    assert!(!tree.contains("Routine actions"));
    click(&mut visual, chooser_texts::MODE_CONTROL_ID);
    let tree = support::a11y_tree(&mut visual);
    assert!(!tree.contains("Routine actions"));
    assert!(tree.contains("Ask first"));
}

#[gpui::test]
fn agent_notice_settings_close_and_provider_control(cx: &mut TestAppContext) {
    let (_dir, _window, mut visual) = setup_draft(
        cx,
        "draft-notice",
        draft(None, None, None, "hello"),
        Some(local_environment("error", Some("wrong path"), true)),
    );
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("wrong path"));
    assert!(tree.contains(composer_texts::SEND_DISABLED_PROVIDER));
    assert!(visual.debug_bounds("agent-notice").is_some());
    assert!(
        visual
            .debug_bounds(chooser_texts::CHOOSER_SETTINGS_ID)
            .is_some()
    );
    click(&mut visual, "agent-notice-settings");
    assert!(visual.debug_bounds("settings-page-providers").is_some());
}

#[gpui::test]
fn agent_notice_closes_and_returns_on_change(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = setup_draft(
        cx,
        "draft-notice-close",
        draft(Some("local"), Some("m1"), None, "hello"),
        Some(local_environment("warning", Some("bad path"), true)),
    );
    click(&mut visual, "agent-notice-close");
    assert!(visual.debug_bounds("agent-notice").is_none());
    send_event(
        &mut visual,
        window,
        ShellEvent::Environment(local_environment("error", Some("new path"), true)),
    );
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("new path"));
    send_event(
        &mut visual,
        window,
        ShellEvent::Environment(local_environment("disabled", None, false)),
    );
    assert!(visual.debug_bounds("agent-notice").is_none());
}

struct RecordingModeCall {
    calls: Mutex<Vec<(String, SetThreadPermissionModeInput)>>,
}

impl RecordingModeCall {
    fn new() -> Self {
        Self {
            calls: Mutex::new(Vec::new()),
        }
    }

    fn calls(&self) -> Vec<(String, SetThreadPermissionModeInput)> {
        self.calls.lock().expect("calls").clone()
    }
}

impl SetPermissionModeCall for RecordingModeCall {
    fn start_set_permission_mode(&self, command_id: String, input: SetThreadPermissionModeInput) {
        self.calls.lock().expect("calls").push((command_id, input));
    }
}

fn thread_projection(mode: &str) -> Value {
    json!({
        "thread": {
            "thread_id": THREAD_ID,
            "provider": "local",
            "model": "m1",
            "permission_mode": mode
        },
        "runs": [],
        "items": [],
        "position": 1
    })
}

fn setup_mode_thread(
    cx: &mut TestAppContext,
    name: &str,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    setup_mode_thread_with(cx, name, "unrestricted")
}

fn setup_mode_thread_with(
    cx: &mut TestAppContext,
    name: &str,
    mode: &str,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let (dir, window, mut visual) = open_window(cx, name, |_| {});
    setup_thread(&mut visual, window, thread_projection(mode));
    send_event(
        &mut visual,
        window,
        ShellEvent::Environment(local_environment("ready", None, true)),
    );
    (dir, window, visual)
}

#[gpui::test]
fn w4_lost_reply_then_old_mode_still_sends_a_command(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = setup_mode_thread_with(cx, "mode-lost-reply", "ask_first");
    let mode_call = Arc::new(RecordingModeCall::new());
    let send_call = Arc::new(RecordingSendCall::new(std::env::temp_dir().as_path()));
    with_main_view(&mut visual, window, |view, _window, _cx| {
        view.set_set_permission_mode_call(mode_call.clone());
        view.set_send_call(send_call.clone());
    });
    open_mode_list(&mut visual);
    click(&mut visual, "permission-mode-row-2");
    set_composer_text(&mut visual, window, "keeps");
    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    let calls = mode_call.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].1.permission_mode, PermissionMode::Unrestricted);
    assert!(send_call.requests().is_empty());
    mode_result(
        &mut visual,
        window,
        calls[0].0.clone(),
        Err(ClientError::runtime("connection lost")),
    );
    assert!(send_call.requests().is_empty());
    assert_eq!(composer_text(&mut visual, window).as_deref(), Some("keeps"));
    open_mode_list(&mut visual);
    click(&mut visual, "permission-mode-row-0");
    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    let calls = mode_call.calls();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[1].1.permission_mode, PermissionMode::AskFirst);
    assert!(send_call.requests().is_empty());
    assert_eq!(composer_text(&mut visual, window).as_deref(), Some("keeps"));
    mode_result(
        &mut visual,
        window,
        calls[1].0.clone(),
        Ok(SetThreadPermissionModeReply { cursor: 4 }),
    );
    let requests = wait_send_calls(&mut visual, window, &send_call, 1);
    assert_eq!(requests[0].1.text, "keeps");
}

#[gpui::test]
fn w4_lost_reply_with_live_data_before_send_still_sends_a_command(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) =
        setup_mode_thread_with(cx, "mode-lost-reply-data", "ask_first");
    let mode_call = Arc::new(RecordingModeCall::new());
    let send_call = Arc::new(RecordingSendCall::new(std::env::temp_dir().as_path()));
    with_main_view(&mut visual, window, |view, _window, _cx| {
        view.set_set_permission_mode_call(mode_call.clone());
        view.set_send_call(send_call.clone());
    });
    open_mode_list(&mut visual);
    click(&mut visual, "permission-mode-row-2");
    set_composer_text(&mut visual, window, "data");
    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    let calls = mode_call.calls();
    mode_result(
        &mut visual,
        window,
        calls[0].0.clone(),
        Err(ClientError::runtime("connection lost")),
    );
    let mut projection = thread_projection("unrestricted");
    projection["position"] = json!(2);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_thread_data(Some(thread_data(THREAD_ID, projection)), cx);
    });
    support::draw(&mut visual);
    assert!(send_call.requests().is_empty());
    open_mode_list(&mut visual);
    click(&mut visual, "permission-mode-row-0");
    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    let calls = mode_call.calls();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[1].1.permission_mode, PermissionMode::AskFirst);
    assert!(send_call.requests().is_empty());
    mode_result(
        &mut visual,
        window,
        calls[1].0.clone(),
        Ok(SetThreadPermissionModeReply { cursor: 3 }),
    );
    let requests = wait_send_calls(&mut visual, window, &send_call, 1);
    assert_eq!(requests[0].1.text, "data");
}

fn mode_result(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    command_id: String,
    result: Result<SetThreadPermissionModeReply, ClientError>,
) {
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_shell_event(
            ShellEvent::SetThreadPermissionMode { command_id, result },
            Duration::ZERO,
            cx,
        );
    });
    support::draw(visual);
    support::draw(visual);
}

#[gpui::test]
fn thread_mode_command_waits_and_then_sends(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = setup_mode_thread(cx, "mode-send");
    let mode_call = Arc::new(RecordingModeCall::new());
    let send_call = Arc::new(RecordingSendCall::new(std::env::temp_dir().as_path()));
    with_main_view(&mut visual, window, |view, _window, _cx| {
        view.set_set_permission_mode_call(mode_call.clone());
        view.set_send_call(send_call.clone());
    });
    click(&mut visual, chooser_texts::CHOOSER_CONTROL_ID);
    click(&mut visual, chooser_texts::CHOOSER_MODE_CONTROL_ID);
    click(&mut visual, "permission-mode-row-0");
    set_composer_text(&mut visual, window, "hello");
    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    let calls = mode_call.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].1.permission_mode, PermissionMode::AskFirst);
    assert_eq!(calls[0].1.thread_id, THREAD_ID);
    assert!(send_call.requests().is_empty());
    assert_eq!(composer_text(&mut visual, window).as_deref(), Some("hello"));
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("(changing)"));
    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    assert_eq!(mode_call.calls().len(), 1);
    assert!(send_call.requests().is_empty());
    assert_eq!(composer_text(&mut visual, window).as_deref(), Some("hello"));
    let command_id = calls[0].0.clone();
    mode_result(
        &mut visual,
        window,
        command_id,
        Ok(SetThreadPermissionModeReply { cursor: 2 }),
    );
    let requests = wait_send_calls(&mut visual, window, &send_call, 1);
    assert_eq!(requests[0].1.text, "hello");
    assert_eq!(requests[0].1.thread_id, THREAD_ID);
    assert_eq!(composer_text(&mut visual, window).as_deref(), Some(""));
}

#[gpui::test]
fn thread_mode_failure_and_thread_switch_keep_text(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = setup_mode_thread(cx, "mode-fail");
    let mode_call = Arc::new(RecordingModeCall::new());
    let send_call = Arc::new(RecordingSendCall::new(std::env::temp_dir().as_path()));
    with_main_view(&mut visual, window, |view, _window, _cx| {
        view.set_set_permission_mode_call(mode_call.clone());
        view.set_send_call(send_call.clone());
    });
    click(&mut visual, chooser_texts::CHOOSER_CONTROL_ID);
    click(&mut visual, chooser_texts::CHOOSER_MODE_CONTROL_ID);
    click(&mut visual, "permission-mode-row-0");
    set_composer_text(&mut visual, window, "stays");
    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    let command_id = mode_call.calls()[0].0.clone();
    let err = raktar_wire::ErrorPayload::new(raktar_wire::ErrorTag::ScopeDenied, "scope denied");
    let denied = Err(ClientError::server(err));
    mode_result(&mut visual, window, command_id, denied);
    assert!(send_call.requests().is_empty());
    assert_eq!(composer_text(&mut visual, window).as_deref(), Some("stays"));
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("scope denied"));
    assert!(tree.contains("permission mode was not changed"));
    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    let second = mode_call.calls()[1].0.clone();
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_route(thread_route(OTHER_THREAD_ID), window, cx);
        view.apply_thread_data(
            Some(thread_data(
                OTHER_THREAD_ID,
                thread_projection("unrestricted"),
            )),
            cx,
        );
    });
    support::draw(&mut visual);
    mode_result(
        &mut visual,
        window,
        second,
        Ok(SetThreadPermissionModeReply { cursor: 3 }),
    );
    assert!(send_call.requests().is_empty());
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("open thread changed"));
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_route(thread_route(THREAD_ID), window, cx);
        view.apply_thread_data(
            Some(thread_data(THREAD_ID, thread_projection("unrestricted"))),
            cx,
        );
    });
    support::draw(&mut visual);
    assert_eq!(composer_text(&mut visual, window).as_deref(), Some("stays"));
}
