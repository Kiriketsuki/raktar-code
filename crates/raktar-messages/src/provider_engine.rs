use crate::local_agent::LocalAgentEnvironmentVariable;
use crate::messages::{push_optional_text, push_text, required};
use crate::value::{FromValue, ToValue, Value, ValueError, record_field, variant_payload};

/// Permission mode of one provider turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionMode {
    AskFirst,
    AcceptEdits,
    RoutineActions,
    Unrestricted,
}

/// Work style of one provider turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkStyle {
    Normal,
    PlanOnly,
}

/// Answer of a person to an approval request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalDecision {
    Approve,
    Decline,
}

impl ToValue for PermissionMode {
    fn to_value(&self) -> Value {
        let text = match self {
            Self::AskFirst => "ask-first",
            Self::AcceptEdits => "accept-edits",
            Self::RoutineActions => "routine-actions",
            Self::Unrestricted => "unrestricted",
        };
        Value::Text(text.to_string())
    }
}

impl FromValue for PermissionMode {
    fn from_value(value: Value) -> Result<Self, ValueError> {
        match value {
            Value::Text(text) => match text.as_str() {
                "ask-first" => Ok(Self::AskFirst),
                "accept-edits" => Ok(Self::AcceptEdits),
                "routine-actions" => Ok(Self::RoutineActions),
                "unrestricted" => Ok(Self::Unrestricted),
                _ => Err(ValueError::new(crate::ErrorKind::UnknownTag)),
            },
            _ => Err(ValueError::new(crate::ErrorKind::WrongKind)),
        }
    }
}

impl ToValue for WorkStyle {
    fn to_value(&self) -> Value {
        let text = match self {
            Self::Normal => "normal",
            Self::PlanOnly => "plan-only",
        };
        Value::Text(text.to_string())
    }
}

impl FromValue for WorkStyle {
    fn from_value(value: Value) -> Result<Self, ValueError> {
        match value {
            Value::Text(text) => match text.as_str() {
                "normal" => Ok(Self::Normal),
                "plan-only" => Ok(Self::PlanOnly),
                _ => Err(ValueError::new(crate::ErrorKind::UnknownTag)),
            },
            _ => Err(ValueError::new(crate::ErrorKind::WrongKind)),
        }
    }
}

impl ToValue for ApprovalDecision {
    fn to_value(&self) -> Value {
        let text = match self {
            Self::Approve => "approve",
            Self::Decline => "decline",
        };
        Value::Text(text.to_string())
    }
}

impl FromValue for ApprovalDecision {
    fn from_value(value: Value) -> Result<Self, ValueError> {
        match value {
            Value::Text(text) => match text.as_str() {
                "approve" => Ok(Self::Approve),
                "decline" => Ok(Self::Decline),
                _ => Err(ValueError::new(crate::ErrorKind::UnknownTag)),
            },
            _ => Err(ValueError::new(crate::ErrorKind::WrongKind)),
        }
    }
}

/// Safe failure item of a provider exchange.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FailureItem {
    pub tag: String,
    pub code: Option<String>,
    pub message: String,
}

impl ToValue for FailureItem {
    fn to_value(&self) -> Value {
        let mut fields = Vec::new();
        push_text(&mut fields, "tag", &self.tag);
        push_optional_text(&mut fields, "code", &self.code);
        push_text(&mut fields, "message", &self.message);
        Value::Record(fields)
    }
}

impl FromValue for FailureItem {
    fn from_value(value: Value) -> Result<Self, ValueError> {
        Ok(Self {
            tag: required(&value, "tag")?,
            code: optional(&value, "code")?,
            message: required(&value, "message")?,
        })
    }
}

fn optional<T: FromValue>(value: &Value, name: &str) -> Result<Option<T>, ValueError> {
    match record_field(value, name) {
        Ok(field) => T::from_value(field.clone()).map(Some),
        Err(error) if error.kind == crate::ErrorKind::MissingField => Ok(None),
        Err(error) => Err(error),
    }
}

/// Configured provider as the provider engine reads it (spec 05 B1, B2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfiguredProviderRecord {
    pub id: String,
    pub driver: String,
    pub enabled: bool,
    pub executable: String,
    pub arguments: Vec<String>,
    pub environment: Vec<LocalAgentEnvironmentVariable>,
}

/// Turn start exchange: orchestration core to provider engine (spec 05 Messages).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnStartRequest {
    pub thread_id: String,
    pub run_id: String,
    pub attempt_id: String,
    pub configured_provider: String,
    pub user_message: String,
    pub model: String,
    pub permission_mode: PermissionMode,
    pub work_style: WorkStyle,
    pub folder: String,
}

/// Reply of the turn start exchange.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TurnStartReply {
    Accepted {
        turn_id: String,
        conversation_id: String,
    },
    Failed {
        error: FailureItem,
    },
}

/// Turn stop exchange: orchestration core to provider engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnStopRequest {
    pub thread_id: String,
    pub conversation_id: String,
    pub turn_id: String,
}

/// Reply of the turn stop exchange (spec 05 E5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TurnStopReply {
    Stopped,
    Failed { error: FailureItem },
}

/// Request answer exchange: orchestration core to provider engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestAnswer {
    pub request_id: String,
    pub decision: ApprovalDecision,
}

/// Reply of the request answer exchange (spec 05 E10).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RequestAnswerReply {
    Answered,
    Failed { error: FailureItem },
}

impl ToValue for TurnStartRequest {
    fn to_value(&self) -> Value {
        let mut fields = Vec::new();
        push_text(&mut fields, "thread_id", &self.thread_id);
        push_text(&mut fields, "run_id", &self.run_id);
        push_text(&mut fields, "attempt_id", &self.attempt_id);
        push_text(
            &mut fields,
            "configured_provider",
            &self.configured_provider,
        );
        push_text(&mut fields, "user_message", &self.user_message);
        push_text(&mut fields, "model", &self.model);
        fields.push((
            "permission_mode".to_string(),
            self.permission_mode.to_value(),
        ));
        fields.push(("work_style".to_string(), self.work_style.to_value()));
        push_text(&mut fields, "folder", &self.folder);
        Value::Record(fields)
    }
}

impl FromValue for TurnStartRequest {
    fn from_value(value: Value) -> Result<Self, ValueError> {
        Ok(Self {
            thread_id: required(&value, "thread_id")?,
            run_id: required(&value, "run_id")?,
            attempt_id: required(&value, "attempt_id")?,
            configured_provider: required(&value, "configured_provider")?,
            user_message: required(&value, "user_message")?,
            model: required(&value, "model")?,
            permission_mode: required(&value, "permission_mode")?,
            work_style: required(&value, "work_style")?,
            folder: required(&value, "folder")?,
        })
    }
}

impl ToValue for TurnStartReply {
    fn to_value(&self) -> Value {
        let mut fields = Vec::new();
        match self {
            Self::Accepted {
                turn_id,
                conversation_id,
            } => {
                push_text(&mut fields, "outcome", "accepted");
                push_text(&mut fields, "turn_id", turn_id);
                push_text(&mut fields, "conversation_id", conversation_id);
            }
            Self::Failed { error } => {
                push_text(&mut fields, "outcome", "failed");
                fields.push(("error".to_string(), error.to_value()));
            }
        }
        Value::Record(fields)
    }
}

impl FromValue for TurnStartReply {
    fn from_value(value: Value) -> Result<Self, ValueError> {
        let outcome: String = required(&value, "outcome")?;
        match outcome.as_str() {
            "accepted" => Ok(Self::Accepted {
                turn_id: required(&value, "turn_id")?,
                conversation_id: required(&value, "conversation_id")?,
            }),
            "failed" => Ok(Self::Failed {
                error: required(&value, "error")?,
            }),
            _ => Err(ValueError::new(crate::ErrorKind::UnknownTag)),
        }
    }
}

impl ToValue for TurnStopRequest {
    fn to_value(&self) -> Value {
        let mut fields = Vec::new();
        push_text(&mut fields, "thread_id", &self.thread_id);
        push_text(&mut fields, "conversation_id", &self.conversation_id);
        push_text(&mut fields, "turn_id", &self.turn_id);
        Value::Record(fields)
    }
}

impl FromValue for TurnStopRequest {
    fn from_value(value: Value) -> Result<Self, ValueError> {
        Ok(Self {
            thread_id: required(&value, "thread_id")?,
            conversation_id: required(&value, "conversation_id")?,
            turn_id: required(&value, "turn_id")?,
        })
    }
}

impl ToValue for TurnStopReply {
    fn to_value(&self) -> Value {
        match self {
            Self::Stopped => Value::Variant {
                tag: "stopped".to_string(),
                value: Box::new(Value::Record(Vec::new())),
            },
            Self::Failed { error } => Value::Variant {
                tag: "failed".to_string(),
                value: Box::new(error.to_value()),
            },
        }
    }
}

impl FromValue for TurnStopReply {
    fn from_value(value: Value) -> Result<Self, ValueError> {
        let tag = match &value {
            Value::Variant { tag, .. } => tag.as_str(),
            _ => return Err(ValueError::new(crate::ErrorKind::WrongKind)),
        };
        match tag {
            "stopped" => Ok(Self::Stopped),
            "failed" => Ok(Self::Failed {
                error: FailureItem::from_value(variant_payload(&value, "failed")?.clone())?,
            }),
            _ => Err(ValueError::new(crate::ErrorKind::UnknownTag)),
        }
    }
}

impl ToValue for RequestAnswer {
    fn to_value(&self) -> Value {
        let mut fields = Vec::new();
        push_text(&mut fields, "request_id", &self.request_id);
        fields.push(("decision".to_string(), self.decision.to_value()));
        Value::Record(fields)
    }
}

impl FromValue for RequestAnswer {
    fn from_value(value: Value) -> Result<Self, ValueError> {
        Ok(Self {
            request_id: required(&value, "request_id")?,
            decision: required(&value, "decision")?,
        })
    }
}

impl ToValue for RequestAnswerReply {
    fn to_value(&self) -> Value {
        let mut fields = Vec::new();
        match self {
            Self::Answered => push_text(&mut fields, "outcome", "answered"),
            Self::Failed { error } => {
                push_text(&mut fields, "outcome", "failed");
                fields.push(("error".to_string(), error.to_value()));
            }
        }
        Value::Record(fields)
    }
}

impl FromValue for RequestAnswerReply {
    fn from_value(value: Value) -> Result<Self, ValueError> {
        let outcome: String = required(&value, "outcome")?;
        match outcome.as_str() {
            "answered" => Ok(Self::Answered),
            "failed" => Ok(Self::Failed {
                error: required(&value, "error")?,
            }),
            _ => Err(ValueError::new(crate::ErrorKind::UnknownTag)),
        }
    }
}
