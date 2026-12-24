#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing,
        clippy::arithmetic_side_effects
    )
)]

//! # Message codec
//!
//! This crate defines the core value model and its versioned text form.
//! It uses only the Rust standard library.
//!
//! ## Text grammar
//!
//! One document holds one value and two version numbers.
//! The header carries the format version and the value version.
//! The text is UTF-8 and holds no raw line break.
//! Every value is compact and holds no whitespace.
//!
//! ```text
//! document        = "rkm" format-version " " value-version " " value
//! format-version  = "1"
//! value-version   = digit { digit }
//! value           = bool / signed / unsigned / text / list / record / variant
//! bool            = "true" / "false"
//! signed          = "i" [ "-" ] digit { digit }
//! unsigned        = "u" digit { digit }
//! text            = '"' { text-char / escape } '"'
//! text-char       = any scalar except '"', "\", control characters, U+2028 and U+2029
//! escape          = "\" ( '"' / "\" / "n" / "r" / "t" / "u{" hex "}" )
//! hex             = one to six hexadecimal digits
//! list            = "[" [ value { "," value } ] "]"
//! record          = "{" [ field { "," field } ] "}"
//! field           = text ":" value
//! variant         = "(" text ":" value ")"
//! ```
//!
//! The format version is one and the value version is an unsigned 64-bit integer.
//! Signed and unsigned values use the ranges of i64 and u64.
//! A record field name is unique.
//! The writer uses `\n`, `\r` and `\t` short escapes and `\u{...}` for other control characters and line separators.
//! The reader accepts either case in a hex escape.
//! The nesting limit is 64 lists, records and variants.

mod activity;
mod capability;
mod catalog;
mod codec;
mod conversation;
mod local_agent;
mod messages;
mod project;
mod provider;
mod provider_engine;
mod run;
mod startup_report;
mod thread;
mod value;

pub use activity::{ActivityItemChanged, ActivityItemRecord};
pub use capability::{
    ApprovalCapabilities, CapabilityReport, CheckpointCapabilities, ContextCapabilities,
    ConversationCapabilities, EndStatusQuality, IdStrength, IdentityCapabilities,
    PlanningCapabilities, PolicyCapability, SessionCapabilities, StreamingCapabilities,
    SubagentCapabilities, ThreadCapabilitiesRecord, ToolCapabilities, TurnCapabilities,
};
pub use catalog::{PresentedRunSummary, ThreadCatalogSummary};
pub use codec::{Decoded, FORMAT_VERSION, MAX_DEPTH, read, read_bytes, write};
pub use conversation::ThreadConversationRecord;
pub use local_agent::{LocalAgentEnvironmentVariable, LocalAgentSettings, LocalAgentSettingsSaved};
pub use messages::{
    ActionRequest, ActionStatus, ActionTimes, CommandRecordResult, CommandStatus, CommitBatch,
    Event, MessageError, ReadModelChange, VALUE_VERSION, from_text, to_text,
};
pub use project::ProjectRecord;
pub use provider::{
    ModelEntry, ProviderRecord, ProviderRecordChanged, ProviderStatus, SignInStatus,
};
pub use provider_engine::{
    ApprovalDecision, ConfiguredProviderRecord, FailureItem, PermissionMode, RequestAnswer,
    RequestAnswerReply, TurnStartReply, TurnStartRequest, TurnStopReply, TurnStopRequest,
    WorkStyle,
};
pub use run::{
    APPROVAL_ANSWER_STATE_LIVE, APPROVAL_ANSWER_STATE_UNAVAILABLE, APPROVAL_DECISION_APPROVE,
    APPROVAL_DECISION_DECLINE, APPROVAL_REQUEST_STATE_CANCELLED, APPROVAL_REQUEST_STATE_EXPIRED,
    APPROVAL_REQUEST_STATE_PENDING, APPROVAL_REQUEST_STATE_RESOLVED, ApprovalRequestEnd,
    ApprovalRequestOutcome, ApprovalRequestRecord, AttemptRecord, PendingRequestSummary,
    QueuedMessage, REQUEST_KIND_COMMAND, REQUEST_KIND_FILE_CHANGE, REQUEST_KIND_FILE_READ,
    RunRecord,
};
pub use startup_report::StartupReportRecord;
pub use thread::ThreadRecord;
pub use value::{
    ErrorKind, FromValue, ReadError, ToValue, Value, ValueError, WriteError, record_field,
    variant_payload,
};
