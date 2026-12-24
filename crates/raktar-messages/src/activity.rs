use crate::messages::{optional, push_optional_text, push_text, required, wrong_kind};
use crate::value::{FromValue, ToValue, Value, ValueError, record_field};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivityItemRecord {
    pub item_id: String,
    pub thread_id: String,
    pub run_id: Option<String>,
    pub attempt_id: Option<String>,
    pub ordinal: u64,
    pub item_type: String,
    pub status: String,
    pub body: Value,
    pub updated_at: String,
}

impl ToValue for ActivityItemRecord {
    fn to_value(&self) -> Value {
        let mut fields = Vec::new();
        push_text(&mut fields, "item_id", &self.item_id);
        push_text(&mut fields, "thread_id", &self.thread_id);
        push_optional_text(&mut fields, "run_id", &self.run_id);
        push_optional_text(&mut fields, "attempt_id", &self.attempt_id);
        fields.push(("ordinal".to_string(), Value::U64(self.ordinal)));
        push_text(&mut fields, "type", &self.item_type);
        push_text(&mut fields, "status", &self.status);
        fields.push(("body".to_string(), self.body.clone()));
        push_text(&mut fields, "updated_at", &self.updated_at);
        Value::Record(fields)
    }
}

impl FromValue for ActivityItemRecord {
    fn from_value(value: Value) -> Result<Self, ValueError> {
        let body = record_field(&value, "body")?.clone();
        if !matches!(&body, Value::Record(_)) {
            return Err(wrong_kind());
        }
        Ok(Self {
            item_id: required(&value, "item_id")?,
            thread_id: required(&value, "thread_id")?,
            run_id: optional(&value, "run_id")?,
            attempt_id: optional(&value, "attempt_id")?,
            ordinal: required(&value, "ordinal")?,
            item_type: required(&value, "type")?,
            status: required(&value, "status")?,
            body,
            updated_at: required(&value, "updated_at")?,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivityItemChanged {
    pub item: ActivityItemRecord,
    pub continues_from: Option<u64>,
}

impl ToValue for ActivityItemChanged {
    fn to_value(&self) -> Value {
        let mut fields = Vec::new();
        fields.push(("item".to_string(), self.item.to_value()));
        if let Some(value) = self.continues_from {
            fields.push(("continues_from".to_string(), Value::U64(value)));
        }
        Value::Record(fields)
    }
}

impl FromValue for ActivityItemChanged {
    fn from_value(value: Value) -> Result<Self, ValueError> {
        Ok(Self {
            item: required(&value, "item")?,
            continues_from: optional(&value, "continues_from")?,
        })
    }
}
