//! Load local agent settings and resolve sensitive values for the ready check.

use raktar_core::{
    LOCAL_AGENT_SETTINGS_KIND, LOCAL_PROVIDER_ID, ProviderCheckResult, RecordProviderCheck,
    StoredProviderSettings, decode_stored_provider_settings,
};
use raktar_messages::LocalAgentSettings;
use uuid::Uuid;

use crate::command_task::CommandHandle;
use crate::logging::COMPONENT;
use crate::store_task::StoreHandle;
use crate::timestamp::ServerTime;
use crate::value_records::read_value_record;

use super::config::ReadyCheckConfig;

const SETTINGS_FILE_REJECTED_TAG: &str = "settings-file-rejected";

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

/// Spec 05 B159 and spec 15 B170: record unavailable status for non-local configured providers.
pub(super) async fn commit_other_unavailable_providers(
    config: &ReadyCheckConfig,
    commands: &CommandHandle,
    store: &StoreHandle,
) {
    for (provider_id, enabled, message) in load_other_unavailable_providers(store).await {
        let time = match config.clock.now() {
            Ok(time) => time,
            Err(error) => {
                super::log_clock_error(error.tag());
                return;
            }
        };
        let result = if enabled {
            ProviderCheckResult::DetectionError { message }
        } else {
            ProviderCheckResult::Disabled
        };
        let input = record_input_for(&provider_id, &time, result);
        if let Err(error) = commands.record_provider_check(input).await {
            super::log_commit_error(error.tag());
        }
    }
}

pub(super) fn record_input_for(
    provider_id: &str,
    time: &ServerTime,
    result: ProviderCheckResult,
) -> RecordProviderCheck {
    RecordProviderCheck {
        command_id: Uuid::new_v4().to_string(),
        event_id: Uuid::new_v4().to_string(),
        stream: String::new(),
        occurred_at: time.timestamp.clone(),
        provider_id: provider_id.to_string(),
        checked_at: time.timestamp.clone(),
        result,
    }
}

async fn load_other_unavailable_providers(store: &StoreHandle) -> Vec<(String, bool, String)> {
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
        match decode_stored_provider_settings(&row.record_text) {
            Ok(StoredProviderSettings::Valid(_)) => {}
            Ok(StoredProviderSettings::Unavailable { settings, error }) => {
                unavailable.push((row.key, settings.enabled, error));
            }
            Err(_) => log_read_error(SETTINGS_FILE_REJECTED_TAG),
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
                log_read_error(SETTINGS_FILE_REJECTED_TAG);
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
