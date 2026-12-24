use raktar_messages::{
    ActionRequest, AttemptRecord, Event, ReadModelChange, RunRecord, ThreadRecord,
};

pub const THREAD_STATUS_IDLE: &str = "idle";
pub const THREAD_STATUS_QUEUED: &str = "queued";
pub const THREAD_STATUS_PREPARING: &str = "preparing";
pub const THREAD_STATUS_STARTING: &str = "starting";
pub const THREAD_STATUS_RUNNING: &str = "running";
pub const THREAD_STATUS_COMPLETED: &str = "completed";
pub const THREAD_STATUS_INTERRUPTED: &str = "interrupted";
pub const THREAD_STATUS_FAILED: &str = "failed";
pub const THREAD_STATUS_CANCELLED: &str = "cancelled";

pub const ATTEMPT_STATUS_PENDING: &str = "pending";
pub const ATTEMPT_STATUS_RUNNING: &str = "running";
pub const ATTEMPT_STATUS_COMPLETED: &str = "completed";
pub const ATTEMPT_STATUS_INTERRUPTED: &str = "interrupted";
pub const ATTEMPT_STATUS_FAILED: &str = "failed";
pub const ATTEMPT_STATUS_CANCELLED: &str = "cancelled";
pub const ATTEMPT_STATUS_SUPERSEDED: &str = "superseded";

pub const ATTEMPT_REASON_INITIAL: &str = "initial";
pub const ATTEMPT_REASON_STEER_RESTART: &str = "steer_restart";
pub const MESSAGE_ROLE_USER: &str = "user";
pub const MESSAGE_ROLE_ASSISTANT: &str = "assistant";
pub const MESSAGE_MAKER_USER: &str = "user";
pub const MESSAGE_MAKER_AGENT: &str = "agent";

pub const THREAD_REACTIVATED_EVENT: &str = "thread.reactivated";
pub const RUN_CREATED_EVENT: &str = "run.created";
pub const RUN_UPDATED_EVENT: &str = "run.updated";
pub const ATTEMPT_CREATED_EVENT: &str = "attempt.created";
pub const ATTEMPT_UPDATED_EVENT: &str = "attempt.updated";
pub const APPROVAL_REQUEST_PENDING_EVENT: &str = "approval_request.pending";
pub const APPROVAL_REQUEST_ENDED_EVENT: &str = "approval_request.ended";

pub const RUN_RECORD_KIND: &str = "run";
pub const ATTEMPT_RECORD_KIND: &str = "attempt";
pub const ACTIVITY_ITEM_RECORD_KIND: &str = "activity_item";
pub const APPROVAL_REQUEST_RECORD_KIND: &str = "approval_request";
pub const PENDING_REQUEST_MARK_RECORD_KIND: &str = "pending_request_mark";
pub const THREAD_CATALOG_RECORD_KIND: &str = "thread_catalog";
pub const ACTIVITY_ITEM_TYPE_MESSAGE: &str = "message";
pub const ACTIVITY_ITEM_TYPE_REASONING: &str = "reasoning";
pub const ACTIVITY_ITEM_TYPE_ERROR: &str = "error";
pub const ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST: &str = "approval_request";
pub const ACTIVITY_ITEM_TYPE_NOTICE: &str = "notice";
pub const NOTICE_MARK_WARNING: &str = "warning";
pub const RESTART_NOTICE_TEXT: &str = "The server restarted before the work was done.";
pub const ACTIVITY_ITEM_STATUS_PENDING: &str = "pending";
pub const ACTIVITY_ITEM_STATUS_RUNNING: &str = "running";
pub const ACTIVITY_ITEM_STATUS_WAITING: &str = "waiting";
pub const ACTIVITY_ITEM_STATUS_COMPLETED: &str = "completed";
pub const ACTIVITY_ITEM_STATUS_FAILED: &str = "failed";
pub const ACTIVITY_ITEM_STATUS_CANCELLED: &str = "cancelled";
pub const ACTIVITY_ITEM_STATUS_INTERRUPTED: &str = "interrupted";

pub const START_TURN_ACTION_KIND: &str = "turn.start";
pub const RELEASE_WORKER_ACTION_KIND: &str = "worker.release";
pub const EMERGENCY_STOP_ACTION_KIND: &str = "thread.emergency_stop";
pub const ANSWER_REQUEST_ACTION_KIND: &str = "request.answer";

pub const MESSAGE_TEXT_MAX_UTF16: usize = 120_000;
pub const FIRST_RUN_ORDINAL: u64 = 1;
pub const FIRST_ATTEMPT_ORDINAL: u64 = 1;
pub const FIRST_ITEM_NUMBER: u64 = 1;
pub const RUN_ORDINAL_STRIDE: u64 = 1 << 32;

/// Outcome values of an emergency stop in spec 13 B25.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmergencyStopOutcome {
    Released,
    Releasing,
    Killed,
}

impl EmergencyStopOutcome {
    /// Wire text of the outcome.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Released => "released",
            Self::Releasing => "releasing",
            Self::Killed => "killed",
        }
    }

    /// Read an outcome from its wire text.
    pub fn from_wire(text: &str) -> Option<Self> {
        match text {
            "released" => Some(Self::Released),
            "releasing" => Some(Self::Releasing),
            "killed" => Some(Self::Killed),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeliveryChoice {
    Automatic,
    Queue,
    Steer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnEndState {
    Completed,
    Failed,
    Interrupted,
    Cancelled,
}

impl TurnEndState {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Completed => THREAD_STATUS_COMPLETED,
            Self::Failed => THREAD_STATUS_FAILED,
            Self::Interrupted => THREAD_STATUS_INTERRUPTED,
            Self::Cancelled => THREAD_STATUS_CANCELLED,
        }
    }

    pub fn attempt_status(&self) -> &'static str {
        match self {
            Self::Completed => ATTEMPT_STATUS_COMPLETED,
            Self::Failed => ATTEMPT_STATUS_FAILED,
            Self::Interrupted => ATTEMPT_STATUS_INTERRUPTED,
            Self::Cancelled => ATTEMPT_STATUS_CANCELLED,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetireBlocker {
    InFlightRun,
    QueuedMessage,
    PendingApprovalRequest,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunError {
    MessageTooLong { units: usize, limit: usize },
    RetireBlocked { blocker: RetireBlocker },
    RunNotFound,
    AttemptNotFound,
    AttemptNotActive,
    InvalidRunState { status: String },
    RequestNotFound,
    RequestEnded,
    RequestUnavailable,
    MessageNotFound,
    MessageIdExists,
    Superseded,
    BlankEditText,
    OrdinalOverflow,
    MalformedStartAction,
    ThreadDeleted,
    SteerStopReached,
    SteerUnavailable,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunReply {
    ThreadCreatedWithFirstMessage {
        thread: Box<ThreadRecord>,
        run: Box<RunRecord>,
        attempt: Box<AttemptRecord>,
    },
    MessageSent {
        thread_id: String,
        message_id: String,
        run_id: String,
    },
    QueuedMessageEdited {
        thread_id: String,
        run_id: String,
    },
    QueuedMessageRemoved {
        thread_id: String,
        run_id: String,
    },
    ThreadStopped {
        run_id: Option<String>,
    },
    ThreadEmergencyStopped {
        outcome: EmergencyStopOutcome,
    },
    RunReady {
        run_id: String,
    },
    TurnStarted {
        run_id: String,
        attempt_id: String,
    },
    TurnEnded {
        run_id: String,
        attempt_id: String,
        status: String,
    },
    TurnStartFailed {
        run_id: String,
        attempt_id: String,
    },
    ActivityItemChanged {
        item_id: String,
    },
    ApprovalRequestPending {
        request_id: String,
    },
    ApprovalRequestEnded {
        request_id: String,
    },
    ApprovalRequestAnswered {
        request_id: String,
    },
    ThreadCapabilitiesUpdated {
        thread_id: String,
    },
    ServerRecovered,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunDecision {
    pub events: Vec<Event>,
    pub read_model_changes: Vec<ReadModelChange>,
    pub queued_actions: Vec<ActionRequest>,
    pub cancelled_action_ids: Vec<String>,
    pub reply: RunReply,
}
