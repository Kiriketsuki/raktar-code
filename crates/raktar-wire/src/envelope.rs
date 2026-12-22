//! Envelope value and the wire version rule.

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::error::WireFailure;

/// Envelope version supported by this wire contract.
pub const WIRE_VERSION: u32 = 1;
/// URL path prefix for major version one.
pub const VERSION_PATH_PREFIX: &str = "/v1/";

/// Message kind in the envelope.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum EnvelopeKind {
    Command,
    Reply,
    Error,
    Subscribe,
    Unsubscribe,
    Snapshot,
    Update,
    Marker,
}

/// One wire message envelope. `payload` is always a JSON object.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Envelope {
    pub version: u32,
    pub kind: EnvelopeKind,
    #[serde(deserialize_with = "deserialize_required_id")]
    pub id: Option<String>,
    pub name: String,
    pub payload: Value,
}

impl Envelope {
    /// Build a version one envelope with an object payload.
    pub fn new(
        kind: EnvelopeKind,
        id: Option<String>,
        name: impl Into<String>,
        payload: Value,
    ) -> Result<Self, WireFailure> {
        let envelope = Self {
            version: WIRE_VERSION,
            kind,
            id,
            name: name.into(),
            payload,
        };
        envelope.validate()?;
        Ok(envelope)
    }

    /// Check the version and the payload shape before encoding or use.
    pub fn validate(&self) -> Result<(), WireFailure> {
        if self.version != WIRE_VERSION {
            return Err(WireFailure::VersionUnsupported);
        }
        if !self.payload.is_object() {
            return Err(WireFailure::InvalidEnvelope);
        }
        Ok(())
    }
}

fn deserialize_required_id<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: Deserializer<'de>,
{
    Option::<String>::deserialize(deserializer)
}
