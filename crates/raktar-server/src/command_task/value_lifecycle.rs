//! Value record reconcile and pending scrub work at command system start and stop.
//!
//! Spec 15 B203 to B205.

use raktar_core::LOCAL_AGENT_SETTINGS_KIND;
use raktar_store::Store;

use super::super::logging::COMPONENT;
use super::super::store_task::StoreHandle;
use super::CommandSystemError;

pub(super) fn start_value_records(
    store: &mut Store,
    settings_file_rejected: bool,
) -> Result<(), CommandSystemError> {
    if !settings_file_rejected {
        let rows = store
            .read_model_rows(LOCAL_AGENT_SETTINGS_KIND)
            .map_err(CommandSystemError::Store)?;
        if let Err(error) = crate::value_reconcile::reconcile_rows(store.state_home(), &rows) {
            tracing::warn!(
                component = COMPONENT,
                event = "value_record_reconcile_failed",
                error_tag = error.tag(),
                message = error.message()
            );
        }
    }
    if let Err(error) = store.finish_pending_scrub(crate::sensitive_migration::SCRUB_PENDING_MARKER)
    {
        tracing::warn!(
            component = COMPONENT,
            event = "pending_free_space_scrub_failed",
            error_tag = error.kind().as_str(),
            message = error.message()
        );
    }
    Ok(())
}

pub(super) async fn stop_value_records(store: &StoreHandle) {
    reconcile_value_records(store).await;
    if let Err(error) = store
        .finish_pending_scrub(crate::sensitive_migration::SCRUB_PENDING_MARKER)
        .await
    {
        tracing::warn!(
            component = COMPONENT,
            event = "pending_free_space_scrub_failed",
            error_tag = error.tag(),
            message = error.message()
        );
    }
}

async fn reconcile_value_records(store: &StoreHandle) {
    if store.settings_file_rejected() {
        return;
    }
    let rows = match store.read_model_rows(LOCAL_AGENT_SETTINGS_KIND).await {
        Ok(rows) => rows,
        Err(error) => {
            tracing::warn!(
                component = COMPONENT,
                event = "value_record_reconcile_read_failed",
                error_tag = error.tag(),
                message = error.message()
            );
            return;
        }
    };
    if let Err(error) = crate::value_reconcile::reconcile_rows(store.state_home(), &rows) {
        tracing::warn!(
            component = COMPONENT,
            event = "value_record_reconcile_failed",
            error_tag = error.tag(),
            message = error.message()
        );
    }
}
