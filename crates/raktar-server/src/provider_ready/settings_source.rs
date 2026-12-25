//! Load local agent settings and resolve sensitive values for the ready check.

use std::path::Path;

use raktar_core::{
    LOCAL_AGENT_SETTINGS_KIND, LOCAL_PROVIDER_ID, ProviderCheckResult, StoredProviderSettings,
    decode_stored_provider_settings,
};
use raktar_messages::LocalAgentSettings;

use super::config::ReadyCheckConfig;
use super::records::{log_clock_error, log_commit_error, record_input_for};
use crate::command_task::CommandHandle;
use crate::logging::COMPONENT;
use crate::store_task::StoreHandle;
use crate::value_records::read_value_record;

const SETTINGS_FILE_REJECTED_TAG: &str = "settings-file-rejected";
const HASH_A_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const HASH_A_PRIME: u64 = 0x0000_0100_0000_01b3;
const HASH_B_OFFSET: u64 = 0x9e37_79b9_7f4a_7c15;
const HASH_B_PRIME: u64 = 0xbf58_476d_1ce4_e5b9;

#[derive(Clone, PartialEq, Eq)]
pub(super) enum ValueRecordState {
    Absent,
    Present {
        len: usize,
        hash_a: u64,
        hash_b: u64,
    },
    Unreadable,
}

/// Redacted settings paired with digests of sensitive value records.
/// Plaintext secret values are never stored here.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct SettingsFingerprint {
    settings: LocalAgentSettings,
    unavailable_error: Option<String>,
    value_digests: Vec<(String, ValueRecordState)>,
}

impl SettingsFingerprint {
    pub(super) fn enabled(&self) -> bool {
        self.settings.enabled
    }

    pub(super) fn differs_from(&self, enabled: bool, previous: Option<&Self>) -> bool {
        enabled != self.settings.enabled || previous != Some(self)
    }
}

pub(super) async fn load_local_settings(store: &StoreHandle) -> Result<LocalAgentSettings, String> {
    let settings = match load_stored_provider(store).await {
        StoredProviderSettings::Valid(settings) => settings,
        StoredProviderSettings::Unavailable { error, .. } => return Err(error),
    };
    resolve_sensitive_values(store, settings).await
}

pub(super) async fn load_settings_fingerprint(store: &StoreHandle) -> SettingsFingerprint {
    match load_stored_provider(store).await {
        StoredProviderSettings::Valid(settings) => fingerprint_for_settings(store, settings).await,
        StoredProviderSettings::Unavailable { settings, error } => {
            let value_digests = collect_value_digests(store.state_home(), &settings);
            SettingsFingerprint {
                settings,
                unavailable_error: Some(error),
                value_digests,
            }
        }
    }
}

pub(super) async fn fingerprint_for_settings(
    store: &StoreHandle,
    settings: LocalAgentSettings,
) -> SettingsFingerprint {
    let value_digests = collect_value_digests(store.state_home(), &settings);
    SettingsFingerprint {
        settings,
        unavailable_error: None,
        value_digests,
    }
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
                log_clock_error(error.tag());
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
            log_commit_error(error.tag());
        }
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

fn collect_value_digests(
    state_home: &Path,
    settings: &LocalAgentSettings,
) -> Vec<(String, ValueRecordState)> {
    let mut digests = Vec::new();
    for variable in &settings.environment {
        if !variable.sensitive || !variable.redacted {
            continue;
        }
        let state = read_value_state(state_home, &variable.name);
        digests.push((variable.name.clone(), state));
    }
    digests
}

fn read_value_state(state_home: &Path, name: &str) -> ValueRecordState {
    match read_value_record(state_home, LOCAL_PROVIDER_ID, name) {
        Ok(Some(value)) => digest_and_drop(value),
        Ok(None) => ValueRecordState::Absent,
        Err(_) => ValueRecordState::Unreadable,
    }
}

fn digest_and_drop(value: String) -> ValueRecordState {
    let (len, hash_a, hash_b) = {
        let bytes = value.as_bytes();
        (
            bytes.len(),
            hash_bytes(bytes, HASH_A_OFFSET, HASH_A_PRIME),
            hash_bytes(bytes, HASH_B_OFFSET, HASH_B_PRIME),
        )
    };
    drop(value);
    ValueRecordState::Present {
        len,
        hash_a,
        hash_b,
    }
}

fn hash_bytes(bytes: &[u8], offset: u64, prime: u64) -> u64 {
    let mut hash = offset;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(prime);
    }
    hash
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

#[cfg(test)]
mod tests {
    use super::*;

    fn fingerprint(
        settings: LocalAgentSettings,
        value_digests: Vec<(String, ValueRecordState)>,
    ) -> SettingsFingerprint {
        SettingsFingerprint {
            settings,
            unavailable_error: None,
            value_digests,
        }
    }

    #[test]
    fn settings_fingerprint_detects_lagged_updates() {
        let on = fingerprint(LocalAgentSettings::default(), Vec::new());
        let off = fingerprint(
            LocalAgentSettings {
                enabled: false,
                ..LocalAgentSettings::default()
            },
            Vec::new(),
        );
        let other = fingerprint(
            LocalAgentSettings {
                executable: "other".to_string(),
                ..LocalAgentSettings::default()
            },
            Vec::new(),
        );
        assert!(!off.differs_from(false, Some(&off)));
        assert!(on.differs_from(false, Some(&off)));
        assert!(other.differs_from(true, Some(&on)));
        assert!(on.differs_from(true, None));
    }

    #[test]
    fn settings_fingerprint_detects_sensitive_digest_only_updates() {
        let base = LocalAgentSettings::default();
        let first_digest = digest_and_drop("first-secret-value".to_string());
        let same_digest = digest_and_drop("first-secret-value".to_string());
        let second_digest = digest_and_drop("second-secret-value".to_string());
        assert!(first_digest == same_digest);
        assert!(first_digest != second_digest);

        let first = fingerprint(base.clone(), vec![("API_SECRET".to_string(), first_digest)]);
        let second = fingerprint(
            base.clone(),
            vec![("API_SECRET".to_string(), second_digest)],
        );
        let absent = fingerprint(
            base.clone(),
            vec![("API_SECRET".to_string(), ValueRecordState::Absent)],
        );
        let unreadable = fingerprint(
            base,
            vec![("API_SECRET".to_string(), ValueRecordState::Unreadable)],
        );
        assert!(!first.differs_from(true, Some(&first)));
        assert!(second.differs_from(true, Some(&first)));
        assert!(absent.differs_from(true, Some(&first)));
        assert!(unreadable.differs_from(true, Some(&first)));
    }
}
