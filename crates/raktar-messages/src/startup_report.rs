use crate::messages::{optional, push_optional_text, push_text, required};
use crate::value::{FromValue, ToValue, Value, ValueError};

/// Spec 07 Data: the startup report row of one server start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartupReportRecord {
    pub start_folder: String,
    pub start_folder_name: String,
    pub startup_project: Option<String>,
    pub startup_project_created: Option<bool>,
    pub startup_thread: Option<String>,
    pub startup_thread_created: Option<bool>,
}

impl ToValue for StartupReportRecord {
    fn to_value(&self) -> Value {
        let mut fields = Vec::new();
        push_text(&mut fields, "start_folder", &self.start_folder);
        push_text(&mut fields, "start_folder_name", &self.start_folder_name);
        push_optional_text(&mut fields, "startup_project", &self.startup_project);
        push_optional_bool(
            &mut fields,
            "startup_project_created",
            self.startup_project_created,
        );
        push_optional_text(&mut fields, "startup_thread", &self.startup_thread);
        push_optional_bool(
            &mut fields,
            "startup_thread_created",
            self.startup_thread_created,
        );
        Value::Record(fields)
    }
}

impl FromValue for StartupReportRecord {
    fn from_value(value: Value) -> Result<Self, ValueError> {
        Ok(Self {
            start_folder: required(&value, "start_folder")?,
            start_folder_name: required(&value, "start_folder_name")?,
            startup_project: optional(&value, "startup_project")?,
            startup_project_created: optional(&value, "startup_project_created")?,
            startup_thread: optional(&value, "startup_thread")?,
            startup_thread_created: optional(&value, "startup_thread_created")?,
        })
    }
}

fn push_optional_bool(fields: &mut Vec<(String, Value)>, name: &str, flag: Option<bool>) {
    if let Some(flag) = flag {
        fields.push((name.to_string(), Value::Bool(flag)));
    }
}
