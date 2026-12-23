use crate::messages::{push_optional_text, push_text, required, wrong_kind};
use crate::value::{FromValue, ToValue, Value, ValueError, record_field};

/// One environment variable of the local agent settings.
#[derive(Clone, PartialEq, Eq)]
pub struct LocalAgentEnvironmentVariable {
    pub name: String,
    pub value: String,
    pub sensitive: bool,
    pub redacted: bool,
}

impl std::fmt::Debug for LocalAgentEnvironmentVariable {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("LocalAgentEnvironmentVariable")
            .field("name", &self.name)
            .field("value", &"[redacted]")
            .field("sensitive", &self.sensitive)
            .field("redacted", &self.redacted)
            .finish()
    }
}

impl ToValue for LocalAgentEnvironmentVariable {
    fn to_value(&self) -> Value {
        let mut fields = Vec::new();
        push_text(&mut fields, "name", &self.name);
        // Spec 15 B196: a redacted value is replaced by the redacted flag.
        if !self.redacted {
            push_text(&mut fields, "value", &self.value);
        }
        fields.push(("sensitive".to_string(), Value::Bool(self.sensitive)));
        if self.redacted {
            fields.push(("redacted".to_string(), Value::Bool(true)));
        }
        Value::Record(fields)
    }
}

impl FromValue for LocalAgentEnvironmentVariable {
    fn from_value(value: Value) -> Result<Self, ValueError> {
        Ok(Self {
            name: required(&value, "name")?,
            value: optional_text(&value, "value")?.unwrap_or_default(),
            sensitive: optional_bool(&value, "sensitive")?.unwrap_or(false),
            redacted: optional_bool(&value, "redacted")?.unwrap_or(false),
        })
    }
}

/// Local agent settings stored in the settings file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalAgentSettings {
    pub enabled: bool,
    pub display_name: Option<String>,
    pub executable: String,
    pub arguments: Vec<String>,
    pub environment: Vec<LocalAgentEnvironmentVariable>,
}

impl Default for LocalAgentSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            display_name: None,
            executable: String::new(),
            arguments: Vec::new(),
            environment: Vec::new(),
        }
    }
}

impl ToValue for LocalAgentSettings {
    fn to_value(&self) -> Value {
        let mut fields = Vec::new();
        fields.push(("enabled".to_string(), Value::Bool(self.enabled)));
        push_optional_text(&mut fields, "display_name", &self.display_name);
        push_text(&mut fields, "executable", &self.executable);
        fields.push((
            "arguments".to_string(),
            Value::List(self.arguments.iter().map(ToValue::to_value).collect()),
        ));
        fields.push((
            "environment".to_string(),
            Value::List(self.environment.iter().map(ToValue::to_value).collect()),
        ));
        Value::Record(fields)
    }
}

impl FromValue for LocalAgentSettings {
    fn from_value(value: Value) -> Result<Self, ValueError> {
        Ok(Self {
            enabled: optional_bool(&value, "enabled")?.unwrap_or(true),
            display_name: optional_text(&value, "display_name")?,
            executable: optional_text(&value, "executable")?.unwrap_or_default(),
            arguments: optional_list(&value, "arguments")?.unwrap_or_default(),
            environment: optional_list(&value, "environment")?.unwrap_or_default(),
        })
    }
}

/// Event payload of one local agent settings save.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalAgentSettingsSaved {
    pub provider_id: String,
    pub settings: LocalAgentSettings,
}

impl ToValue for LocalAgentSettingsSaved {
    fn to_value(&self) -> Value {
        let mut fields = Vec::new();
        push_text(&mut fields, "provider_id", &self.provider_id);
        fields.push(("settings".to_string(), self.settings.to_value()));
        Value::Record(fields)
    }
}

impl FromValue for LocalAgentSettingsSaved {
    fn from_value(value: Value) -> Result<Self, ValueError> {
        Ok(Self {
            provider_id: required(&value, "provider_id")?,
            settings: required(&value, "settings")?,
        })
    }
}

fn optional_text(value: &Value, name: &str) -> Result<Option<String>, ValueError> {
    match record_field(value, name) {
        Ok(field) => String::from_value(field.clone()).map(Some),
        Err(error) if error.kind == crate::ErrorKind::MissingField => Ok(None),
        Err(error) => Err(error),
    }
}

fn optional_bool(value: &Value, name: &str) -> Result<Option<bool>, ValueError> {
    match record_field(value, name) {
        Ok(field) => bool::from_value(field.clone()).map(Some),
        Err(error) if error.kind == crate::ErrorKind::MissingField => Ok(None),
        Err(error) => Err(error),
    }
}

fn optional_list<T: FromValue>(value: &Value, name: &str) -> Result<Option<Vec<T>>, ValueError> {
    match record_field(value, name) {
        Ok(Value::List(items)) => items
            .iter()
            .cloned()
            .map(T::from_value)
            .collect::<Result<Vec<_>, _>>()
            .map(Some),
        Ok(_) => Err(wrong_kind()),
        Err(error) if error.kind == crate::ErrorKind::MissingField => Ok(None),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::LocalAgentEnvironmentVariable;

    #[test]
    fn debug_hides_a_sensitive_value() {
        let variable = LocalAgentEnvironmentVariable {
            name: "API_TOKEN".to_string(),
            value: "secret-value".to_string(),
            sensitive: true,
            redacted: true,
        };
        let text = format!("{variable:?}");
        assert!(!text.contains("secret-value"));
        assert!(text.contains("[redacted]"));
    }

    #[test]
    fn debug_never_shows_a_plain_value_either() {
        let variable = LocalAgentEnvironmentVariable {
            name: "MODE".to_string(),
            value: "work".to_string(),
            sensitive: false,
            redacted: false,
        };
        let text = format!("{variable:?}");
        assert!(!text.contains("work"));
        assert!(text.contains("[redacted]"));
    }
}
