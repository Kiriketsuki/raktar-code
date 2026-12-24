//! Plain view data of the environment profile stream and its boundary checks.

use std::fmt;
use std::sync::Arc;

use raktar_client::ProviderRecord;
use raktar_wire::{EnvironmentPart, EnvironmentSnapshot};
use serde::{Deserialize, Deserializer};
use serde_json::Value;

use crate::environment_bindings::{KeyboardBindings, parse_keyboard_bindings};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnvironmentParts {
    pub environment_profile: Arc<Value>,
    pub server_settings: Arc<Value>,
    pub keyboard_bindings: Arc<KeyboardBindings>,
    pub provider_records: Arc<Value>,
    pub local_agent_settings: Arc<Vec<LocalAgentSettings>>,
    pub startup_report: Arc<Option<Value>>,
}

#[derive(Clone, PartialEq, Eq, Deserialize)]
pub struct LocalAgentSettings {
    pub provider_id: String,
    #[serde(default = "default_enabled")]
    pub enabled: bool,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub executable: String,
    #[serde(default)]
    pub arguments: Vec<String>,
    #[serde(default)]
    pub environment_variables: Vec<LocalAgentVariable>,
}

impl fmt::Debug for LocalAgentSettings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LocalAgentSettings")
            .field("provider_id", &self.provider_id)
            .field("enabled", &self.enabled)
            .field("display_name", &self.display_name)
            .field("executable", &self.executable)
            .field("arguments", &self.arguments.len())
            .field("environment_variables", &self.environment_variables)
            .finish()
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct LocalAgentVariable {
    pub name: String,
    pub value: Option<String>,
    pub sensitive: bool,
    pub redacted: bool,
}

impl fmt::Debug for LocalAgentVariable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "LocalAgentVariable {{ name: {:?}, value: {}, sensitive: {}, redacted: {} }}",
            self.name,
            self.value.as_ref().map_or("none", |_| "[redacted]"),
            self.sensitive,
            self.redacted
        )
    }
}

impl<'de> Deserialize<'de> for LocalAgentVariable {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire = LocalAgentVariableWire::deserialize(deserializer)?;
        let value = if wire.sensitive || wire.redacted {
            None
        } else {
            match wire.value {
                Some(Value::String(text)) => Some(text),
                _ => None,
            }
        };
        Ok(Self {
            name: wire.name,
            value,
            sensitive: wire.sensitive,
            redacted: wire.redacted,
        })
    }
}

#[derive(Deserialize)]
struct LocalAgentVariableWire {
    name: String,
    #[serde(default)]
    value: Option<Value>,
    #[serde(default)]
    sensitive: bool,
    #[serde(default)]
    redacted: bool,
}

fn default_enabled() -> bool {
    true
}

pub fn parse_snapshot(snapshot: EnvironmentSnapshot) -> Option<EnvironmentParts> {
    Some(EnvironmentParts {
        environment_profile: Arc::new(require_kind(
            snapshot.environment_profile,
            Value::is_object,
        )?),
        server_settings: Arc::new(require_kind(snapshot.server_settings, Value::is_object)?),
        keyboard_bindings: Arc::new(parse_keyboard_bindings(snapshot.keyboard_bindings)?),
        provider_records: Arc::new(require_kind(snapshot.provider_records, Value::is_array)?),
        local_agent_settings: Arc::new(parse_value(snapshot.local_agent_settings)?),
        startup_report: Arc::new(parse_optional_object(snapshot.startup_report)?),
    })
}

pub fn replace_part(
    parts: &EnvironmentParts,
    part: EnvironmentPart,
    value: Value,
) -> Option<EnvironmentParts> {
    let mut next = parts.clone();
    match part {
        EnvironmentPart::EnvironmentProfile => {
            next.environment_profile = Arc::new(require_kind(value, Value::is_object)?);
        }
        EnvironmentPart::ServerSettings => {
            next.server_settings = Arc::new(require_kind(value, Value::is_object)?);
        }
        EnvironmentPart::KeyboardBindings => {
            next.keyboard_bindings = Arc::new(parse_keyboard_bindings(value)?);
        }
        EnvironmentPart::ProviderRecords => {
            next.provider_records = Arc::new(require_kind(value, Value::is_array)?);
        }
        EnvironmentPart::LocalAgentSettings => {
            next.local_agent_settings = Arc::new(parse_value(value)?);
        }
        EnvironmentPart::StartupReport => {
            next.startup_report = Arc::new(parse_optional_object(Some(value))?);
        }
    }
    Some(next)
}

fn parse_value<T: serde::de::DeserializeOwned>(value: Value) -> Option<T> {
    serde_json::from_value(value).ok()
}

fn require_kind(value: Value, check: fn(&Value) -> bool) -> Option<Value> {
    if check(&value) { Some(value) } else { None }
}

fn parse_optional_object(value: Option<Value>) -> Option<Option<Value>> {
    match value {
        Some(value) if !value.is_null() => Some(Some(require_kind(value, Value::is_object)?)),
        _ => Some(None),
    }
}

/// Parse the provider records part with the one client record type.
pub fn parse_provider_records(value: &Value) -> Vec<ProviderRecord> {
    let Some(records) = value.as_array() else {
        return Vec::new();
    };
    records
        .iter()
        .filter_map(|record| serde_json::from_value::<ProviderRecord>(record.clone()).ok())
        .collect()
}
