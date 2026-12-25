//! One-time migration adding the Slice 1 ACP driver to earlier-version provider rows.
//!
//! Spec 15 B167: a stored configured provider record requires a driver field.
//! Earlier builds wrote local agent settings rows without one.

use raktar_core::{
    ACP_DRIVER_NAME, LOCAL_AGENT_SETTINGS_KIND, decode_stored_provider_settings,
    is_valid_provider_id,
};
use raktar_messages::{VALUE_VERSION, Value, read, write};
use raktar_store::{ErrorKind as StoreErrorKind, ReadModelChange, Store, StoreError};

/// Marker written in `data_migrations` once earlier-version rows have been upgraded.
pub(crate) const PROVIDER_DRIVER_MIGRATION_NAME: &str = "provider-driver-default-v1";
const FIELD_DRIVER: &str = "driver";
const ENCODE_FAILED_MESSAGE: &str = "provider driver migration row encode failed";

pub(crate) fn migrate_provider_drivers(store: &mut Store) -> Result<(), StoreError> {
    if store.data_migration_done(PROVIDER_DRIVER_MIGRATION_NAME)? {
        return Ok(());
    }
    let rows = store.read_model_rows(LOCAL_AGENT_SETTINGS_KIND)?;
    let mut changes = Vec::new();
    for row in rows {
        if !is_valid_provider_id(&row.key) {
            continue;
        }
        let Some(record_text) = add_default_driver(&row.record_text)? else {
            continue;
        };
        changes.push(ReadModelChange::Put {
            kind: LOCAL_AGENT_SETTINGS_KIND.to_string(),
            key: row.key,
            record_text,
            thread_id: None,
            place: None,
        });
    }
    store.apply_data_migration(PROVIDER_DRIVER_MIGRATION_NAME, &[], &changes)?;
    Ok(())
}

fn add_default_driver(record_text: &str) -> Result<Option<String>, StoreError> {
    let Ok(decoded) = read(record_text) else {
        return Ok(None);
    };
    if decoded.value_version != VALUE_VERSION {
        return Ok(None);
    }
    let Value::Record(mut fields) = decoded.value else {
        return Ok(None);
    };
    if fields.iter().any(|(name, _)| name == FIELD_DRIVER) {
        return Ok(None);
    }
    fields.push((
        FIELD_DRIVER.to_string(),
        Value::Text(ACP_DRIVER_NAME.to_string()),
    ));
    let candidate = write(&Value::Record(fields), VALUE_VERSION)
        .map_err(|_| StoreError::new(StoreErrorKind::Io, ENCODE_FAILED_MESSAGE))?;
    // Keep any row that is already rejected for another reason unchanged on disk (spec 15 B161).
    if decode_stored_provider_settings(&candidate).is_err() {
        return Ok(None);
    }
    Ok(Some(candidate))
}
