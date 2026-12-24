mod support;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::{AnyWindowHandle, Modifiers, TestAppContext, VisualTestContext};
use raktar_app::chooser_texts;
use raktar_app::environment_data::EnvironmentViewData;
use raktar_app::environment_parts::{EnvironmentParts, LocalAgentSettings};
use raktar_app::permission_mode_view::SetPermissionModeCall;
use raktar_app::shell_runner::ShellEvent;
use raktar_client::{
    ClientError, FailureReason, SetThreadPermissionModeInput, SetThreadPermissionModeReply,
};
use raktar_wire::{ErrorPayload, ErrorTag};
use serde_json::{Value, json};
use support::composer::*;

const LOCAL_MODES: [&str; 3] = ["ask_first", "accept_edits", "unrestricted"];
const ASK_FIRST_ROW_ID: &str = "permission-mode-row-0";
const INITIAL_POSITION: u64 = 1;
const REPLY_CURSOR: i64 = 3;
const REFUSAL_MESSAGE: &str = "scope denied";
const TRANSPORT_LOST_MESSAGE: &str = "connection lost";
const DRAFT_TEXT: &str = "stays";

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

fn local_environment() -> EnvironmentViewData {
    let record = json!({
        "provider_id": "local",
        "status": "ready",
        "found": true,
        "version": null,
        "sign_in_status": "unknown",
        "message": null,
        "checked_at": "2027-01-01T00:00:00Z",
        "models": [{"id": "m1", "name": "First", "default_flag": false}],
        "permission_modes": LOCAL_MODES
    });
    let settings = LocalAgentSettings {
        provider_id: "local".to_string(),
        enabled: true,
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

fn thread_projection(thread_id: &str, mode: &str) -> Value {
    json!({
        "thread": {
            "thread_id": thread_id,
            "provider": "local",
            "model": "m1",
            "permission_mode": mode
        },
        "runs": [],
        "items": [],
        "position": INITIAL_POSITION
    })
}

fn setup_mode_calls(
    cx: &mut TestAppContext,
    name: &str,
) -> (
    TempDir,
    AnyWindowHandle,
    VisualTestContext,
    Arc<RecordingModeCall>,
    Arc<RecordingSendCall>,
) {
    let (dir, window, mut visual) = open_window(cx, name, |_| {});
    setup_thread(
        &mut visual,
        window,
        thread_projection(THREAD_ID, "unrestricted"),
    );
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(
            ShellEvent::Environment(local_environment()),
            Duration::ZERO,
            cx,
        );
        cx.notify();
    });
    support::draw(&mut visual);
    let mode_call = Arc::new(RecordingModeCall::new());
    let send_call = Arc::new(RecordingSendCall::new(std::env::temp_dir().as_path()));
    with_main_view(&mut visual, window, |view, _window, _cx| {
        view.set_set_permission_mode_call(mode_call.clone());
        view.set_send_call(send_call.clone());
    });
    (dir, window, visual, mode_call, send_call)
}

fn click(visual: &mut VisualTestContext, selector: &'static str) {
    let bounds = visual.debug_bounds(selector).expect(selector);
    visual.simulate_click(bounds.center(), Modifiers::none());
    support::draw(visual);
    support::draw(visual);
}

fn start_mode_change_send(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    click(visual, chooser_texts::CHOOSER_CONTROL_ID);
    click(visual, chooser_texts::CHOOSER_MODE_CONTROL_ID);
    click(visual, ASK_FIRST_ROW_ID);
    set_composer_text(visual, window, DRAFT_TEXT);
    support::press(visual, "enter");
    support::draw(visual);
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
fn wrong_thread_mode_reply_shows_only_unsent_message_notice(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, mode_call, send_call) =
        setup_mode_calls(cx, "mode-wrong-thread-notice");
    start_mode_change_send(&mut visual, window);
    let calls = mode_call.calls();
    assert_eq!(calls.len(), 1);
    let command_id = calls[0].0.clone();
    assert!(send_call.requests().is_empty());
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_route(thread_route(OTHER_THREAD_ID), window, cx);
        view.apply_thread_data(
            Some(thread_data(
                OTHER_THREAD_ID,
                thread_projection(OTHER_THREAD_ID, "unrestricted"),
            )),
            cx,
        );
    });
    support::draw(&mut visual);
    mode_result(
        &mut visual,
        window,
        command_id,
        Ok(SetThreadPermissionModeReply {
            cursor: REPLY_CURSOR,
        }),
    );
    assert!(send_call.requests().is_empty());
    let texts = with_main_view(&mut visual, window, |view, _window, cx| {
        view.notice_texts(cx)
    });
    assert_eq!(
        texts,
        vec![chooser_texts::MODE_OTHER_THREAD_REASON.to_string()]
    );
    assert!(!texts[0].contains(chooser_texts::MODE_COMMAND_FAILED_TEXT));
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(chooser_texts::MODE_OTHER_THREAD_REASON));
    assert!(!tree.contains(chooser_texts::MODE_COMMAND_FAILED_TEXT));
}

#[gpui::test]
fn mode_server_refusal_keeps_permission_mode_not_changed_notice(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, mode_call, send_call) =
        setup_mode_calls(cx, "mode-refusal-notice");
    start_mode_change_send(&mut visual, window);
    let calls = mode_call.calls();
    assert_eq!(calls.len(), 1);
    let command_id = calls[0].0.clone();
    mode_result(
        &mut visual,
        window,
        command_id,
        Err(ClientError::server(ErrorPayload::new(
            ErrorTag::ScopeDenied,
            REFUSAL_MESSAGE,
        ))),
    );
    assert!(send_call.requests().is_empty());
    let texts = with_main_view(&mut visual, window, |view, _window, cx| {
        view.notice_texts(cx)
    });
    assert_eq!(
        texts,
        vec!["The permission mode was not changed. scope denied".to_string()]
    );
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("The permission mode was not changed. scope denied"));
}

#[gpui::test]
fn mode_connection_loss_snapshot_shows_uncertain_notice(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, mode_call, send_call) =
        setup_mode_calls(cx, "mode-connection-loss-notice");
    start_mode_change_send(&mut visual, window);
    assert_eq!(mode_call.calls().len(), 1);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(reconnecting_snapshot(), Duration::ZERO, cx);
    });
    support::draw(&mut visual);
    support::draw(&mut visual);
    assert!(send_call.requests().is_empty());
    let expected = "The permission mode change is not certain. The next Send sets the mode again. The local connection is not ready.";
    let texts = with_main_view(&mut visual, window, |view, _window, cx| {
        view.notice_texts(cx)
    });
    assert_eq!(texts, vec![expected.to_string()]);
    assert!(!texts[0].contains(chooser_texts::MODE_COMMAND_FAILED_TEXT));
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(expected));
    assert!(!tree.contains(chooser_texts::MODE_COMMAND_FAILED_TEXT));
}

#[gpui::test]
fn mode_transport_error_shows_uncertain_notice(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, mode_call, send_call) =
        setup_mode_calls(cx, "mode-transport-error-notice");
    start_mode_change_send(&mut visual, window);
    let calls = mode_call.calls();
    assert_eq!(calls.len(), 1);
    let command_id = calls[0].0.clone();
    mode_result(
        &mut visual,
        window,
        command_id,
        Err(ClientError::transport(
            FailureReason::ConnectionBreak,
            TRANSPORT_LOST_MESSAGE,
        )),
    );
    assert!(send_call.requests().is_empty());
    let expected = "The permission mode change is not certain. The next Send sets the mode again. connection lost";
    let texts = with_main_view(&mut visual, window, |view, _window, cx| {
        view.notice_texts(cx)
    });
    assert_eq!(texts, vec![expected.to_string()]);
    assert!(!texts[0].contains(chooser_texts::MODE_COMMAND_FAILED_TEXT));
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(expected));
    assert!(!tree.contains(chooser_texts::MODE_COMMAND_FAILED_TEXT));
}
