//! Start check and decoding for the server settings file.

use raktar_core::{
    DISPLAY_NAME_KEY, DISPLAY_NAME_LIMIT, ENVIRONMENT_SETTING_KIND, LOCAL_AGENT_SETTINGS_KIND,
    PROVIDER_RECORD_KIND, SettingsFileRejected, decode_local_agent_settings,
    decode_stored_provider_record, is_valid_provider_id, trim_white_space, utf16_length,
};
use raktar_messages::{VALUE_VERSION, Value, read, record_field};
use raktar_store::{Store, StoreError};

use crate::logging::COMPONENT;

pub(crate) const SETTINGS_FILE_REJECTED_MESSAGE: &str = "The server rejected the stored settings, so default settings apply and a save of these settings fails.";
const SETTINGS_FILE_REJECTED_EVENT: &str = "settings_file_rejected";

/// Spec 15 B160 and B166 to B170: collect one result for each stored value.
/// Spec 15 B168: an absent row applies the default and adds no result.
/// The engine lane adds provider records and local agent settings here in #94.
pub(crate) fn settings_file_value_results(
    store: &Store,
) -> Result<Vec<Result<(), SettingsFileRejected>>, StoreError> {
    let mut results = Vec::new();
    if let Some(result) = display_name_value_result(store)? {
        results.push(result);
    }
    results.extend(provider_record_value_results(store)?);
    results.extend(local_agent_settings_value_results(store)?);
    Ok(results)
}

pub(crate) fn settings_file_rejected(store: &Store) -> Result<bool, StoreError> {
    let results = settings_file_value_results(store)?;
    Ok(results.iter().any(Result::is_err))
}

fn display_name_value_result(
    store: &Store,
) -> Result<Option<Result<(), SettingsFileRejected>>, StoreError> {
    let Some(record_text) = store.read_model_row(ENVIRONMENT_SETTING_KIND, DISPLAY_NAME_KEY)?
    else {
        return Ok(None);
    };
    Ok(Some(decode_display_name(&record_text).map(|_| ())))
}

fn provider_record_value_results(
    store: &Store,
) -> Result<Vec<Result<(), SettingsFileRejected>>, StoreError> {
    let rows = store.read_model_rows(PROVIDER_RECORD_KIND)?;
    let mut results = Vec::with_capacity(rows.len());
    for row in rows {
        let result = if !is_valid_provider_id(&row.key) {
            Err(SettingsFileRejected)
        } else {
            decode_stored_provider_record(&row.record_text).map(|_| ())
        };
        results.push(result);
    }
    Ok(results)
}

fn local_agent_settings_value_results(
    store: &Store,
) -> Result<Vec<Result<(), SettingsFileRejected>>, StoreError> {
    let rows = store.read_model_rows(LOCAL_AGENT_SETTINGS_KIND)?;
    let mut results = Vec::with_capacity(rows.len());
    for row in rows {
        let result = if !is_valid_provider_id(&row.key) {
            Err(SettingsFileRejected)
        } else {
            decode_local_agent_settings(&row.record_text).map(|_| ())
        };
        results.push(result);
    }
    Ok(results)
}

pub(crate) fn decode_display_name(record_text: &str) -> Result<String, SettingsFileRejected> {
    // Spec 15 B160, B166 and B167: a bad record or a bad value kind rejects the file.
    // Spec 15 B169: unknown fields in the record are ignored.
    let decoded = read(record_text).map_err(|_| SettingsFileRejected)?;
    if decoded.value_version != VALUE_VERSION {
        return Err(SettingsFileRejected);
    }
    let field = record_field(&decoded.value, DISPLAY_NAME_KEY).map_err(|_| SettingsFileRejected)?;
    match field {
        Value::Text(display_name) => normalize_stored_display_name(display_name),
        _ => Err(SettingsFileRejected),
    }
}

fn normalize_stored_display_name(name: &str) -> Result<String, SettingsFileRejected> {
    // Spec 15 B166 and B42: trim first, then apply the display name bound of B43.
    let trimmed = trim_white_space(name);
    if utf16_length(trimmed) > DISPLAY_NAME_LIMIT {
        return Err(SettingsFileRejected);
    }
    Ok(trimmed.to_string())
}

pub(crate) fn log_settings_file_rejected(identity: &str) {
    tracing::warn!(
        component = COMPONENT,
        event = SETTINGS_FILE_REJECTED_EVENT,
        environment_identity = identity,
        error_tag = raktar_wire::SETTINGS_FILE_REJECTED,
        message = SETTINGS_FILE_REJECTED_MESSAGE
    );
}
