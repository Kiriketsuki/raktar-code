//! Turn request, event and runtime types.

use std::collections::VecDeque;

use agent_client_protocol::Error as SdkError;
use agent_client_protocol::v1::schema::{PromptResponse, SessionNotification};
use futures::channel::mpsc;

use crate::activity::{ActivityItemChange, ActivityMapper};
use crate::approval::ApprovalRequest;

/// Work style of one turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkStyle {
    Normal,
    PlanOnly,
}

/// Permission mode of one turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PermissionMode {
    AskFirst,
    AcceptEdits,
    RoutineActions,
    Unrestricted,
}

/// Inputs for one turn start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnRequest {
    pub message: String,
    pub model: String,
    pub permission_mode: PermissionMode,
    pub work_style: WorkStyle,
}

/// Turn state values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnStatus {
    Running,
    Completed,
    Failed,
    Interrupted,
    Cancelled,
}

/// End of one turn, with an optional error item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnEnd {
    pub status: TurnStatus,
    pub error_item: Option<ActivityItemChange>,
    /// A cancel of a pending request failed while the turn ended.
    /// The turn keeps its status and the server writes a log line.
    pub pending_cancel_error: Option<crate::AcpError>,
}

/// One plain event in a turn stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TurnEvent {
    Activity(ActivityItemChange),
    ApprovalRequest(ApprovalRequest),
    End(TurnEnd),
}

pub(crate) enum TurnSignal {
    Update {
        notification: Box<SessionNotification>,
        changed_files: Vec<String>,
        raw_plan_all_closed: Option<bool>,
    },
    Approval {
        request: ApprovalRequest,
        call_id: String,
        changed_files: Vec<String>,
    },
    PromptResponse(Result<PromptResponse, SdkError>),
    TransportClosed,
}

pub(crate) struct TurnRuntime {
    pub rx: mpsc::UnboundedReceiver<TurnSignal>,
    pub mapper: ActivityMapper,
    pub stop_requested: bool,
    pub pending_events: VecDeque<TurnEvent>,
    pub prompt_received: bool,
    pub cancelled_wait: Option<crate::timeout::Delay>,
}
