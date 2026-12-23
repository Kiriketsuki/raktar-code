//! Catalog and thread stream records from the wire protocol spec.

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::timestamp::Timestamp;

/// Stream name of the environment profile stream.
pub const ENVIRONMENT_STREAM: &str = "environment";

/// Part names of the environment profile stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EnvironmentPart {
    EnvironmentProfile,
    ServerSettings,
    KeyboardBindings,
    ProviderRecords,
    LocalAgentSettings,
    StartupReport,
}

/// Environment profile snapshot record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EnvironmentSnapshot {
    pub environment_profile: Value,
    pub server_settings: Value,
    pub keyboard_bindings: Value,
    pub provider_records: Value,
    pub local_agent_settings: Value,
    #[serde(default)]
    pub startup_report: Option<Value>,
}

impl EnvironmentSnapshot {
    pub fn environment_identity(&self) -> Option<&str> {
        self.environment_profile
            .get("environment_identity")
            .and_then(Value::as_str)
    }
}

/// One environment profile update: the part name and its new value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EnvironmentUpdate {
    pub part: EnvironmentPart,
    pub value: Value,
}

/// Catalog snapshot record. `retired_threads` is present and empty in Slice 1.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CatalogSnapshot {
    pub cursor: u64,
    pub projects: Vec<Value>,
    pub threads: Vec<Value>,
    pub retired_threads: Vec<Value>,
}

/// Catalog location named by a catalog change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CatalogLocation {
    Active,
    Retired,
    Archived,
}

/// One catalog update record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CatalogUpdate {
    pub cursor: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change: Option<CatalogChange>,
}

/// Change inside a catalog update. Domain records stay flexible values.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CatalogChange {
    #[serde(rename = "type")]
    pub change_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub location: Option<CatalogLocation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub record: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
}

/// Thread snapshot record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ThreadSnapshot {
    pub cursor: u64,
    pub projection: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub older_page_token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub has_older_items: Option<bool>,
}

/// One thread update record. It carries one event or one text chunk.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ThreadUpdate {
    pub cursor: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_chunk: Option<TextChunk>,
}

/// Kind of target that a text chunk updates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextChunkTargetKind {
    Message,
    ActivityItem,
    Plan,
}

/// Streamed text chunk with optional target update timestamps.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextChunk {
    pub target_kind: TextChunkTargetKind,
    pub target_id: String,
    pub offset: u64,
    pub chunk: String,
    pub recorded_at: Timestamp,
    #[serde(rename = "final", default, skip_serializing_if = "Option::is_none")]
    pub is_final: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<Timestamp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pair_updated_at: Option<Timestamp>,
}

/// Reply record of one thread history page.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HistoryPageReply {
    pub items: Vec<Value>,
    #[serde(deserialize_with = "deserialize_required_nullable_string")]
    pub next_cursor: Option<String>,
    pub has_older_items: bool,
}

/// Completion marker record. A catalog marker after a replay carries a cursor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Marker {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<u64>,
}

/// Optional payload fields of a subscribe message.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SubscribeRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream_text: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wait_for_marker: Option<bool>,
}

fn deserialize_required_nullable_string<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: Deserializer<'de>,
{
    Option::<String>::deserialize(deserializer)
}
