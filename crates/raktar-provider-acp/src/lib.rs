//! ACP provider protocol driver.

use std::time::Duration;

mod activity;
mod approval;
mod capabilities;
mod connection;
mod error;
mod models;
mod read_path;
mod session;
mod state;
mod timeout;
mod turn;
mod turn_control;
mod turn_setup;

pub use activity::{
    ActivityBody, ActivityItemChange, ActivityKind, ActivityStatus, PlanStep, PlanStepState,
};
pub use approval::{ApprovalDecision, ApprovalKind, ApprovalRequest};
pub use capabilities::{
    ApprovalCapabilities, CapabilityReport, CheckpointCapabilities, ContextCapabilities,
    ConversationCapabilities, EndStatusQuality, IdStrength, IdentityCapabilities,
    PlanningCapabilities, PolicyCapability, SessionCapabilities, StreamingCapabilities,
    SubagentCapabilities, ToolCapabilities, TurnCapabilities,
};
pub use connection::{AcpConnection, AcpOptions, AgentIdentity, InitializeOutcome};
pub use error::AcpError;
pub use models::{Model, ModelList};
pub use session::{
    ConfigChoice, ConfigOption, ConfigOptionKind, SessionMode, SessionModes, SessionStart,
};
pub use turn::{PermissionMode, TurnEnd, TurnEvent, TurnRequest, TurnStatus, WorkStyle};

/// Default wait for the ACP initialize reply.
pub const INITIALIZE_TIMEOUT: Duration = Duration::from_secs(90);
/// Default wait for the ACP session new reply.
pub const SESSION_NEW_TIMEOUT: Duration = Duration::from_secs(90);
/// Default wait for the ACP session load reply.
pub const SESSION_LOAD_TIMEOUT: Duration = Duration::from_secs(90);
/// Default wait for the ACP session resume reply.
pub const SESSION_RESUME_TIMEOUT: Duration = Duration::from_secs(90);
/// Default wait for the ACP session delete reply.
pub const SESSION_DELETE_TIMEOUT: Duration = Duration::from_secs(5);
/// Default wait for a stop to be confirmed.
pub const STOP_CONFIRMATION_TIMEOUT: Duration = Duration::from_secs(10);
/// Default wait for a protocol version 1 cancelled stop reason without a stop.
pub const CANCELLED_STOP_WAIT: Duration = Duration::from_secs(3);
/// Maximum bytes in one agent output line, without the line end (B112).
pub const MAX_AGENT_LINE_BYTES: usize = 16 * 1024 * 1024;
