use crate::messages::{optional, push_optional_text, push_text, required};
use crate::value::{FromValue, ToValue, Value, ValueError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PresentedRunSummary {
    pub run_id: String,
    pub status: String,
    pub requested_at: String,
    pub started_at: Option<String>,
    pub completed_at: Option<String>,
}

impl ToValue for PresentedRunSummary {
    fn to_value(&self) -> Value {
        let mut fields = Vec::new();
        push_text(&mut fields, "run_id", &self.run_id);
        push_text(&mut fields, "status", &self.status);
        push_text(&mut fields, "requested_at", &self.requested_at);
        push_optional_text(&mut fields, "started_at", &self.started_at);
        push_optional_text(&mut fields, "completed_at", &self.completed_at);
        Value::Record(fields)
    }
}

impl FromValue for PresentedRunSummary {
    fn from_value(value: Value) -> Result<Self, ValueError> {
        Ok(Self {
            run_id: required(&value, "run_id")?,
            status: required(&value, "status")?,
            requested_at: required(&value, "requested_at")?,
            started_at: optional(&value, "started_at")?,
            completed_at: optional(&value, "completed_at")?,
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ThreadCatalogSummary {
    pub last_person_message_at: Option<String>,
    pub presented_run: Option<PresentedRunSummary>,
    pub revived_at: Option<String>,
}

impl ToValue for ThreadCatalogSummary {
    fn to_value(&self) -> Value {
        let mut fields = Vec::new();
        push_optional_text(
            &mut fields,
            "last_person_message_at",
            &self.last_person_message_at,
        );
        if let Some(run) = &self.presented_run {
            fields.push(("presented_run".to_string(), run.to_value()));
        }
        push_optional_text(&mut fields, "revived_at", &self.revived_at);
        Value::Record(fields)
    }
}

impl FromValue for ThreadCatalogSummary {
    fn from_value(value: Value) -> Result<Self, ValueError> {
        Ok(Self {
            last_person_message_at: optional(&value, "last_person_message_at")?,
            presented_run: optional(&value, "presented_run")?,
            revived_at: optional(&value, "revived_at")?,
        })
    }
}
