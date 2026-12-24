use std::sync::Arc;

use raktar_client::{
    CheckRequestReply, ClientError, FailureReason, LocalAgentSettingsReply,
    LocalAgentSettingsUpdate, LocalAgentSettingsView, LocalAgentVariable as ClientVariable,
    LocalAgentVariableView, ProviderRecord, ProviderStatus, SignInStatus,
};
use raktar_wire::{
    ErrorPayload, ErrorReason, ErrorTag, PAYLOAD_FIELD_REASON, PAYLOAD_FIELD_REQUIRED_SCOPE, Scope,
};
use serde_json::{Map, Value};

use super::*;
use crate::catalog_data::{PresentedRunRow, ThreadRow};
use crate::environment_parts::LocalAgentVariable as StoredVariable;
use crate::providers_form_rows::{
    VariableNameIssue, check_variable_name, variable_identity_locked,
};
use crate::providers_texts as page_texts;

fn plain(name: &str, value: &str) -> StoredVariable {
    StoredVariable {
        name: name.to_string(),
        value: Some(value.to_string()),
        sensitive: false,
        redacted: false,
    }
}

fn redacted(name: &str) -> StoredVariable {
    StoredVariable {
        name: name.to_string(),
        value: None,
        sensitive: true,
        redacted: true,
    }
}

fn stored() -> StoredSettings {
    StoredSettings {
        provider_id: "local-acp".to_string(),
        enabled: true,
        display_name: Some("Agent".to_string()),
        executable: "old".to_string(),
        arguments: vec!["--one".to_string()],
        environment_variables: vec![plain("API", "v1"), redacted("TOKEN")],
    }
}

fn stored_with_enabled(enabled: bool) -> StoredSettings {
    let mut settings = stored();
    settings.enabled = enabled;
    settings
}

fn env() -> ProviderEnvironment {
    ProviderEnvironment {
        connected: true,
        can_configure: true,
        can_operate: true,
        environment_name: "Work".to_string(),
    }
}

fn source() -> impl FnMut() -> Result<String, IdError> {
    let mut next = 0_u8;
    move || {
        next = next.wrapping_add(1);
        Ok(format!("{next:032x}"))
    }
}

fn run(
    model: ProvidersFormModel,
    event: ProvidersEvent,
    ids: &mut dyn FnMut() -> Result<String, IdError>,
) -> (ProvidersFormModel, Vec<ProviderAction>) {
    model.apply(event, ids)
}

fn open_model(stored: StoredSettings) -> ProvidersFormModel {
    let mut ids = source();
    let (model, _) =
        ProvidersFormModel::new(stored, None, env(), 0).apply(ProvidersEvent::Open, &mut ids);
    model
}

fn first_save(actions: &[ProviderAction]) -> SaveRequest {
    actions
        .iter()
        .find_map(|action| match action {
            ProviderAction::Save(request) => Some(request.clone()),
            _ => None,
        })
        .expect("save action")
}

fn has_save(actions: &[ProviderAction]) -> bool {
    actions
        .iter()
        .any(|action| matches!(action, ProviderAction::Save(_)))
}

fn first_notice(actions: &[ProviderAction]) -> Notice {
    actions
        .iter()
        .find_map(|action| match action {
            ProviderAction::Notice(notice) => Some(notice.clone()),
            _ => None,
        })
        .expect("notice action")
}

fn variable_view(variable: &ClientVariable) -> LocalAgentVariableView {
    let (value, sensitive, redacted) = if variable.sensitive {
        if variable.redacted || !variable.value.is_empty() {
            (None, true, true)
        } else {
            (None, true, false)
        }
    } else {
        (Some(variable.value.clone()), false, false)
    };
    LocalAgentVariableView {
        name: variable.name.clone(),
        value,
        sensitive,
        redacted,
    }
}

fn ok_reply(command_id: &str, input: &LocalAgentSettingsUpdate) -> ProvidersEvent {
    let settings = LocalAgentSettingsView {
        provider_id: "local-acp".to_string(),
        enabled: input.enabled,
        display_name: input.display_name.clone(),
        executable: input.executable.clone(),
        arguments: input.arguments.clone(),
        environment_variables: input
            .environment_variables
            .iter()
            .map(variable_view)
            .collect(),
    };
    ProvidersEvent::SaveReply {
        command_id: command_id.to_string(),
        result: Ok(LocalAgentSettingsReply {
            cursor: 1,
            settings,
        }),
    }
}

fn refused_reply(command_id: &str, error: ClientError) -> ProvidersEvent {
    ProvidersEvent::SaveReply {
        command_id: command_id.to_string(),
        result: Err(error),
    }
}

fn server_refusal(
    tag: ErrorTag,
    reason: Option<ErrorReason>,
    scope: Option<Scope>,
    message: &str,
) -> ClientError {
    let mut details = Map::new();
    if let Some(reason) = reason {
        details.insert(
            PAYLOAD_FIELD_REASON.to_string(),
            Value::String(reason.as_str().to_string()),
        );
    }
    if let Some(scope) = scope {
        details.insert(
            PAYLOAD_FIELD_REQUIRED_SCOPE.to_string(),
            Value::String(scope.as_str().to_string()),
        );
    }
    let payload = if details.is_empty() {
        ErrorPayload::new(tag, message)
    } else {
        ErrorPayload::new(tag, message).with_details(details)
    };
    ClientError::server(payload)
}

fn invalid_refusal() -> ClientError {
    server_refusal(
        ErrorTag::InvalidRequest,
        Some(ErrorReason::InvalidRequest),
        None,
        "server secret text",
    )
}

fn transport_error() -> ClientError {
    ClientError::transport(FailureReason::ConnectionBreak, "lost")
}

fn record(status: ProviderStatus, found: bool, message: Option<&str>) -> ProviderRecord {
    ProviderRecord {
        provider_id: "local-acp".to_string(),
        status,
        found,
        version: Some("1.0".to_string()),
        sign_in_status: SignInStatus::Unknown,
        message: message.map(str::to_string),
        checked_at: "2026-01-15T12:00:00Z".to_string(),
        models: Vec::new(),
        permission_modes: Vec::new(),
    }
}

fn thread(id: &str, provider: &str, status: Option<&str>) -> ThreadRow {
    ThreadRow {
        thread_id: id.to_string(),
        project_id: "p1".to_string(),
        title: id.to_string(),
        retired: false,
        created_at: None,
        last_person_message_at: None,
        provider: provider.to_string(),
        presented_run: status.map(|status| PresentedRunRow {
            run_id: format!("run-{id}"),
            status: status.to_string(),
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn timestamp(text: &str) -> jiff::Timestamp {
    text.parse().expect("timestamp")
}

#[path = "providers_form_model_tests_a.rs"]
mod part_a;

#[path = "providers_form_model_tests_b.rs"]
#[test]
fn b72_provider_error_notices_attach_copyable_reason() {
    let cases = [
        (super::id_failed("id broken"), "id broken"),
        (super::save_failed("save refused"), "save refused"),
        (super::check_failed("binary missing"), "binary missing"),
    ];
    for (action, expected) in cases {
        let notice = first_notice(&[action]);
        assert_eq!(notice.copy_reason(), Some(expected));
    }
}

mod part_b;
