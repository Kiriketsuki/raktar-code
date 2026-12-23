//! One-time rebuild of thread catalog summary rows for an older store.

use raktar_core::{DecisionState, thread_catalog_changes};
use raktar_messages::ReadModelChange as MessageReadModelChange;
use raktar_store::{
    ErrorKind as StoreErrorKind, ReadModelChange as StoreReadModelChange, Store, StoreError,
};

pub(crate) const THREAD_CATALOG_MIGRATION_NAME: &str = "thread-catalog-row-v1";
const MIGRATION_ENCODE_MESSAGE: &str = "thread catalog migration change is out of range";
const MIGRATION_FAILED_MESSAGE: &str = "thread catalog migration change could not be encoded";

pub(crate) fn migrate_thread_catalog(
    store: &mut Store,
    state: &DecisionState,
) -> Result<(), StoreError> {
    if store.data_migration_done(THREAD_CATALOG_MIGRATION_NAME)? {
        return Ok(());
    }
    let changes = thread_catalog_changes(state)
        .map_err(|_| StoreError::new(StoreErrorKind::Io, MIGRATION_FAILED_MESSAGE))?;
    let store_changes = convert_changes(&changes)?;
    store.apply_data_migration(THREAD_CATALOG_MIGRATION_NAME, &[], &store_changes)?;
    Ok(())
}

fn convert_changes(
    changes: &[MessageReadModelChange],
) -> Result<Vec<StoreReadModelChange>, StoreError> {
    let mut converted = Vec::with_capacity(changes.len());
    for change in changes {
        converted.push(convert_change(change)?);
    }
    Ok(converted)
}

fn convert_change(change: &MessageReadModelChange) -> Result<StoreReadModelChange, StoreError> {
    match change {
        MessageReadModelChange::Put {
            kind,
            key,
            record_text,
            thread_id,
            place,
        } => {
            let place = place
                .map(i64::try_from)
                .transpose()
                .map_err(|_| StoreError::new(StoreErrorKind::Io, MIGRATION_ENCODE_MESSAGE))?;
            Ok(StoreReadModelChange::Put {
                kind: kind.clone(),
                key: key.clone(),
                record_text: record_text.clone(),
                thread_id: thread_id.clone(),
                place,
            })
        }
        MessageReadModelChange::Delete { kind, key } => Ok(StoreReadModelChange::Delete {
            kind: kind.clone(),
            key: key.clone(),
        }),
    }
}
