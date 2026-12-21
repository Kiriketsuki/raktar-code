//! Session start and connection pass records.

use serde::{Deserialize, Serialize};

use crate::secrets::{ConnectionPass, SessionToken, StartupToken};
use crate::timestamp::Timestamp;

/// Payload of the session start request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionStartRequest {
    pub startup_token: StartupToken,
}

/// Reply payload of a successful session start.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionStartReply {
    pub session_token: SessionToken,
    pub scopes: Vec<String>,
    pub expires_at: Timestamp,
}

/// Reply payload of a connection pass request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PassReply {
    pub pass: ConnectionPass,
    pub expires_at: Timestamp,
}
