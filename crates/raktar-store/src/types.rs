use std::time::Duration;

const DEFAULT_BUSY_TIMEOUT_SECONDS: u64 = 5;
const DEFAULT_BUSY_TIMEOUT: Duration = Duration::from_secs(DEFAULT_BUSY_TIMEOUT_SECONDS);

/// Construction options for a store connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreOptions {
    /// Time to wait for a database lock held elsewhere. Default is five seconds.
    pub busy_timeout: Duration,
}
impl Default for StoreOptions {
    fn default() -> Self {
        Self {
            busy_timeout: DEFAULT_BUSY_TIMEOUT,
        }
    }
}
/// Kind of target that owns a repeat-safe command record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TargetKind {
    Project,
    Thread,
}
impl TargetKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Project => "project",
            Self::Thread => "thread",
        }
    }
    pub(crate) fn parse(value: &str) -> Option<Self> {
        match value {
            "project" => Some(Self::Project),
            "thread" => Some(Self::Thread),
            _ => None,
        }
    }
}
/// Final status of a repeat-safe command record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CommandStatus {
    Accepted,
    Rejected,
}
impl CommandStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Accepted => "accepted",
            Self::Rejected => "rejected",
        }
    }
    pub(crate) fn parse(value: &str) -> Option<Self> {
        match value {
            "accepted" => Some(Self::Accepted),
            "rejected" => Some(Self::Rejected),
            _ => None,
        }
    }
}
/// One event to append in a commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewEvent {
    pub event_id: String,
    pub stream: String,
    pub stream_position: i64,
    pub event_type: String,
    pub occurred_at: i64,
    pub run_id: Option<String>,
    pub turn_step_id: Option<String>,
    pub payload: String,
    pub schema_version: i64,
}
/// One event with its assigned sequence number.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredEvent {
    pub seq: i64,
    pub event_id: String,
    pub command_id: Option<String>,
    pub stream: String,
    pub stream_position: i64,
    pub event_type: String,
    pub occurred_at: i64,
    pub run_id: Option<String>,
    pub turn_step_id: Option<String>,
    pub payload: String,
    pub schema_version: i64,
}
/// One event stream and its highest stored stream position.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamPosition {
    pub stream: String,
    pub stream_position: u64,
}
/// One thread and the highest read model place in one run group.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadPlace {
    pub thread_id: String,
    pub place: u64,
}
/// Plain read model change applied in a commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadModelChange {
    Put {
        kind: String,
        key: String,
        record_text: String,
        thread_id: Option<String>,
        place: Option<i64>,
    },
    Delete {
        kind: String,
        key: String,
    },
}
/// Stored repeat-safe command record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandRecord {
    pub command_id: String,
    pub target_kind: TargetKind,
    pub target: String,
    pub command_name: String,
    pub accepted_at: i64,
    pub status: CommandStatus,
    pub outcome_sequence: i64,
    pub error: Option<String>,
    pub reply_text: Option<String>,
}
/// One commit request for a command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitRequest {
    pub command_id: String,
    pub target_kind: TargetKind,
    pub target: String,
    /// Event stream of the target. Used when the command writes no event.
    pub target_stream: String,
    pub command_name: String,
    pub accepted_at: i64,
    pub status: CommandStatus,
    pub error: Option<String>,
    pub reply_text: Option<String>,
    pub events: Vec<NewEvent>,
    pub read_model_changes: Vec<ReadModelChange>,
    pub queued_actions: Vec<crate::ActionRecord>,
}
/// Reply of one commit call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitResult {
    pub command_record: CommandRecord,
    pub outcome_sequence: i64,
    pub events: Vec<StoredEvent>,
    pub repeat: bool,
    pub queued_actions: Vec<crate::ActionRecord>,
}
/// Filter for an event range read. `start` is exclusive and `end` is inclusive.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EventFilter {
    /// Read events with a sequence greater than this value.
    pub start: i64,
    /// Optional inclusive upper sequence bound.
    pub end: Option<i64>,
    /// Optional event stream filter. Pass a thread stream for a thread read.
    pub stream: Option<String>,
    pub event_type: Option<String>,
    pub command_id: Option<String>,
    pub limit: Option<u32>,
}
/// One read model row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadModelRow {
    pub kind: String,
    pub key: String,
    pub record_text: String,
    pub thread_id: Option<String>,
    pub place: Option<i64>,
}
/// One stored text edit allowed by spec 03 B45.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoredEdit {
    EventPayload {
        seq: i64,
        payload: String,
    },
    CommandReply {
        command_id: String,
        reply_text: String,
    },
}

/// One read model row and the projection position from one store read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadModelRowSnapshot {
    pub row: Option<ReadModelRow>,
    pub position: i64,
}

/// Read model rows of some kinds and the latest event sequence from one store read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadModelRowsSnapshot {
    pub rows: Vec<ReadModelRow>,
    pub latest_sequence: i64,
}

/// Ordered read model rows of one thread and the projection position.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadModelThreadRowsSnapshot {
    pub rows: Vec<ReadModelRow>,
    pub position: i64,
}

/// One thread row, all parts of that thread and the projection position from one read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadModelThreadSnapshot {
    pub row: Option<ReadModelRow>,
    pub parts: Vec<ReadModelRow>,
    pub position: i64,
}
