use std::collections::BTreeMap;
use std::path::Path;

use raktar_core::{
    DISPLAY_NAME_KEY, DISPLAY_NAME_LIMIT, ENVIRONMENT_SETTING_KIND, trim_white_space, utf16_length,
};
use raktar_messages::{VALUE_VERSION, Value, read, record_field};
use raktar_store::Store;
use serde::Serialize;

use crate::identity::{IdentityError, read_environment_identity};
use crate::state_home;

const DEFAULT_DISPLAY_NAME: &str = "Raktar Code";
const MACHINE_NAME_VARS: &[&str] = &["COMPUTERNAME", "HOSTNAME"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EnvironmentProfile {
    pub environment_identity: String,
    pub display_name: String,
    pub platform: Platform,
    pub server_version: String,
    pub protocol_version: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub migration_head: Option<i64>,
    pub capabilities: BTreeMap<String, serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Platform {
    pub os: String,
    pub architecture: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub machine_kind: Option<String>,
}

/// Build the current environment profile from stored identity and settings.
pub fn build_environment_profile(state_home: &Path) -> Result<EnvironmentProfile, IdentityError> {
    let environment_identity = read_environment_identity(state_home)?;
    let (display_name, migration_head) = read_storage_settings(state_home);
    let display_name = match display_name {
        Some(name) => name,
        None => machine_label(),
    };
    Ok(build_profile(
        environment_identity,
        display_name,
        migration_head,
    ))
}

/// Build the profile with the display name that the running server holds.
pub fn build_environment_profile_with_display_name(
    state_home: &Path,
    display_name: Option<&str>,
) -> Result<EnvironmentProfile, IdentityError> {
    let environment_identity = read_environment_identity(state_home)?;
    let (_, migration_head) = read_storage_settings(state_home);
    let display_name = match display_name {
        Some(name) if !name.is_empty() => name.to_string(),
        _ => machine_label(),
    };
    Ok(build_profile(
        environment_identity,
        display_name,
        migration_head,
    ))
}

fn build_profile(
    environment_identity: String,
    display_name: String,
    migration_head: Option<i64>,
) -> EnvironmentProfile {
    EnvironmentProfile {
        environment_identity,
        display_name,
        platform: current_platform(),
        server_version: env!("CARGO_PKG_VERSION").to_string(),
        protocol_version: crate::PROTOCOL_VERSION,
        migration_head,
        capabilities: BTreeMap::new(),
    }
}

fn read_storage_settings(state_home: &Path) -> (Option<String>, Option<i64>) {
    let database_path = state_home::database_path(state_home);
    let Ok(store) = Store::open(database_path) else {
        return (None, None);
    };
    let migration_head = Some(store.schema_version());
    let display_name = match store.read_model_row(ENVIRONMENT_SETTING_KIND, DISPLAY_NAME_KEY) {
        Ok(Some(record_text)) => decode_display_name(&record_text),
        Ok(None) | Err(_) => None,
    };
    (display_name, migration_head)
}

fn decode_display_name(record_text: &str) -> Option<String> {
    let decoded = read(record_text).ok()?;
    if decoded.value_version != VALUE_VERSION {
        return None;
    }
    let field = record_field(&decoded.value, "display_name").ok()?;
    let Value::Text(name) = field else {
        return None;
    };
    let trimmed = trim_white_space(name);
    let valid = !trimmed.is_empty() && utf16_length(trimmed) <= DISPLAY_NAME_LIMIT;
    if valid {
        Some(trimmed.to_string())
    } else {
        None
    }
}

fn machine_label() -> String {
    for &name in MACHINE_NAME_VARS {
        if let Ok(value) = std::env::var(name) {
            let trimmed = value.trim();
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
    }
    DEFAULT_DISPLAY_NAME.to_string()
}

fn current_platform() -> Platform {
    Platform {
        os: std::env::consts::OS.to_string(),
        architecture: std::env::consts::ARCH.to_string(),
        machine_kind: None,
    }
}
