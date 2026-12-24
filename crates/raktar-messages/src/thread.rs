use crate::messages::{optional, push_optional_text, push_text, required};
use crate::value::{FromValue, ToValue, Value, ValueError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadRecord {
    pub thread_id: String,
    pub project_id: String,
    pub title: String,
    pub status: String,
    pub provider: String,
    pub model: String,
    pub permission_mode: String,
    pub work_style: String,
    pub retired: bool,
    pub retired_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub last_visited_at: Option<String>,
    pub deleted_at: Option<String>,
}

impl ToValue for ThreadRecord {
    fn to_value(&self) -> Value {
        let mut fields = Vec::new();
        push_text(&mut fields, "thread_id", &self.thread_id);
        push_text(&mut fields, "project_id", &self.project_id);
        push_text(&mut fields, "title", &self.title);
        push_text(&mut fields, "status", &self.status);
        push_text(&mut fields, "provider", &self.provider);
        push_text(&mut fields, "model", &self.model);
        push_text(&mut fields, "permission_mode", &self.permission_mode);
        push_text(&mut fields, "work_style", &self.work_style);
        fields.push(("retired".to_string(), Value::Bool(self.retired)));
        push_optional_text(&mut fields, "retired_at", &self.retired_at);
        push_text(&mut fields, "created_at", &self.created_at);
        push_text(&mut fields, "updated_at", &self.updated_at);
        push_optional_text(&mut fields, "last_visited_at", &self.last_visited_at);
        push_optional_text(&mut fields, "deleted_at", &self.deleted_at);
        Value::Record(fields)
    }
}

impl FromValue for ThreadRecord {
    fn from_value(value: Value) -> Result<Self, ValueError> {
        Ok(Self {
            thread_id: required(&value, "thread_id")?,
            project_id: required(&value, "project_id")?,
            title: required(&value, "title")?,
            status: required(&value, "status")?,
            provider: required(&value, "provider")?,
            model: required(&value, "model")?,
            permission_mode: required(&value, "permission_mode")?,
            work_style: required(&value, "work_style")?,
            retired: required(&value, "retired")?,
            retired_at: optional(&value, "retired_at")?,
            created_at: required(&value, "created_at")?,
            updated_at: required(&value, "updated_at")?,
            last_visited_at: optional(&value, "last_visited_at")?,
            deleted_at: optional(&value, "deleted_at")?,
        })
    }
}
