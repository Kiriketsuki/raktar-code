use crate::messages::{optional, push_optional_text, push_text, required};
use crate::value::{FromValue, ToValue, Value, ValueError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectRecord {
    pub project_id: String,
    pub title: String,
    pub workspace_root: String,
    pub created_at: String,
    pub updated_at: String,
    pub deleted_at: Option<String>,
}

impl ToValue for ProjectRecord {
    fn to_value(&self) -> Value {
        let mut fields = Vec::new();
        push_text(&mut fields, "project_id", &self.project_id);
        push_text(&mut fields, "title", &self.title);
        push_text(&mut fields, "workspace_root", &self.workspace_root);
        push_text(&mut fields, "created_at", &self.created_at);
        push_text(&mut fields, "updated_at", &self.updated_at);
        push_optional_text(&mut fields, "deleted_at", &self.deleted_at);
        Value::Record(fields)
    }
}

impl FromValue for ProjectRecord {
    fn from_value(value: Value) -> Result<Self, ValueError> {
        Ok(Self {
            project_id: required(&value, "project_id")?,
            title: required(&value, "title")?,
            workspace_root: required(&value, "workspace_root")?,
            created_at: required(&value, "created_at")?,
            updated_at: required(&value, "updated_at")?,
            deleted_at: optional(&value, "deleted_at")?,
        })
    }
}
