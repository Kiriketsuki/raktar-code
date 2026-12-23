use crate::codec::{read, write};
use crate::value::{
    ErrorKind, FromValue, ReadError, ToValue, Value, ValueError, WriteError, record_field,
    variant_payload,
};

pub const VALUE_VERSION: u64 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageError {
    Write(WriteError),
    Read(ReadError),
    Value(ValueError),
    UnsupportedValueVersion { found: u64, expected: u64 },
}

pub fn to_text<T: ToValue>(value: &T) -> Result<String, WriteError> {
    write(&value.to_value(), VALUE_VERSION)
}

pub fn from_text<T: FromValue>(text: &str) -> Result<T, MessageError> {
    let decoded = read(text).map_err(MessageError::Read)?;
    if decoded.value_version != VALUE_VERSION {
        return Err(MessageError::UnsupportedValueVersion {
            found: decoded.value_version,
            expected: VALUE_VERSION,
        });
    }
    T::from_value(decoded.value).map_err(MessageError::Value)
}

pub(crate) fn wrong_kind() -> ValueError {
    ValueError::new(ErrorKind::WrongKind)
}

pub(crate) fn required<T: FromValue>(value: &Value, name: &str) -> Result<T, ValueError> {
    T::from_value(record_field(value, name)?.clone())
}

pub(crate) fn optional<T: FromValue>(value: &Value, name: &str) -> Result<Option<T>, ValueError> {
    match record_field(value, name) {
        Ok(field) => T::from_value(field.clone()).map(Some),
        Err(error) if error.kind == ErrorKind::MissingField => Ok(None),
        Err(error) => Err(error),
    }
}

pub(crate) fn push_text(fields: &mut Vec<(String, Value)>, name: &str, text: &str) {
    fields.push((name.to_string(), Value::Text(text.to_string())));
}

pub(crate) fn push_optional_text(
    fields: &mut Vec<(String, Value)>,
    name: &str,
    text: &Option<String>,
) {
    if let Some(inner) = text {
        push_text(fields, name, inner);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub event_sequence: u64,
    pub event_id: String,
    pub command_id: Option<String>,
    pub stream: String,
    pub stream_position: u64,
    pub event_type: String,
    pub occurred_at: String,
    pub run_id: Option<String>,
    pub turn_step_id: Option<String>,
    pub payload: Value,
}

impl ToValue for Event {
    fn to_value(&self) -> Value {
        let mut fields = Vec::new();
        fields.push((
            "event_sequence".to_string(),
            Value::U64(self.event_sequence),
        ));
        push_text(&mut fields, "event_id", &self.event_id);
        push_optional_text(&mut fields, "command_id", &self.command_id);
        push_text(&mut fields, "stream", &self.stream);
        fields.push((
            "stream_position".to_string(),
            Value::U64(self.stream_position),
        ));
        push_text(&mut fields, "type", &self.event_type);
        push_text(&mut fields, "occurred_at", &self.occurred_at);
        push_optional_text(&mut fields, "run_id", &self.run_id);
        push_optional_text(&mut fields, "turn_step_id", &self.turn_step_id);
        fields.push(("payload".to_string(), self.payload.clone()));
        Value::Record(fields)
    }
}

impl FromValue for Event {
    fn from_value(value: Value) -> Result<Self, ValueError> {
        let payload = record_field(&value, "payload")?.clone();
        Ok(Self {
            event_sequence: required(&value, "event_sequence")?,
            event_id: required(&value, "event_id")?,
            command_id: optional(&value, "command_id")?,
            stream: required(&value, "stream")?,
            stream_position: required(&value, "stream_position")?,
            event_type: required(&value, "type")?,
            occurred_at: required(&value, "occurred_at")?,
            run_id: optional(&value, "run_id")?,
            turn_step_id: optional(&value, "turn_step_id")?,
            payload,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadModelChange {
    Put {
        kind: String,
        key: String,
        record_text: String,
        thread_id: Option<String>,
        place: Option<u64>,
    },
    Delete {
        kind: String,
        key: String,
    },
}

impl ToValue for ReadModelChange {
    fn to_value(&self) -> Value {
        match self {
            Self::Put {
                kind,
                key,
                record_text,
                thread_id,
                place,
            } => {
                let mut fields = Vec::new();
                push_text(&mut fields, "kind", kind);
                push_text(&mut fields, "key", key);
                push_text(&mut fields, "record_text", record_text);
                push_optional_text(&mut fields, "thread_id", thread_id);
                if let Some(value) = place {
                    fields.push(("place".to_string(), Value::U64(*value)));
                }
                Value::Variant {
                    tag: "put".to_string(),
                    value: Box::new(Value::Record(fields)),
                }
            }
            Self::Delete { kind, key } => {
                let mut fields = Vec::new();
                push_text(&mut fields, "kind", kind);
                push_text(&mut fields, "key", key);
                Value::Variant {
                    tag: "delete".to_string(),
                    value: Box::new(Value::Record(fields)),
                }
            }
        }
    }
}

impl FromValue for ReadModelChange {
    fn from_value(value: Value) -> Result<Self, ValueError> {
        let tag = match &value {
            Value::Variant { tag, .. } => tag.as_str(),
            _ => return Err(wrong_kind()),
        };
        match tag {
            "put" => {
                let payload = variant_payload(&value, "put")?;
                Ok(Self::Put {
                    kind: required(payload, "kind")?,
                    key: required(payload, "key")?,
                    record_text: required(payload, "record_text")?,
                    thread_id: optional(payload, "thread_id")?,
                    place: optional(payload, "place")?,
                })
            }
            "delete" => {
                let payload = variant_payload(&value, "delete")?;
                Ok(Self::Delete {
                    kind: required(payload, "kind")?,
                    key: required(payload, "key")?,
                })
            }
            _ => Err(ValueError::new(ErrorKind::UnknownTag)),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionStatus {
    Pending,
    Running,
    Succeeded,
    Failed,
    Cancelled,
}

impl ToValue for ActionStatus {
    fn to_value(&self) -> Value {
        let text = match self {
            Self::Pending => "pending",
            Self::Running => "running",
            Self::Succeeded => "succeeded",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        };
        Value::Text(text.to_string())
    }
}

impl FromValue for ActionStatus {
    fn from_value(value: Value) -> Result<Self, ValueError> {
        match value {
            Value::Text(text) => match text.as_str() {
                "pending" => Ok(Self::Pending),
                "running" => Ok(Self::Running),
                "succeeded" => Ok(Self::Succeeded),
                "failed" => Ok(Self::Failed),
                "cancelled" => Ok(Self::Cancelled),
                _ => Err(ValueError::new(ErrorKind::UnknownTag)),
            },
            _ => Err(wrong_kind()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionTimes {
    pub created_at: String,
    pub updated_at: String,
    pub completed_at: Option<String>,
}

impl ToValue for ActionTimes {
    fn to_value(&self) -> Value {
        let mut fields = Vec::new();
        push_text(&mut fields, "created_at", &self.created_at);
        push_text(&mut fields, "updated_at", &self.updated_at);
        push_optional_text(&mut fields, "completed_at", &self.completed_at);
        Value::Record(fields)
    }
}

impl FromValue for ActionTimes {
    fn from_value(value: Value) -> Result<Self, ValueError> {
        Ok(Self {
            created_at: required(&value, "created_at")?,
            updated_at: required(&value, "updated_at")?,
            completed_at: optional(&value, "completed_at")?,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionRequest {
    pub action_id: String,
    pub command_id: String,
    pub thread_id: String,
    pub kind: String,
    pub request_body: Value,
    pub status: ActionStatus,
    pub attempt_count: u64,
    pub available_at: String,
    pub owner: Option<String>,
    pub times: ActionTimes,
    pub last_error: Option<String>,
}

impl ToValue for ActionRequest {
    fn to_value(&self) -> Value {
        let mut fields = Vec::new();
        push_text(&mut fields, "action_id", &self.action_id);
        push_text(&mut fields, "command_id", &self.command_id);
        push_text(&mut fields, "thread_id", &self.thread_id);
        push_text(&mut fields, "kind", &self.kind);
        fields.push(("request_body".to_string(), self.request_body.clone()));
        fields.push(("status".to_string(), self.status.to_value()));
        fields.push(("attempt_count".to_string(), Value::U64(self.attempt_count)));
        push_text(&mut fields, "available_at", &self.available_at);
        push_optional_text(&mut fields, "owner", &self.owner);
        fields.push(("times".to_string(), self.times.to_value()));
        push_optional_text(&mut fields, "last_error", &self.last_error);
        Value::Record(fields)
    }
}

impl FromValue for ActionRequest {
    fn from_value(value: Value) -> Result<Self, ValueError> {
        let request_body = record_field(&value, "request_body")?.clone();
        Ok(Self {
            action_id: required(&value, "action_id")?,
            command_id: required(&value, "command_id")?,
            thread_id: required(&value, "thread_id")?,
            kind: required(&value, "kind")?,
            request_body,
            status: required(&value, "status")?,
            attempt_count: required(&value, "attempt_count")?,
            available_at: required(&value, "available_at")?,
            owner: optional(&value, "owner")?,
            times: required(&value, "times")?,
            last_error: optional(&value, "last_error")?,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandStatus {
    Accepted,
    Rejected,
}

impl ToValue for CommandStatus {
    fn to_value(&self) -> Value {
        let text = match self {
            Self::Accepted => "accepted",
            Self::Rejected => "rejected",
        };
        Value::Text(text.to_string())
    }
}

impl FromValue for CommandStatus {
    fn from_value(value: Value) -> Result<Self, ValueError> {
        match value {
            Value::Text(text) => match text.as_str() {
                "accepted" => Ok(Self::Accepted),
                "rejected" => Ok(Self::Rejected),
                _ => Err(ValueError::new(ErrorKind::UnknownTag)),
            },
            _ => Err(wrong_kind()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandRecordResult {
    pub status: CommandStatus,
    pub outcome_sequence: u64,
    pub error: Option<String>,
}

impl ToValue for CommandRecordResult {
    fn to_value(&self) -> Value {
        let mut fields = Vec::new();
        fields.push(("status".to_string(), self.status.to_value()));
        fields.push((
            "outcome_sequence".to_string(),
            Value::U64(self.outcome_sequence),
        ));
        push_optional_text(&mut fields, "error", &self.error);
        Value::Record(fields)
    }
}

impl FromValue for CommandRecordResult {
    fn from_value(value: Value) -> Result<Self, ValueError> {
        Ok(Self {
            status: required(&value, "status")?,
            outcome_sequence: required(&value, "outcome_sequence")?,
            error: optional(&value, "error")?,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitBatch {
    pub command_id: String,
    pub target_kind: String,
    pub target_id: String,
    pub events: Vec<Event>,
    pub read_model_changes: Vec<ReadModelChange>,
    pub queued_actions: Vec<ActionRequest>,
}

impl ToValue for CommitBatch {
    fn to_value(&self) -> Value {
        let mut fields = Vec::new();
        push_text(&mut fields, "command_id", &self.command_id);
        push_text(&mut fields, "target_kind", &self.target_kind);
        push_text(&mut fields, "target_id", &self.target_id);
        fields.push((
            "events".to_string(),
            Value::List(self.events.iter().map(ToValue::to_value).collect()),
        ));
        fields.push((
            "read_model_changes".to_string(),
            Value::List(
                self.read_model_changes
                    .iter()
                    .map(ToValue::to_value)
                    .collect(),
            ),
        ));
        fields.push((
            "queued_actions".to_string(),
            Value::List(self.queued_actions.iter().map(ToValue::to_value).collect()),
        ));
        Value::Record(fields)
    }
}

impl FromValue for CommitBatch {
    fn from_value(value: Value) -> Result<Self, ValueError> {
        let events = list_field(&value, "events")?;
        let read_model_changes = list_field(&value, "read_model_changes")?;
        let queued_actions = list_field(&value, "queued_actions")?;
        Ok(Self {
            command_id: required(&value, "command_id")?,
            target_kind: required(&value, "target_kind")?,
            target_id: required(&value, "target_id")?,
            events,
            read_model_changes,
            queued_actions,
        })
    }
}

pub(crate) fn list_field<T: FromValue>(value: &Value, name: &str) -> Result<Vec<T>, ValueError> {
    match record_field(value, name)?.clone() {
        Value::List(items) => items.into_iter().map(T::from_value).collect(),
        _ => Err(wrong_kind()),
    }
}
