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
    PermissionMode, SendMessageReply, SetThreadPermissionModeInput, SetThreadPermissionModeReply,
};
use serde_json::{Value, json};
use support::composer::*;

const LOCAL_MODES: [&str; 3] = ["ask_first", "accept_edits", "unrestricted"];

#[derive(Default)]
struct RecordingModeCall {
    calls: Mutex<Vec<(String, SetThreadPermissionModeInput)>>,
}

impl RecordingModeCall {
    fn new() -> Self {
        Self::default()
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

fn environment() -> EnvironmentViewData {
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

fn projection(mode: &str, position: u64) -> Value {
    json!({
        "thread": {
            "thread_id": THREAD_ID,
            "provider": "local",
            "model": "m1",
            "permission_mode": mode
        },
        "runs": [],
        "items": [],
        "position": position
    })
}

fn click(visual: &mut VisualTestContext, selector: &'static str) {
    let bounds = visual.debug_bounds(selector).expect(selector);
    visual.simulate_click(bounds.center(), Modifiers::none());
    support::draw(visual);
    support::draw(visual);
}

fn mode_result(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    command_id: String,
    result: Result<SetThreadPermissionModeReply, raktar_client::ClientError>,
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
fn z5_return_with_old_projection_keeps_the_reply_mode(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_window(cx, "mode-return-old", |_| {});
    setup_thread(&mut visual, window, projection("ask_first", 1));
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_environment_data(environment(), cx);
    });
    support::draw(&mut visual);
    let mode_call = Arc::new(RecordingModeCall::new());
    let send_call = Arc::new(RecordingSendCall::new(std::env::temp_dir().as_path()));
    with_main_view(&mut visual, window, |view, _window, _cx| {
        view.set_set_permission_mode_call(mode_call.clone());
        view.set_send_call(send_call.clone());
    });
    click(&mut visual, chooser_texts::MODE_CONTROL_ID);
    click(&mut visual, "permission-mode-row-2");
    set_composer_text(&mut visual, window, "first");
    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    let calls = mode_call.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].1.permission_mode, PermissionMode::Unrestricted);
    mode_result(
        &mut visual,
        window,
        calls[0].0.clone(),
        Ok(SetThreadPermissionModeReply { cursor: 5 }),
    );
    let requests = wait_send_calls(&mut visual, window, &send_call, 1);
    assert_eq!(requests[0].1.text, "first");
    let command_id = requests[0].0.clone();
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_send_result(&command_id, Ok(SendMessageReply { cursor: 1 }), cx);
    });
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_route(thread_route(OTHER_THREAD_ID), window, cx);
    });
    support::draw(&mut visual);
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_route(thread_route(THREAD_ID), window, cx);
        view.apply_thread_data(Some(thread_data(THREAD_ID, projection("ask_first", 1))), cx);
    });
    support::draw(&mut visual);
    support::draw(&mut visual);
    click(&mut visual, chooser_texts::CHOOSER_CONTROL_ID);
    click(&mut visual, chooser_texts::CHOOSER_MODE_CONTROL_ID);
    let sign = visual
        .debug_bounds("permission-mode-selected")
        .expect("selected mode sign");
    let row = visual
        .debug_bounds("permission-mode-row-2")
        .expect("Unrestricted row");
    assert!((sign.center().y.as_f32() - row.center().y.as_f32()).abs() < 1.0);
    support::press(&mut visual, "escape");
    support::draw(&mut visual);
    set_composer_text(&mut visual, window, "second");
    click(&mut visual, "text-field");
    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    let requests = wait_send_calls(&mut visual, window, &send_call, 2);
    assert_eq!(requests[1].1.text, "second");
    assert_eq!(mode_call.calls().len(), 1);
}
