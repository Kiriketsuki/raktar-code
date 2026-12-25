use std::path::Path;

use raktar_core::{
    ACP_DRIVER_NAME, LOCAL_AGENT_SETTINGS_KIND, LOCAL_PROVIDER_ID, StoredProviderSettings,
    decode_stored_provider_settings,
};
use raktar_messages::{ConfiguredProviderRecord, FailureItem, LocalAgentSettings};

use crate::logging::COMPONENT;
use crate::store_task::StoreHandle;
use crate::value_records::read_value_record;

use super::failure;

const TAG_UNKNOWN_PROVIDER: &str = "unknown-provider";
const TAG_PROVIDER_UNAVAILABLE: &str = "provider-unavailable";
const TAG_PROVIDER_DISABLED: &str = "provider-disabled";
const TAG_SETTINGS_FILE_REJECTED: &str = "settings-file-rejected";
const EVENT_PROVIDER_SETTINGS_READ_FAILED: &str = "provider_settings_read_failed";
const MSG_UNKNOWN_PROVIDER: &str = "the configured provider is unknown";
const MSG_PROVIDER_UNAVAILABLE: &str = "the configured provider is unavailable";
const MSG_PROVIDER_DISABLED: &str = "The provider is disabled.";

pub(super) async fn load_provider(
    store: &StoreHandle,
    provider_id: &str,
) -> Result<ConfiguredProviderRecord, FailureItem> {
    if provider_id != LOCAL_PROVIDER_ID {
        return Err(load_other_provider_failure(store, provider_id).await);
    }
    let settings = load_worker_settings(store).await?;
    if !settings.enabled {
        return Err(failure(TAG_PROVIDER_DISABLED, MSG_PROVIDER_DISABLED));
    }
    Ok(ConfiguredProviderRecord {
        id: provider_id.to_string(),
        driver: ACP_DRIVER_NAME.to_string(),
        enabled: settings.enabled,
        executable: settings.executable,
        arguments: settings.arguments,
        environment: settings.environment,
    })
}

async fn load_other_provider_failure(store: &StoreHandle, provider_id: &str) -> FailureItem {
    if store.settings_file_rejected() {
        return failure(TAG_UNKNOWN_PROVIDER, MSG_UNKNOWN_PROVIDER);
    }
    let row = match store
        .read_model_row(LOCAL_AGENT_SETTINGS_KIND, provider_id)
        .await
    {
        Ok(row) => row,
        Err(error) => {
            log_provider_settings_error(error.tag());
            return failure(TAG_PROVIDER_UNAVAILABLE, error.message());
        }
    };
    let Some(text) = row else {
        return failure(TAG_UNKNOWN_PROVIDER, MSG_UNKNOWN_PROVIDER);
    };
    match decode_stored_provider_settings(&text) {
        Ok(StoredProviderSettings::Valid(_)) => failure(TAG_UNKNOWN_PROVIDER, MSG_UNKNOWN_PROVIDER),
        Ok(StoredProviderSettings::Unavailable { settings, .. }) if !settings.enabled => {
            failure(TAG_PROVIDER_DISABLED, MSG_PROVIDER_DISABLED)
        }
        Ok(StoredProviderSettings::Unavailable { error, .. }) => {
            failure(TAG_PROVIDER_UNAVAILABLE, &error)
        }
        Err(_) => {
            log_provider_settings_error(TAG_SETTINGS_FILE_REJECTED);
            failure(TAG_PROVIDER_UNAVAILABLE, MSG_PROVIDER_UNAVAILABLE)
        }
    }
}

async fn load_worker_settings(store: &StoreHandle) -> Result<LocalAgentSettings, FailureItem> {
    if store.settings_file_rejected() {
        return Ok(LocalAgentSettings::default());
    }
    let row = match store
        .read_model_row(LOCAL_AGENT_SETTINGS_KIND, LOCAL_PROVIDER_ID)
        .await
    {
        Ok(row) => row,
        Err(error) => {
            log_provider_settings_error(error.tag());
            return Err(failure(TAG_PROVIDER_UNAVAILABLE, error.message()));
        }
    };
    let mut settings = match row {
        Some(text) => decode_local_worker_row(&text)?,
        None => LocalAgentSettings::default(),
    };
    resolve_sensitive_values(store, &mut settings).await?;
    Ok(settings)
}

fn decode_local_worker_row(text: &str) -> Result<LocalAgentSettings, FailureItem> {
    match decode_stored_provider_settings(text) {
        Ok(StoredProviderSettings::Valid(settings)) => Ok(settings),
        Ok(StoredProviderSettings::Unavailable { settings, .. }) if !settings.enabled => {
            Err(failure(TAG_PROVIDER_DISABLED, MSG_PROVIDER_DISABLED))
        }
        Ok(StoredProviderSettings::Unavailable { error, .. }) => {
            Err(failure(TAG_PROVIDER_UNAVAILABLE, &error))
        }
        Err(_) => {
            log_provider_settings_error(TAG_SETTINGS_FILE_REJECTED);
            Err(failure(TAG_PROVIDER_UNAVAILABLE, MSG_PROVIDER_UNAVAILABLE))
        }
    }
}

fn log_provider_settings_error(tag: &str) {
    tracing::warn!(
        component = COMPONENT,
        event = EVENT_PROVIDER_SETTINGS_READ_FAILED,
        error_tag = tag,
        message = "provider settings read failed"
    );
}

async fn resolve_sensitive_values(
    store: &StoreHandle,
    settings: &mut LocalAgentSettings,
) -> Result<(), FailureItem> {
    let state_home = store.state_home();
    for variable in &mut settings.environment {
        if !variable.sensitive || !variable.redacted {
            continue;
        }
        // Spec 15 E27: an absent record is empty and an unreadable record names the variable.
        match resolve_sensitive_value(state_home, &variable.name).await? {
            Some(value) => variable.value = value,
            None => variable.value = String::new(),
        }
    }
    Ok(())
}

async fn resolve_sensitive_value(
    state_home: &Path,
    variable: &str,
) -> Result<Option<String>, FailureItem> {
    let home = state_home.to_path_buf();
    let name = variable.to_string();
    let joined =
        tokio::task::spawn_blocking(move || read_value_record(&home, LOCAL_PROVIDER_ID, &name))
            .await;
    match joined {
        Ok(Ok(record)) => Ok(record),
        Ok(Err(_)) | Err(_) => {
            let message = format!("The value record for {} cannot be read.", variable);
            Err(failure(TAG_PROVIDER_UNAVAILABLE, &message))
        }
    }
}
