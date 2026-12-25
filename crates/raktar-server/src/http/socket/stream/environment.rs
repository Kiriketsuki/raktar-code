//! Environment profile stream snapshot, updates and change notices.

use raktar_core::binding_rules::{BINDING_RULE_RESET_EVENT, BINDING_RULE_SAVED_EVENT};
use raktar_core::{
    DISPLAY_NAME_SET_EVENT, LEGACY_DISPLAY_NAME_SET_EVENT, LOCAL_AGENT_SETTINGS_SAVED_EVENT,
    PROVIDER_RECORD_SAVED_EVENT, SETTINGS_FILE_RESET_EVENT, STARTUP_REPORT_CHANGED_EVENT,
};
use raktar_wire::{
    Envelope, EnvelopeKind, EnvironmentPart, EnvironmentSnapshot, EnvironmentUpdate,
};
use serde::Serialize;
use serde_json::Value;

use super::super::frames::{self, ENVIRONMENT_STREAM};
use super::live::internal_error;
use super::{CatalogSubscription, ERROR_UPDATE_ENCODE, StreamState, queue_error};
use crate::command_task::CommandHandle;
use crate::environment_parts::{self, EnvironmentPartsError};
use crate::logging::COMPONENT;

const ERROR_ENVIRONMENT_READ: &str = "the environment part could not be read";
static DISPLAY_NAME_PARTS: [EnvironmentPart; 2] = [
    EnvironmentPart::ServerSettings,
    EnvironmentPart::EnvironmentProfile,
];
static BINDING_PARTS: [EnvironmentPart; 1] = [EnvironmentPart::KeyboardBindings];
static PROVIDER_PARTS: [EnvironmentPart; 1] = [EnvironmentPart::ProviderRecords];
static LOCAL_AGENT_SETTINGS_PARTS: [EnvironmentPart; 1] = [EnvironmentPart::LocalAgentSettings];
static STARTUP_REPORT_PARTS: [EnvironmentPart; 1] = [EnvironmentPart::StartupReport];
static RESET_PARTS: [EnvironmentPart; 2] = [
    EnvironmentPart::ServerSettings,
    EnvironmentPart::ProviderRecords,
];
static NO_PARTS: [EnvironmentPart; 0] = [];

pub(super) async fn subscribe_environment(
    commands: &CommandHandle,
    mut state: StreamState,
    id: String,
    identity: &str,
) -> (StreamState, bool) {
    let snapshot = match read_environment_snapshot(commands, identity).await {
        Ok(snapshot) => snapshot,
        Err(error) => {
            log_part_error(&error);
            return fail_subscribe(state, &id, ERROR_ENVIRONMENT_READ);
        }
    };
    let Some(frame) = snapshot_envelope(&id, &snapshot) else {
        return fail_subscribe(state, &id, ERROR_UPDATE_ENCODE);
    };
    let mut subscription = CatalogSubscription::new_environment(id.clone());
    if subscription.first.push_snapshot(frame).is_err() {
        return fail_subscribe(state, &id, ERROR_UPDATE_ENCODE);
    }
    state.subscriptions.push(subscription);
    (state, true)
}

pub(super) async fn read_environment_snapshot(
    commands: &CommandHandle,
    identity: &str,
) -> Result<EnvironmentSnapshot, EnvironmentPartsError> {
    let store = commands.store_handle();
    let startup_report = match environment_parts::startup_report(&store).await? {
        Some(report) => Some(to_json(report)?),
        None => None,
    };
    Ok(EnvironmentSnapshot {
        environment_profile: to_json(
            environment_parts::read_environment_profile(&store, identity).await?,
        )?,
        server_settings: to_json(environment_parts::read_server_settings(&store).await?)?,
        keyboard_bindings: to_json(environment_parts::read_keyboard_bindings(&store).await?)?,
        provider_records: to_json(environment_parts::provider_records(&store).await?)?,
        local_agent_settings: to_json(environment_parts::local_agent_settings(&store).await?)?,
        startup_report,
    })
}

pub(super) async fn read_part_value(
    commands: &CommandHandle,
    identity: &str,
    part: EnvironmentPart,
) -> Result<Value, EnvironmentPartsError> {
    let store = commands.store_handle();
    match part {
        EnvironmentPart::EnvironmentProfile => {
            to_json(environment_parts::read_environment_profile(&store, identity).await?)
        }
        EnvironmentPart::ServerSettings => {
            to_json(environment_parts::read_server_settings(&store).await?)
        }
        EnvironmentPart::KeyboardBindings => {
            to_json(environment_parts::read_keyboard_bindings(&store).await?)
        }
        EnvironmentPart::ProviderRecords => {
            to_json(environment_parts::provider_records(&store).await?)
        }
        EnvironmentPart::LocalAgentSettings => {
            to_json(environment_parts::local_agent_settings(&store).await?)
        }
        EnvironmentPart::StartupReport => match environment_parts::startup_report(&store).await? {
            Some(report) => to_json(report),
            None => Ok(Value::Null),
        },
    }
}

pub(super) fn parts_for_event(event_type: &str) -> &'static [EnvironmentPart] {
    match event_type {
        DISPLAY_NAME_SET_EVENT | LEGACY_DISPLAY_NAME_SET_EVENT => &DISPLAY_NAME_PARTS,
        BINDING_RULE_SAVED_EVENT | BINDING_RULE_RESET_EVENT => &BINDING_PARTS,
        PROVIDER_RECORD_SAVED_EVENT => &PROVIDER_PARTS,
        LOCAL_AGENT_SETTINGS_SAVED_EVENT => &LOCAL_AGENT_SETTINGS_PARTS,
        STARTUP_REPORT_CHANGED_EVENT => &STARTUP_REPORT_PARTS,
        SETTINGS_FILE_RESET_EVENT => &RESET_PARTS,
        _ => &NO_PARTS,
    }
}

pub(super) fn snapshot_envelope(id: &str, snapshot: &EnvironmentSnapshot) -> Option<Envelope> {
    let frame = frames::record_frame(
        EnvelopeKind::Snapshot,
        Some(id.to_string()),
        ENVIRONMENT_STREAM,
        snapshot,
    );
    if frame.is_none() {
        log_encode_failed("environment_snapshot_encode_failed");
    }
    frame
}

pub(super) fn update_envelope(id: &str, part: EnvironmentPart, value: Value) -> Option<Envelope> {
    let update = EnvironmentUpdate { part, value };
    let frame = frames::record_frame(
        EnvelopeKind::Update,
        Some(id.to_string()),
        ENVIRONMENT_STREAM,
        &update,
    );
    if frame.is_none() {
        log_encode_failed("environment_update_encode_failed");
    }
    frame
}

fn to_json<T: Serialize>(record: T) -> Result<Value, EnvironmentPartsError> {
    serde_json::to_value(record).map_err(|_| EnvironmentPartsError::Decode)
}

fn fail_subscribe(mut state: StreamState, id: &str, message: &'static str) -> (StreamState, bool) {
    let payload = internal_error(message);
    let alive = queue_error(
        &mut state,
        Some(id.to_string()),
        ENVIRONMENT_STREAM,
        payload,
    );
    (state, alive)
}

fn log_part_error(error: &EnvironmentPartsError) {
    tracing::error!(
        component = COMPONENT,
        event = "environment_part_read_failed",
        error_tag = error.tag(),
        message = error.message()
    );
}

fn log_encode_failed(event: &'static str) {
    tracing::error!(
        component = COMPONENT,
        event = event,
        error_tag = "internal-error",
        message = ERROR_UPDATE_ENCODE
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_v0_1_0_display_name_event_maps_to_display_name_parts() {
        assert_eq!(
            parts_for_event(LEGACY_DISPLAY_NAME_SET_EVENT),
            parts_for_event(DISPLAY_NAME_SET_EVENT)
        );
    }
}
