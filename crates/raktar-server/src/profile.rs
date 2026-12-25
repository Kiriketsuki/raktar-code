use std::collections::BTreeMap;
use std::path::Path;
#[cfg(feature = "test-support")]
use std::path::PathBuf;
use std::sync::OnceLock;
#[cfg(feature = "test-support")]
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(feature = "test-support")]
use std::sync::{Arc, Mutex};

use raktar_store::Store;
use serde::Serialize;

use crate::identity::{IdentityError, read_environment_identity};
#[cfg(feature = "test-support")]
use crate::machine_name::MachineNameLookup;
use crate::machine_name::{SystemMachineNameLookup, resolve_machine_name};
use crate::state_home;

static CACHED_MACHINE_NAME: OnceLock<String> = OnceLock::new();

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

/// Resolve and store the host machine name once using the server start folder.
pub(crate) fn initialize_machine_name(start_folder: &Path) {
    CACHED_MACHINE_NAME.get_or_init(|| {
        let lookup = SystemMachineNameLookup::new(Some(start_folder.to_path_buf()));
        resolve_machine_name(&lookup)
    });
}

/// Build the profile with the display name that the running server holds.
pub fn build_environment_profile_with_display_name(
    state_home: &Path,
    display_name: Option<&str>,
) -> Result<EnvironmentProfile, IdentityError> {
    let environment_identity = read_environment_identity(state_home)?;
    let migration_head = read_migration_head(state_home);
    let machine_name = machine_name_for_state_home(state_home);
    Ok(build_profile_with_machine_name(
        environment_identity,
        display_name,
        migration_head,
        machine_name,
    ))
}

pub(crate) fn build_profile_from_parts(
    state_home: &Path,
    environment_identity: String,
    display_name: Option<&str>,
    migration_head: Option<i64>,
) -> EnvironmentProfile {
    build_profile_with_machine_name(
        environment_identity,
        display_name,
        migration_head,
        machine_name_for_state_home(state_home),
    )
}

fn build_profile_with_machine_name(
    environment_identity: String,
    display_name: Option<&str>,
    migration_head: Option<i64>,
    machine_name: String,
) -> EnvironmentProfile {
    let display_name = display_name
        .map(raktar_core::trim_white_space)
        .filter(|name| !name.is_empty())
        .map(str::to_string)
        .unwrap_or(machine_name);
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

fn cached_machine_name() -> String {
    CACHED_MACHINE_NAME
        .get_or_init(|| {
            let lookup = SystemMachineNameLookup::current();
            resolve_machine_name(&lookup)
        })
        .clone()
}

#[cfg(not(feature = "test-support"))]
fn machine_name_for_state_home(_state_home: &Path) -> String {
    cached_machine_name()
}

#[cfg(feature = "test-support")]
fn machine_name_for_state_home(state_home: &Path) -> String {
    if let Some(lookup) = test_machine_name_override(state_home) {
        return resolve_machine_name(lookup.as_ref());
    }
    cached_machine_name()
}

fn current_platform() -> Platform {
    Platform {
        os: std::env::consts::OS.to_string(),
        architecture: std::env::consts::ARCH.to_string(),
        machine_kind: None,
    }
}

#[cfg(feature = "test-support")]
struct OverrideEntry {
    token: u64,
    lookup: Arc<dyn MachineNameLookup>,
}

#[cfg(feature = "test-support")]
fn override_table() -> &'static Mutex<BTreeMap<PathBuf, OverrideEntry>> {
    static OVERRIDES: OnceLock<Mutex<BTreeMap<PathBuf, OverrideEntry>>> = OnceLock::new();
    OVERRIDES.get_or_init(|| Mutex::new(BTreeMap::new()))
}

#[cfg(feature = "test-support")]
fn next_override_token() -> u64 {
    static NEXT_TOKEN: AtomicU64 = AtomicU64::new(1);
    NEXT_TOKEN.fetch_add(1, Ordering::Relaxed)
}

#[cfg(feature = "test-support")]
fn test_machine_name_override(state_home: &Path) -> Option<Arc<dyn MachineNameLookup>> {
    let guard = match override_table().lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    guard.get(state_home).map(|entry| Arc::clone(&entry.lookup))
}

#[cfg(feature = "test-support")]
fn remove_machine_name_override(state_home: &Path, token: u64) {
    let mut guard = match override_table().lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    if guard
        .get(state_home)
        .is_some_and(|entry| entry.token == token)
    {
        guard.remove(state_home);
    }
}

/// Scoped test override for the machine name lookup of one state home.
#[cfg(feature = "test-support")]
pub struct MachineNameOverrideGuard {
    state_home: PathBuf,
    token: u64,
}

#[cfg(feature = "test-support")]
impl Drop for MachineNameOverrideGuard {
    fn drop(&mut self) {
        remove_machine_name_override(&self.state_home, self.token);
    }
}

/// Replace the machine name lookup for one state home until the guard drops.
#[cfg(feature = "test-support")]
pub fn install_machine_name_override(
    state_home: &Path,
    lookup: Arc<dyn MachineNameLookup>,
) -> MachineNameOverrideGuard {
    let token = next_override_token();
    let key = state_home.to_path_buf();
    let mut guard = match override_table().lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    guard.insert(key.clone(), OverrideEntry { token, lookup });
    MachineNameOverrideGuard {
        state_home: key,
        token,
    }
}
