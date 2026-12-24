#![allow(dead_code)]
//! Shared local agent facts for the composer tests.

use std::sync::Arc;
use std::time::Duration;

use gpui::{AnyWindowHandle, VisualTestContext};
use raktar_app::environment_data::EnvironmentViewData;
use raktar_app::environment_parts::{EnvironmentParts, LocalAgentSettings};
use raktar_app::shell_runner::ShellEvent;
use serde_json::{Value, json};

use super::composer::with_main_view;

/// The local agent with the models `m0` to `m{count - 1}`.
pub fn agent_environment(status: &str, models: usize) -> EnvironmentViewData {
    let models: Vec<Value> = (0..models)
        .map(|index| {
            json!({"id": format!("m{index}"), "name": format!("Model {index}"),
                "default_flag": false})
        })
        .collect();
    let record = json!({
        "provider_id": "local",
        "status": status,
        "found": status == "ready",
        "version": null,
        "sign_in_status": "unknown",
        "message": "bad path",
        "checked_at": "2027-01-01T00:00:00Z",
        "models": models,
        "permission_modes": ["ask_first", "accept_edits", "unrestricted"]
    });
    let settings = LocalAgentSettings {
        provider_id: "local".to_string(),
        enabled: true,
        display_name: Some("Local agent".to_string()),
        executable: String::new(),
        arguments: Vec::new(),
        environment_variables: Vec::new(),
    };
    EnvironmentViewData::Live(Arc::new(EnvironmentParts {
        environment_profile: Arc::new(json!({})),
        server_settings: Arc::new(json!({})),
        keyboard_bindings: Arc::new(Default::default()),
        provider_records: Arc::new(Value::Array(vec![record])),
        local_agent_settings: Arc::new(vec![settings]),
        startup_report: Arc::new(None),
    }))
}

pub fn apply_environment_now(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    data: EnvironmentViewData,
) {
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_shell_event(ShellEvent::Environment(data), Duration::ZERO, cx);
        cx.notify();
    });
}

pub fn apply_environment(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    data: EnvironmentViewData,
) {
    apply_environment_now(visual, window, data);
    for _ in 0..3 {
        super::draw(visual);
    }
}
