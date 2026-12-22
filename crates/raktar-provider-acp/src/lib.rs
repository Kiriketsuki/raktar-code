//! ACP provider protocol driver.

use std::time::Duration;

mod capabilities;
mod connection;
mod error;
mod models;
mod timeout;

pub use capabilities::{
    ApprovalCapabilities, CapabilityReport, CheckpointCapabilities, ContextCapabilities,
    ConversationCapabilities, EndStatusQuality, IdStrength, IdentityCapabilities,
    PlanningCapabilities, PolicyCapability, SessionCapabilities, StreamingCapabilities,
    SubagentCapabilities, ToolCapabilities, TurnCapabilities,
};
pub use connection::{AcpConnection, AcpOptions, AgentIdentity, InitializeOutcome, SessionStart};
pub use error::AcpError;
pub use models::{Model, ModelList};

/// Default wait for the ACP initialize reply.
pub const INITIALIZE_TIMEOUT: Duration = Duration::from_secs(90);
/// Default wait for the ACP session delete reply.
pub const SESSION_DELETE_TIMEOUT: Duration = Duration::from_secs(5);
