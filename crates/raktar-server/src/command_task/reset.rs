//! Server settings reset side effects around the committed reset event.

use raktar_core::{
    Decision, ENVIRONMENT_SETTING_KIND, LOCAL_AGENT_SETTINGS_KIND, SETTINGS_FILE_RESET_EVENT,
};
use raktar_messages::ReadModelChange;

use super::super::logging::COMPONENT;
use super::system::CommandContext;
use super::types::CommandError;

const SETTINGS_FILE_RESET_LOG_EVENT: &str = "settings_file_reset";
const SETTINGS_FILE_RESET_LOG_MESSAGE: &str = "settings file reset to defaults";

pub(super) fn is_reset_decision(decision: &Decision) -> bool {
    decision
        .events
        .iter()
        .any(|event| event.event_type == SETTINGS_FILE_RESET_EVENT)
}

/// Spec 15 B178 and B179: take every settings file record out of use in one commit.
pub(super) async fn add_reset_read_model_changes(
    context: &CommandContext,
    decision: &mut Decision,
) -> Result<(), CommandError> {
    for kind in [ENVIRONMENT_SETTING_KIND, LOCAL_AGENT_SETTINGS_KIND] {
        let rows = context
            .store
            .read_model_rows(kind)
            .await
            .map_err(CommandError::Store)?;
        for row in rows {
            decision.read_model_changes.push(ReadModelChange::Delete {
                kind: row.kind,
                key: row.key,
            });
        }
    }
    Ok(())
}

/// Spec 15 B181 and B188: the reset takes effect at once and logs one safe line.
pub(super) fn finish_accepted_reset(context: &CommandContext) {
    context.store.mark_settings_file_accepted();
    if let Err(error) = crate::value_records::delete_all_value_records(context.store.state_home()) {
        tracing::warn!(
            component = COMPONENT,
            event = "value_record_reset_delete_failed",
            environment_identity = context.environment_id.as_str(),
            error_tag = error.tag(),
            message = error.message()
        );
    }
    tracing::info!(
        component = COMPONENT,
        event = SETTINGS_FILE_RESET_LOG_EVENT,
        environment_identity = context.environment_id.as_str(),
        message = SETTINGS_FILE_RESET_LOG_MESSAGE
    );
}
