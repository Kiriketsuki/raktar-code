//! One-time migration of sensitive values from an earlier build store.
//!
//! Spec 15 B199 and B201, and spec 03 B34 and B45.

use std::collections::{BTreeMap, BTreeSet};

use raktar_core::{LOCAL_AGENT_SETTINGS_KIND, LOCAL_AGENT_SETTINGS_SAVED_EVENT, LOCAL_PROVIDER_ID};
use raktar_messages::{
    Event, FromValue, LocalAgentEnvironmentVariable, LocalAgentSettings, LocalAgentSettingsSaved,
    ToValue, VALUE_VERSION, Value, from_text, read, to_text, write,
};
use raktar_store::{
    ErrorKind as StoreErrorKind, EventFilter, ReadModelChange, Store, StoreError, StoredEdit,
    StoredEvent,
};

use crate::command_task::LOCAL_AGENT_SETTINGS_REPLY_TAG;
use crate::logging::COMPONENT;
use crate::value_records::{ValueRecordError, write_value_record};

pub(crate) const SENSITIVE_VALUE_MIGRATION_NAME: &str = "sensitive-value-records-v1";
pub(crate) const SCRUB_PENDING_MARKER: &str = "free-space-scrub-pending";
const UNREADABLE_MARK: &str = "unreadable-sensitive-record";
const UNREADABLE_WARNING_EVENT: &str = "sensitive_value_migration_unreadable";

enum RewriteResult {
    Unchanged,
    Updated(String),
    Unreadable(String),
}

pub(crate) fn migrate_sensitive_values(
    store: &mut Store,
    environment_identity: &str,
) -> Result<(), StoreError> {
    if store.data_migration_done(SENSITIVE_VALUE_MIGRATION_NAME)? {
        return Ok(());
    }
    let stored_events = store.read_events(&EventFilter::default())?;
    let records = store.command_records()?;
    let settings_rows = store.read_model_rows(LOCAL_AGENT_SETTINGS_KIND)?;
    let current = current_settings(&stored_events, &settings_rows);
    let sensitive_names = sensitive_names_by_provider(&current);
    write_current_value_records(store, &current, environment_identity)?;
    let mut edits = Vec::new();
    rewrite_events(
        &stored_events,
        &sensitive_names,
        environment_identity,
        &mut edits,
    )?;
    rewrite_replies(&records, &sensitive_names, environment_identity, &mut edits)?;
    let row_changes = rewrite_rows(&settings_rows, &sensitive_names)?;
    store.apply_data_migration(SENSITIVE_VALUE_MIGRATION_NAME, &edits, &row_changes)?;
    finish_migration_scrub(store, environment_identity);
    Ok(())
}

fn finish_migration_scrub(store: &mut Store, environment_identity: &str) {
    match store.scrub_free_space() {
        Ok(()) => match store.data_migration_done(SCRUB_PENDING_MARKER) {
            Ok(true) => {
                if let Err(error) = store.set_data_migration_done(SCRUB_PENDING_MARKER, false) {
                    log_scrub_failure(environment_identity, error);
                }
            }
            Ok(false) => {}
            Err(error) => log_scrub_failure(environment_identity, error),
        },
        Err(error) => {
            if let Err(marker_error) = store.set_data_migration_done(SCRUB_PENDING_MARKER, true) {
                log_scrub_failure(environment_identity, marker_error);
            }
            log_scrub_failure(environment_identity, error);
        }
    }
}

fn log_scrub_failure(environment_identity: &str, error: StoreError) {
    tracing::warn!(
        component = COMPONENT,
        event = "sensitive_value_migration_scrub_failed",
        environment_identity = environment_identity,
        error_tag = error.kind().as_str(),
        message = error.message()
    );
}

fn current_settings(
    stored_events: &[StoredEvent],
    settings_rows: &[raktar_store::ReadModelRow],
) -> BTreeMap<String, LocalAgentSettings> {
    let mut current = BTreeMap::new();
    for row in settings_rows {
        if let Ok(settings) = from_text::<LocalAgentSettings>(&row.record_text) {
            current.insert(row.key.clone(), settings);
        }
    }
    for stored in stored_events {
        if stored.event_type != LOCAL_AGENT_SETTINGS_SAVED_EVENT {
            continue;
        }
        let Ok(event) = from_text::<Event>(&stored.payload) else {
            continue;
        };
        let Ok(saved) = LocalAgentSettingsSaved::from_value(event.payload) else {
            continue;
        };
        current.insert(saved.provider_id, saved.settings);
    }
    current
}

fn sensitive_names_by_provider(
    current: &BTreeMap<String, LocalAgentSettings>,
) -> BTreeMap<String, BTreeSet<String>> {
    let mut names = BTreeMap::new();
    for (provider_id, settings) in current {
        let provider_names: BTreeSet<String> = settings
            .environment
            .iter()
            .filter(|variable| variable.sensitive)
            .map(|variable| variable.name.clone())
            .collect();
        names.insert(provider_id.clone(), provider_names);
    }
    names
}

fn write_current_value_records(
    store: &Store,
    current: &BTreeMap<String, LocalAgentSettings>,
    environment_identity: &str,
) -> Result<(), StoreError> {
    let state_home = store.state_home();
    for (provider_id, settings) in current {
        let mut written = BTreeSet::new();
        for variable in &settings.environment {
            if !variable.sensitive || variable.value.is_empty() {
                continue;
            }
            if !written.insert(variable.name.clone()) {
                continue;
            }
            match write_value_record(state_home, provider_id, &variable.name, &variable.value) {
                Ok(()) => {}
                Err(ValueRecordError::InvalidKey) => {
                    tracing::warn!(
                        component = COMPONENT,
                        event = "sensitive_value_migration_value_record_skipped",
                        environment_identity = environment_identity,
                        variable = variable.name.as_str(),
                        error_tag = ValueRecordError::InvalidKey.tag(),
                        message = "sensitive value migration skipped a record with an invalid key"
                    );
                }
                Err(_) => {
                    return Err(StoreError::new(
                        StoreErrorKind::Io,
                        "sensitive value record could not be written",
                    ));
                }
            }
        }
    }
    Ok(())
}

fn rewrite_events(
    stored_events: &[StoredEvent],
    sensitive_names: &BTreeMap<String, BTreeSet<String>>,
    environment_identity: &str,
    edits: &mut Vec<StoredEdit>,
) -> Result<(), StoreError> {
    for stored in stored_events {
        if stored.event_type != LOCAL_AGENT_SETTINGS_SAVED_EVENT {
            continue;
        }
        match rewrite_event(stored, sensitive_names)? {
            RewriteResult::Unchanged => {}
            RewriteResult::Updated(payload) => {
                edits.push(StoredEdit::EventPayload {
                    seq: stored.seq,
                    payload,
                });
            }
            RewriteResult::Unreadable(payload) => {
                edits.push(StoredEdit::EventPayload {
                    seq: stored.seq,
                    payload,
                });
                log_unreadable(environment_identity, "event");
            }
        }
    }
    Ok(())
}

fn rewrite_event(
    stored: &StoredEvent,
    sensitive_names: &BTreeMap<String, BTreeSet<String>>,
) -> Result<RewriteResult, StoreError> {
    let mut event = match from_text::<Event>(&stored.payload) {
        Ok(event) => event,
        Err(_) => return mark_unreadable_event(stored, None),
    };
    let previous_payload = event.payload.clone();
    let saved = match LocalAgentSettingsSaved::from_value(event.payload.clone()) {
        Ok(saved) => saved,
        Err(_) => return mark_unreadable_event(stored, Some(&previous_payload)),
    };
    let mut saved = saved;
    let names = sensitive_names.get(&saved.provider_id);
    if !redact_settings(&mut saved.settings, names) {
        return Ok(RewriteResult::Unchanged);
    }
    event.payload = saved.to_value();
    let text = to_text(&event)
        .map_err(|_| StoreError::new(StoreErrorKind::Io, "migration event encode failed"))?;
    Ok(RewriteResult::Updated(text))
}

fn mark_unreadable_event(
    stored: &StoredEvent,
    previous_payload: Option<&Value>,
) -> Result<RewriteResult, StoreError> {
    let provider_id = previous_payload
        .and_then(provider_id_from_payload)
        .unwrap_or_else(|| LOCAL_PROVIDER_ID.to_string());
    let mark = Value::Record(vec![
        ("provider_id".to_string(), Value::Text(provider_id)),
        (
            "unreadable_mark".to_string(),
            Value::Text(UNREADABLE_MARK.to_string()),
        ),
    ]);
    let event = Event {
        event_sequence: u64::try_from(stored.seq).unwrap_or(0),
        event_id: stored.event_id.clone(),
        command_id: stored.command_id.clone(),
        stream: stored.stream.clone(),
        stream_position: u64::try_from(stored.stream_position).unwrap_or(0),
        event_type: stored.event_type.clone(),
        occurred_at: stored.occurred_at.to_string(),
        run_id: stored.run_id.clone(),
        turn_step_id: stored.turn_step_id.clone(),
        payload: mark,
    };
    let text = to_text(&event)
        .map_err(|_| StoreError::new(StoreErrorKind::Io, "migration mark encode failed"))?;
    Ok(RewriteResult::Unreadable(text))
}

fn provider_id_from_payload(payload: &Value) -> Option<String> {
    match raktar_messages::record_field(payload, "provider_id") {
        Ok(Value::Text(provider_id)) if !provider_id.is_empty() => Some(provider_id.clone()),
        _ => None,
    }
}

fn rewrite_replies(
    records: &[raktar_store::CommandRecord],
    sensitive_names: &BTreeMap<String, BTreeSet<String>>,
    environment_identity: &str,
    edits: &mut Vec<StoredEdit>,
) -> Result<(), StoreError> {
    let names = sensitive_names.get(LOCAL_PROVIDER_ID);
    for record in records {
        let Some(reply_text) = record.reply_text.as_deref() else {
            continue;
        };
        if record.command_name != crate::command_task::LOCAL_AGENT_SETTINGS_COMMAND_NAME {
            continue;
        }
        match rewrite_reply(reply_text, names)? {
            RewriteResult::Unchanged => {}
            RewriteResult::Updated(reply_text) => {
                edits.push(StoredEdit::CommandReply {
                    command_id: record.command_id.clone(),
                    reply_text,
                });
            }
            RewriteResult::Unreadable(reply_text) => {
                edits.push(StoredEdit::CommandReply {
                    command_id: record.command_id.clone(),
                    reply_text,
                });
                log_unreadable(environment_identity, "reply");
            }
        }
    }
    Ok(())
}

fn rewrite_reply(
    reply_text: &str,
    sensitive_names: Option<&BTreeSet<String>>,
) -> Result<RewriteResult, StoreError> {
    let decoded = match read(reply_text) {
        Ok(decoded) if decoded.value_version == VALUE_VERSION => decoded,
        _ => return mark_unreadable_reply(),
    };
    let Value::Variant { tag, value } = decoded.value else {
        return mark_unreadable_reply();
    };
    if tag != LOCAL_AGENT_SETTINGS_REPLY_TAG {
        return mark_unreadable_reply();
    }
    let mut settings = match LocalAgentSettings::from_value(*value) {
        Ok(settings) => settings,
        Err(_) => return mark_unreadable_reply(),
    };
    if !redact_settings(&mut settings, sensitive_names) {
        return Ok(RewriteResult::Unchanged);
    }
    let value = Value::Variant {
        tag: LOCAL_AGENT_SETTINGS_REPLY_TAG.to_string(),
        value: Box::new(settings.to_value()),
    };
    let text = write(&value, VALUE_VERSION)
        .map_err(|_| StoreError::new(StoreErrorKind::Io, "migration reply encode failed"))?;
    Ok(RewriteResult::Updated(text))
}

fn mark_unreadable_reply() -> Result<RewriteResult, StoreError> {
    let value = Value::Text(UNREADABLE_MARK.to_string());
    let text = write(&value, VALUE_VERSION)
        .map_err(|_| StoreError::new(StoreErrorKind::Io, "migration mark encode failed"))?;
    Ok(RewriteResult::Unreadable(text))
}

fn rewrite_rows(
    settings_rows: &[raktar_store::ReadModelRow],
    sensitive_names: &BTreeMap<String, BTreeSet<String>>,
) -> Result<Vec<ReadModelChange>, StoreError> {
    let mut changes = Vec::new();
    for row in settings_rows {
        let Some(record_text) =
            rewrite_row_preserving_fields(&row.record_text, sensitive_names.get(&row.key))?
        else {
            continue;
        };
        changes.push(ReadModelChange::Put {
            kind: LOCAL_AGENT_SETTINGS_KIND.to_string(),
            key: row.key.clone(),
            record_text,
            thread_id: None,
            place: None,
        });
    }
    Ok(changes)
}

fn rewrite_row_preserving_fields(
    record_text: &str,
    sensitive_names: Option<&BTreeSet<String>>,
) -> Result<Option<String>, StoreError> {
    let Ok(decoded) = read(record_text) else {
        return Ok(None);
    };
    if decoded.value_version != VALUE_VERSION {
        return Ok(None);
    }
    let Value::Record(mut fields) = decoded.value else {
        return Ok(None);
    };
    let Some((_, env_value)) = fields.iter_mut().find(|(name, _)| name == "environment") else {
        return Ok(None);
    };
    let Value::List(items) = env_value else {
        return Ok(None);
    };
    let Ok(mut variables) = items
        .iter()
        .cloned()
        .map(LocalAgentEnvironmentVariable::from_value)
        .collect::<Result<Vec<_>, _>>()
    else {
        return Ok(None);
    };
    if !redact_variables(&mut variables, sensitive_names) {
        return Ok(None);
    }
    *env_value = Value::List(variables.iter().map(ToValue::to_value).collect());
    let encoded = write(&Value::Record(fields), VALUE_VERSION)
        .map_err(|_| StoreError::new(StoreErrorKind::Io, "migration row encode failed"))?;
    Ok(Some(encoded))
}

fn redact_settings(
    settings: &mut LocalAgentSettings,
    sensitive_names: Option<&BTreeSet<String>>,
) -> bool {
    redact_variables(&mut settings.environment, sensitive_names)
}

fn redact_variables(
    variables: &mut [LocalAgentEnvironmentVariable],
    sensitive_names: Option<&BTreeSet<String>>,
) -> bool {
    let mut changed = false;
    for variable in variables {
        let hide = variable.sensitive
            || sensitive_names.is_some_and(|names| names.contains(&variable.name));
        if hide && !variable.value.is_empty() {
            variable.value.clear();
            variable.redacted = true;
            changed = true;
        }
    }
    changed
}

fn log_unreadable(environment_identity: &str, record_kind: &'static str) {
    tracing::warn!(
        component = COMPONENT,
        event = UNREADABLE_WARNING_EVENT,
        environment_identity = environment_identity,
        error_tag = "value-record-unreadable",
        record_kind = record_kind,
        message = "sensitive value migration replaced an unreadable stored record with a mark"
    );
}
