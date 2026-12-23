//! Load local agent settings and resolve sensitive values for the ready check.

use raktar_core::{
    LOCAL_AGENT_SETTINGS_KIND, LOCAL_PROVIDER_ID, decode_local_agent_settings,
};
use raktar_messages::LocalAgentSettings;

use crate::logging::COMPONENT;
use crate::store_task::StoreHandle;
use crate::value_records::read_value_record;

pub(super) async fn load_local_settings(
    settings_file_rejected: bool,
    store: &StoreHandle,
) -> Result<LocalAgentSettings, String> {
    if settings_file_rejected {
        return Ok(LocalAgentSettings::default());
    }
    let settings = match store
        .read_model_row(LOCAL_AGENT_SETTINGS_KIND, LOCAL_PROVIDER_ID)
        .await
    {
        Ok(Some(text)) => match decode_local_agent_settings(&text) {
            Ok(settings) => settings,
            Err(_) => {
                log_read_error("settings-file-rejected");
                LocalAgentSettings::default()
            }
        },
        Ok(None) => LocalAgentSettings::default(),
        Err(error) => {
            log_read_error(error.tag());
            LocalAgentSettings::default()
        }
    };
    resolve_sensitive_values(store, settings).await
}

async fn resolve_sensitive_values(
    store: &StoreHandle,
    mut settings: LocalAgentSettings,
) -> Result<LocalAgentSettings, String> {
    let state_home = store.state_home().to_path_buf();
    for variable in &mut settings.environment {
        if !variable.sensitive || !variable.redacted {
            continue;
        }
        // Spec 15 E27: an absent record is empty and keeps the redacted flag.
        // An unreadable record fails detection and names the variable.
        match read_value_record(&state_home, LOCAL_PROVIDER_ID, &variable.name) {
            Ok(Some(value)) => variable.value = value,
            Ok(None) => variable.value = String::new(),
            Err(_) => {
                return Err(format!(
                    "The value record for {} cannot be read.",
                    variable.name
                ));
            }
        }
    }
    Ok(settings)
}

fn log_read_error(tag: &str) {
    tracing::warn!(
        component = COMPONENT,
        event = "provider_settings_read_failed",
        error_tag = tag,
        message = "provider settings read failed"
    );
}
