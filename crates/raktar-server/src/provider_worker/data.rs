use raktar_core::{ApprovalRequestEndReason, ChangedPaths, RequestKind, ToolKind};
use raktar_messages::{FailureItem, TurnStartRequest};
use raktar_provider_acp::CapabilityReport;

pub use raktar_provider_acp::{
    ActivityBody, ActivityItemChange as ProviderActivityItem, ActivityKind, ActivityStatus,
    PlanStep, PlanStepState,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkerStatus {
    Ready,
    Stopped,
    Error,
}

/// Spec 05 Data: provider worker record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderWorkerRecord {
    pub id: String,
    pub configured_provider: String,
    pub driver: String,
    pub status: WorkerStatus,
    pub folder: String,
    pub model: Option<String>,
    pub capability_report: CapabilityReport,
    pub last_error: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConversationStatus {
    Reserved,
    Idle,
    Active,
    Error,
}

/// Spec 05 Data: provider conversation record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderConversationRecord {
    pub id: String,
    pub thread_id: String,
    pub configured_provider: String,
    pub worker_id: Option<String>,
    pub native_conversation_id: Option<String>,
    pub status: ConversationStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderTurnStatus {
    Running,
    Completed,
    Failed,
    Interrupted,
    Cancelled,
}

/// Spec 05 Data: turn record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnRecord {
    pub id: String,
    pub conversation_id: String,
    pub ordinal: u64,
    pub status: ProviderTurnStatus,
    pub started_at: String,
    pub completed_at: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalStatus {
    Pending,
    Resolved,
    Cancelled,
    Expired,
}

/// Pending or ended approval request as the worker records it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalRequestRecord {
    pub request_id: String,
    pub thread_id: String,
    pub worker_id: String,
    pub turn_id: String,
    pub kind: RequestKind,
    pub tool_kind: ToolKind,
    pub prompt: String,
    pub changed_paths: ChangedPaths,
    pub against_paths: ChangedPaths,
    pub readable_paths: Vec<String>,
    pub paths_unknown: bool,
    pub status: ApprovalStatus,
}

/// Plain event published by the provider worker system for tests and callers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderEvent {
    WorkerChanged(ProviderWorkerRecord),
    ConversationChanged(ProviderConversationRecord),
    TurnChanged(TurnRecord),
    Activity {
        thread_id: String,
        conversation_id: String,
        turn_id: String,
        item: ProviderActivityItem,
    },
    ApprovalRequested(ApprovalRequestRecord),
    ApprovalResolved {
        request_id: String,
    },
    ApprovalCancelled {
        request_id: String,
    },
    ApprovalExpired {
        request_id: String,
    },
    TurnEnded {
        thread_id: String,
        conversation_id: String,
        turn_id: String,
        status: ProviderTurnStatus,
        error: Option<FailureItem>,
    },
}

/// Provider results that enter the command task through the bounded inbox.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderInput {
    ConversationOpened {
        thread_id: String,
        run_id: String,
        native_conversation_id: String,
    },
    TurnStarted {
        thread_id: String,
        run_id: String,
        attempt_id: String,
        provider_conversation_id: String,
    },
    Activity {
        thread_id: String,
        run_id: String,
        attempt_id: String,
        turn_id: String,
        item: ProviderActivityItem,
    },
    ApprovalRequested {
        thread_id: String,
        run_id: String,
        request_id: String,
        kind: String,
        detail: String,
        paths_unknown: bool,
        reason: Option<String>,
    },
    ApprovalEnded {
        thread_id: String,
        request_id: String,
        reason: ApprovalRequestEndReason,
    },
    TurnEnded {
        thread_id: String,
        run_id: String,
        attempt_id: String,
        status: ProviderTurnStatus,
    },
    TurnStartFailed {
        run_id: String,
        attempt_id: String,
        error: FailureItem,
    },
}

/// Snapshot of the plain records the provider workers keep.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProviderSnapshot {
    pub workers: Vec<ProviderWorkerRecord>,
    pub conversations: Vec<ProviderConversationRecord>,
    pub turns: Vec<TurnRecord>,
    pub approvals: Vec<ApprovalRequestRecord>,
}

#[derive(Debug, Clone)]
pub(super) struct TurnContext {
    pub request: TurnStartRequest,
    pub turn_id: String,
    pub conversation_id: String,
    pub ordinal: u64,
}
