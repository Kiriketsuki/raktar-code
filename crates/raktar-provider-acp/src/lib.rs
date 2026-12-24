//! ACP provider protocol driver.

use std::time::Duration;

mod activity;
mod approval;
mod capabilities;
mod connection;
mod content;
mod error;
mod limits;
mod models;
mod path_form;
mod raw_paths;
mod read_path;
mod session;
mod state;
mod state_early;
mod timeout;
mod tool_output;
mod turn;
mod turn_control;
mod turn_setup;

pub use activity::{
    ActivityBody, ActivityItemChange, ActivityKind, ActivityStatus, PlanStep, PlanStepState,
};
pub use approval::{
    ApprovalDecision, ApprovalKind, ApprovalRequest, ApprovalToolKind, AutomaticAnswer,
    ChangedPaths, MAX_CHANGED_PATHS,
};
pub use capabilities::{
    ApprovalCapabilities, CapabilityReport, CheckpointCapabilities, ContextCapabilities,
    ConversationCapabilities, EndStatusQuality, IdStrength, IdentityCapabilities,
    PlanningCapabilities, PolicyCapability, SessionCapabilities, StreamingCapabilities,
    SubagentCapabilities, ToolCapabilities, TurnCapabilities,
};
pub use connection::{AcpConnection, AcpOptions, AgentIdentity, InitializeOutcome};
pub use error::{AcpError, AcpErrorDetail};
pub use limits::{
    MAX_ADDRESS_CODE_UNITS, MAX_LINK_DESCRIPTION_CODE_UNITS, MAX_MEDIA_TYPE_CODE_UNITS,
    MAX_MESSAGE_CHUNK_CODE_UNITS, MAX_RESOURCE_TEXT_CODE_UNITS, MAX_TITLE_OR_NAME_CODE_UNITS,
    MAX_UNKNOWN_KIND_CODE_UNITS, cut_utf16, trim_white_space, utf16_length,
};
pub use models::{Model, ModelList};
pub use path_form::path_form_unknown;
pub use session::{
    ConfigChoice, ConfigOption, ConfigOptionKind, SessionMode, SessionModes, SessionStart,
};
pub use tool_output::{
    MAX_TOOL_OUTPUT_BYTES, MAX_TOOL_OUTPUT_CODE_UNITS, TOOL_OUTPUT_END_MARKER,
    TOOL_OUTPUT_TAIL_MARKER,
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
/// Default wait for ACP session close on an orderly close (B105).
pub const SESSION_CLOSE_TIMEOUT: Duration = Duration::from_secs(10);
/// Default wait for a protocol version 1 cancelled stop reason without a stop.
pub const CANCELLED_STOP_WAIT: Duration = Duration::from_secs(3);
/// Maximum bytes in one agent output line, without the line end (B112).
pub const MAX_AGENT_LINE_BYTES: usize = 16 * 1024 * 1024;
