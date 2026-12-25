use crate::messages::{optional, push_optional_text, push_text, required, wrong_kind};
use crate::value::{ErrorKind, FromValue, ToValue, Value, ValueError, record_field};

pub const APPROVAL_REQUEST_STATE_PENDING: &str = "pending";
pub const APPROVAL_REQUEST_STATE_RESOLVED: &str = "resolved";
pub const APPROVAL_REQUEST_STATE_CANCELLED: &str = "cancelled";
pub const APPROVAL_REQUEST_STATE_EXPIRED: &str = "expired";
pub const APPROVAL_ANSWER_STATE_LIVE: &str = "live";
pub const APPROVAL_ANSWER_STATE_UNAVAILABLE: &str = "unavailable";
pub const APPROVAL_DECISION_APPROVE: &str = "approve";
pub const APPROVAL_DECISION_DECLINE: &str = "decline";
pub const REQUEST_KIND_COMMAND: &str = "command";
pub const REQUEST_KIND_FILE_CHANGE: &str = "file change";
pub const REQUEST_KIND_FILE_READ: &str = "file read";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueuedMessage {
    pub message_id: String,
    pub maker: String,
    pub text: String,
    pub created_at: String,
}

impl ToValue for QueuedMessage {
    fn to_value(&self) -> Value {
        let mut fields = Vec::new();
        push_text(&mut fields, "message_id", &self.message_id);
        push_text(&mut fields, "maker", &self.maker);
        push_text(&mut fields, "text", &self.text);
        push_text(&mut fields, "created_at", &self.created_at);
        Value::Record(fields)
    }
}

impl FromValue for QueuedMessage {
    fn from_value(value: Value) -> Result<Self, ValueError> {
        Ok(Self {
            message_id: required(&value, "message_id")?,
            maker: required(&value, "maker")?,
            text: required(&value, "text")?,
            created_at: required(&value, "created_at")?,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunRecord {
    pub run_id: String,
    pub thread_id: String,
    pub ordinal: u64,
    pub user_message_id: String,
    pub status: String,
    pub current_attempt: Option<String>,
    pub provider: String,
    pub model: String,
    pub requested_at: String,
    pub started_at: Option<String>,
    pub completed_at: Option<String>,
    pub on_hold: bool,
    pub steer_when_running: bool,
    pub stop_requested_at: Option<String>,
    pub queued_message: Option<QueuedMessage>,
}

impl ToValue for RunRecord {
    fn to_value(&self) -> Value {
        let mut fields = Vec::new();
        push_text(&mut fields, "run_id", &self.run_id);
        push_text(&mut fields, "thread_id", &self.thread_id);
        fields.push(("ordinal".to_string(), Value::U64(self.ordinal)));
        push_text(&mut fields, "user_message_id", &self.user_message_id);
        push_text(&mut fields, "status", &self.status);
        push_optional_text(&mut fields, "current_attempt", &self.current_attempt);
        push_text(&mut fields, "provider", &self.provider);
        push_text(&mut fields, "model", &self.model);
        push_text(&mut fields, "requested_at", &self.requested_at);
        push_optional_text(&mut fields, "started_at", &self.started_at);
        push_optional_text(&mut fields, "completed_at", &self.completed_at);
        if self.on_hold {
            fields.push(("on_hold".to_string(), Value::Bool(true)));
        }
        if self.steer_when_running {
            fields.push(("steer_when_running".to_string(), Value::Bool(true)));
        }
        push_optional_text(&mut fields, "stop_requested_at", &self.stop_requested_at);
        if let Some(queued) = &self.queued_message {
            fields.push(("queued_message".to_string(), queued.to_value()));
        }
        Value::Record(fields)
    }
}

impl FromValue for RunRecord {
    fn from_value(value: Value) -> Result<Self, ValueError> {
        Ok(Self {
            run_id: required(&value, "run_id")?,
            thread_id: required(&value, "thread_id")?,
            ordinal: required(&value, "ordinal")?,
            user_message_id: required(&value, "user_message_id")?,
            status: required(&value, "status")?,
            current_attempt: optional(&value, "current_attempt")?,
            provider: required(&value, "provider")?,
            model: required(&value, "model")?,
            requested_at: required(&value, "requested_at")?,
            started_at: optional(&value, "started_at")?,
            completed_at: optional(&value, "completed_at")?,
            on_hold: optional_flag(&value, "on_hold")?,
            steer_when_running: optional_flag(&value, "steer_when_running")?,
            stop_requested_at: optional(&value, "stop_requested_at")?,
            queued_message: optional(&value, "queued_message")?,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttemptRecord {
    pub attempt_id: String,
    pub run_id: String,
    pub ordinal: u64,
    pub status: String,
    pub reason: String,
    pub provider_conversation_id: String,
    pub started_at: Option<String>,
    pub completed_at: Option<String>,
}

impl ToValue for AttemptRecord {
    fn to_value(&self) -> Value {
        let mut fields = Vec::new();
        push_text(&mut fields, "attempt_id", &self.attempt_id);
        push_text(&mut fields, "run_id", &self.run_id);
        fields.push(("ordinal".to_string(), Value::U64(self.ordinal)));
        push_text(&mut fields, "status", &self.status);
        push_text(&mut fields, "reason", &self.reason);
        push_text(
            &mut fields,
            "provider_conversation_id",
            &self.provider_conversation_id,
        );
        push_optional_text(&mut fields, "started_at", &self.started_at);
        push_optional_text(&mut fields, "completed_at", &self.completed_at);
        Value::Record(fields)
    }
}

impl FromValue for AttemptRecord {
    fn from_value(value: Value) -> Result<Self, ValueError> {
        Ok(Self {
            attempt_id: required(&value, "attempt_id")?,
            run_id: required(&value, "run_id")?,
            ordinal: required(&value, "ordinal")?,
            status: required(&value, "status")?,
            reason: required(&value, "reason")?,
            provider_conversation_id: required(&value, "provider_conversation_id")?,
            started_at: optional(&value, "started_at")?,
            completed_at: optional(&value, "completed_at")?,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingRequestSummary {
    pub request_id: String,
    pub kind: String,
    pub created_at: String,
}

impl ToValue for PendingRequestSummary {
    fn to_value(&self) -> Value {
        let mut fields = Vec::new();
        push_text(&mut fields, "request_id", &self.request_id);
        push_text(&mut fields, "kind", &self.kind);
        push_text(&mut fields, "created_at", &self.created_at);
        Value::Record(fields)
    }
}

impl FromValue for PendingRequestSummary {
    fn from_value(value: Value) -> Result<Self, ValueError> {
        Ok(Self {
            request_id: required(&value, "request_id")?,
            kind: required(&value, "kind")?,
            created_at: required(&value, "created_at")?,
        })
    }
}

/// Spec 12 Data: full approval request record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalRequestRecord {
    pub request_id: String,
    pub kind: String,
    pub state: String,
    pub approval_decision: Option<String>,
    pub answer_state: String,
    pub reason: Option<String>,
    pub created_at: String,
    pub resolved_at: Option<String>,
}

impl ToValue for ApprovalRequestRecord {
    fn to_value(&self) -> Value {
        let mut fields = Vec::new();
        push_text(&mut fields, "request_id", &self.request_id);
        push_text(&mut fields, "kind", &self.kind);
        push_text(&mut fields, "state", &self.state);
        push_optional_text(&mut fields, "approval_decision", &self.approval_decision);
        push_text(&mut fields, "answer_state", &self.answer_state);
        push_optional_text(&mut fields, "reason", &self.reason);
        push_text(&mut fields, "created_at", &self.created_at);
        push_optional_text(&mut fields, "resolved_at", &self.resolved_at);
        Value::Record(fields)
    }
}

impl FromValue for ApprovalRequestRecord {
    fn from_value(value: Value) -> Result<Self, ValueError> {
        let state = optional(&value, "state")?
            .unwrap_or_else(|| APPROVAL_REQUEST_STATE_PENDING.to_string());
        let answer_state = optional(&value, "answer_state")?
            .unwrap_or_else(|| APPROVAL_ANSWER_STATE_LIVE.to_string());
        Ok(Self {
            request_id: required(&value, "request_id")?,
            kind: required(&value, "kind")?,
            state,
            approval_decision: optional(&value, "approval_decision")?,
            answer_state,
            reason: optional(&value, "reason")?,
            created_at: required(&value, "created_at")?,
            resolved_at: optional(&value, "resolved_at")?,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalRequestOutcome {
    Resolved,
    Cancelled,
    Expired,
}

impl ApprovalRequestOutcome {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Resolved => "resolved",
            Self::Cancelled => "cancelled",
            Self::Expired => "expired",
        }
    }
}

impl ToValue for ApprovalRequestOutcome {
    fn to_value(&self) -> Value {
        Value::Text(self.as_str().to_string())
    }
}

impl FromValue for ApprovalRequestOutcome {
    fn from_value(value: Value) -> Result<Self, ValueError> {
        match value {
            Value::Text(text) => match text.as_str() {
                "resolved" => Ok(Self::Resolved),
                "cancelled" => Ok(Self::Cancelled),
                "expired" => Ok(Self::Expired),
                _ => Err(ValueError::new(ErrorKind::UnknownTag)),
            },
            _ => Err(wrong_kind()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalRequestEnd {
    pub request_id: String,
    pub outcome: ApprovalRequestOutcome,
    pub approval_decision: Option<String>,
}

impl ToValue for ApprovalRequestEnd {
    fn to_value(&self) -> Value {
        let mut fields = Vec::new();
        push_text(&mut fields, "request_id", &self.request_id);
        fields.push(("outcome".to_string(), self.outcome.to_value()));
        push_optional_text(&mut fields, "approval_decision", &self.approval_decision);
        Value::Record(fields)
    }
}

impl FromValue for ApprovalRequestEnd {
    fn from_value(value: Value) -> Result<Self, ValueError> {
        Ok(Self {
            request_id: required(&value, "request_id")?,
            outcome: required(&value, "outcome")?,
            approval_decision: optional(&value, "approval_decision")?,
        })
    }
}

fn optional_flag(value: &Value, name: &str) -> Result<bool, ValueError> {
    match record_field(value, name) {
        Ok(field) => bool::from_value(field.clone()),
        Err(error) if error.kind == ErrorKind::MissingField => Ok(false),
        Err(error) => Err(error),
    }
}
