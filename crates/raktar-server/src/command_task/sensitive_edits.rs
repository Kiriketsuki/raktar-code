//! Older event and reply edits when a save gives a variable the sensitive flag.
//!
//! Spec 15 B197 and spec 03 B45.

use std::collections::BTreeSet;

use raktar_core::DecisionState;
use raktar_core::{LOCAL_AGENT_SETTINGS_SAVED_EVENT, LOCAL_PROVIDER_ID};
use raktar_messages::{
    Event, FromValue, LocalAgentSettings, LocalAgentSettingsSaved, MessageError, ToValue,
    VALUE_VERSION, Value, from_text, read, to_text, write,
};
use raktar_store::{EventFilter, StoredEdit};

use super::super::store_task::StoreHandle;
use super::{CommandError, LOCAL_AGENT_SETTINGS_COMMAND_NAME, LOCAL_AGENT_SETTINGS_REPLY_TAG};

pub(super) async fn build_sensitive_edits(
    store: &StoreHandle,
    state: &DecisionState,
    provider_id: &str,
    settings: &LocalAgentSettings,
) -> Result<Vec<StoredEdit>, CommandError> {
    let previous = state.local_agent_settings(provider_id);
    let names: BTreeSet<String> = settings
        .environment
        .iter()
        .filter(|variable| variable.sensitive && had_plain_value(previous, &variable.name))
        .map(|variable| variable.name.clone())
        .collect();
    if names.is_empty() {
        return Ok(Vec::new());
    }
    let mut edits = build_event_edits(store, provider_id, &names).await?;
    if provider_id == LOCAL_PROVIDER_ID {
        edits.extend(build_reply_edits(store, &names).await?);
    }
    Ok(edits)
}

fn had_plain_value(previous: Option<&LocalAgentSettings>, name: &str) -> bool {
    previous.is_some_and(|settings| {
        settings
            .environment
            .iter()
            .any(|variable| variable.name == name && !variable.sensitive)
    })
}

async fn build_event_edits(
    store: &StoreHandle,
    provider_id: &str,
    names: &BTreeSet<String>,
) -> Result<Vec<StoredEdit>, CommandError> {
    let filter = EventFilter {
        event_type: Some(LOCAL_AGENT_SETTINGS_SAVED_EVENT.to_string()),
        ..EventFilter::default()
    };
    let events = store
        .read_events(filter)
        .await
        .map_err(CommandError::Store)?;
    let mut edits = Vec::new();
    for stored in events {
        let Ok(mut event) = from_text::<Event>(&stored.payload) else {
            continue;
        };
        let Ok(mut saved) = LocalAgentSettingsSaved::from_value(event.payload.clone()) else {
            continue;
        };
        if saved.provider_id != provider_id {
            continue;
        }
        if !redact_named_values(&mut saved.settings, names) {
            continue;
        }
        event.payload = saved.to_value();
        let payload =
            to_text(&event).map_err(|error| CommandError::Encode(MessageError::Write(error)))?;
        edits.push(StoredEdit::EventPayload {
            seq: stored.seq,
            payload,
        });
    }
    Ok(edits)
}

async fn build_reply_edits(
    store: &StoreHandle,
    names: &BTreeSet<String>,
) -> Result<Vec<StoredEdit>, CommandError> {
    let records = store
        .read_command_records()
        .await
        .map_err(CommandError::Store)?;
    let mut edits = Vec::new();
    for record in records {
        if record.command_name != LOCAL_AGENT_SETTINGS_COMMAND_NAME {
            continue;
        }
        let Some(reply_text) = record.reply_text.as_deref() else {
            continue;
        };
        let Ok(decoded) = read(reply_text) else {
            continue;
        };
        if decoded.value_version != VALUE_VERSION {
            continue;
        }
        let Value::Variant { tag, value } = decoded.value else {
            continue;
        };
        if tag != LOCAL_AGENT_SETTINGS_REPLY_TAG {
            continue;
        }
        let Ok(mut settings) = LocalAgentSettings::from_value(*value) else {
            continue;
        };
        if !redact_named_values(&mut settings, names) {
            continue;
        }
        let value = Value::Variant {
            tag: LOCAL_AGENT_SETTINGS_REPLY_TAG.to_string(),
            value: Box::new(settings.to_value()),
        };
        let reply_text = write(&value, VALUE_VERSION)
            .map_err(|error| CommandError::Encode(MessageError::Write(error)))?;
        edits.push(StoredEdit::CommandReply {
            command_id: record.command_id,
            reply_text,
        });
    }
    Ok(edits)
}

fn redact_named_values(settings: &mut LocalAgentSettings, names: &BTreeSet<String>) -> bool {
    let mut changed = false;
    for variable in &mut settings.environment {
        if names.contains(&variable.name) && !variable.value.is_empty() {
            variable.value.clear();
            variable.redacted = true;
            changed = true;
        }
    }
    changed
}
