use serde::{Deserialize, Serialize};

pub const READY_STATE: &str = "ready";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadinessReport {
    pub protocol_version: u32,
    pub state: String,
}

impl ReadinessReport {
    pub fn ready() -> Self {
        Self {
            protocol_version: crate::PROTOCOL_VERSION,
            state: READY_STATE.to_string(),
        }
    }

    pub fn to_line(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(self)
    }
}
