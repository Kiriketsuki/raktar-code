//! Load local agent settings and resolve sensitive values for the ready check.

use raktar_core::{
    LOCAL_AGENT_SETTINGS_KIND, LOCAL_PROVIDER_ID, StoredProviderSettings,
    decode_stored_provider_settings,
};
use raktar_messages::LocalAgentSettings;

use crate::logging::COMPONENT;
use crate::store_task::StoreHandle;
use crate::value_records::read_value_record;

pub(super) async fn load_local_settings(store: &StoreHandle) -> Result<LocalAgentSettings, String> {
    let settings = match load_stored_provider(store).await {
        StoredProviderSettings::Valid(settings) => settings,
        StoredProviderSettings::Unavailable { error, .. } => return Err(error),
    };
    resolve_sensitive_values(store, settings).await
}

pub(super) async fn load_local_enabled(store: &StoreHandle) -> bool {
    load_stored_provider(store).await.settings().enabled
}

/// Spec 05 B159 and spec 15 B170: collect other configured providers marked unavailable.
pub(super) async fn load_other_unavailable_providers(
    store: &StoreHandle,
) -> Vec<(String, bool, String)> {
    if store.settings_file_rejected() {
        return Vec::new();
    }
    let mut rows = match store.read_model_rows(LOCAL_AGENT_SETTINGS_KIND).await {
        Ok(rows) => rows,
        Err(error) => {
            log_read_error(error.tag());
            return Vec::new();
        }
    };
    rows.sort_by(|left, right| left.key.cmp(&right.key));
    let mut unavailable = Vec::new();
    for row in rows {
        if row.key == LOCAL_PROVIDER_ID {
            continue;
        }
        if let Ok(StoredProviderSettings::Unavailable { settings, error }) =
            decode_stored_provider_settings(&row.record_text)
        {
            unavailable.push((row.key, settings.enabled, error));
        }
    }
    unavailable
}

async fn load_stored_provider(store: &StoreHandle) -> StoredProviderSettings {
    if store.settings_file_rejected() {
        return StoredProviderSettings::Valid(LocalAgentSettings::default());
    }
    match store
        .read_model_row(LOCAL_AGENT_SETTINGS_KIND, LOCAL_PROVIDER_ID)
        .await
    {
        Ok(Some(text)) => match decode_stored_provider_settings(&text) {
            Ok(decoded) => decoded,
            Err(_) => {
                log_read_error("settings-file-rejected");
                StoredProviderSettings::Valid(LocalAgentSettings::default())
            }
        },
        Ok(None) => StoredProviderSettings::Valid(LocalAgentSettings::default()),
        Err(error) => {
            log_read_error(error.tag());
            StoredProviderSettings::Valid(LocalAgentSettings::default())
        }
    }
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
