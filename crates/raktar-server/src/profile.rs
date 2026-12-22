use std::collections::BTreeMap;
use std::path::Path;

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

/// Build the profile with the display name that the running server holds.
pub fn build_environment_profile_with_display_name(
    state_home: &Path,
    display_name: Option<&str>,
) -> Result<EnvironmentProfile, IdentityError> {
    let environment_identity = read_environment_identity(state_home)?;
    let migration_head = read_migration_head(state_home);
    Ok(build_profile_from_parts(
        environment_identity,
        display_name,
        migration_head,
    ))
}

pub(crate) fn build_profile_from_parts(
    environment_identity: String,
    display_name: Option<&str>,
    migration_head: Option<i64>,
) -> EnvironmentProfile {
    let display_name = match display_name {
        Some(name) if !name.is_empty() => name.to_string(),
        _ => machine_label(),
    };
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

fn read_migration_head(state_home: &Path) -> Option<i64> {
    let database_path = state_home::database_path(state_home);
    let store = Store::open(database_path).ok()?;
    Some(store.schema_version())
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
