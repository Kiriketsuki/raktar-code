use crate::messages::{list_field, optional, push_optional_text, push_text, required, wrong_kind};
use crate::value::{ErrorKind, FromValue, ToValue, Value, ValueError, record_field};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderStatus {
    Ready,
    Warning,
    Error,
    Disabled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignInStatus {
    Unknown,
    Unauthenticated,
    Authenticated,
}

macro_rules! text_enum {
    ($name:ident { $($variant:ident => $text:literal),+ $(,)? }) => {
        impl ToValue for $name {
            fn to_value(&self) -> Value {
                let text = match self {
                    $(Self::$variant => $text,)+
                };
                Value::Text(text.to_string())
            }
        }

        impl FromValue for $name {
            fn from_value(value: Value) -> Result<Self, ValueError> {
                match value {
                    Value::Text(text) => match text.as_str() {
                        $($text => Ok(Self::$variant),)+
                        _ => Err(ValueError::new(ErrorKind::UnknownTag)),
                    },
                    _ => Err(wrong_kind()),
                }
            }
        }
    };
}

text_enum!(ProviderStatus {
    Ready => "ready",
    Warning => "warning",
    Error => "error",
    Disabled => "disabled",
});

text_enum!(SignInStatus {
    Unknown => "unknown",
    Unauthenticated => "unauthenticated",
    Authenticated => "authenticated",
});

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelEntry {
    pub id: String,
    pub name: String,
    pub default_flag: bool,
}

impl ToValue for ModelEntry {
    fn to_value(&self) -> Value {
        let mut fields = Vec::new();
        push_text(&mut fields, "id", &self.id);
        push_text(&mut fields, "name", &self.name);
        fields.push(("default_flag".to_string(), Value::Bool(self.default_flag)));
        Value::Record(fields)
    }
}

impl FromValue for ModelEntry {
    fn from_value(value: Value) -> Result<Self, ValueError> {
        Ok(Self {
            id: required(&value, "id")?,
            name: required(&value, "name")?,
            default_flag: optional_flag(&value, "default_flag")?,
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderRecord {
    pub status: ProviderStatus,
    pub found: bool,
    pub version: Option<String>,
    pub sign_in_status: SignInStatus,
    pub message: Option<String>,
    pub checked_at: String,
    pub models: Vec<ModelEntry>,
    pub permission_modes: Vec<String>,
}

impl ToValue for ProviderRecord {
    fn to_value(&self) -> Value {
        let mut fields = Vec::new();
        fields.push(("status".to_string(), self.status.to_value()));
        fields.push(("found".to_string(), Value::Bool(self.found)));
        push_optional_text(&mut fields, "version", &self.version);
        fields.push(("sign_in_status".to_string(), self.sign_in_status.to_value()));
        push_optional_text(&mut fields, "message", &self.message);
        push_text(&mut fields, "checked_at", &self.checked_at);
        fields.push((
            "models".to_string(),
            Value::List(self.models.iter().map(ToValue::to_value).collect()),
        ));
        if !self.permission_modes.is_empty() {
            fields.push((
                "permission_modes".to_string(),
                Value::List(
                    self.permission_modes
                        .iter()
                        .map(|mode| Value::Text(mode.clone()))
                        .collect(),
                ),
            ));
        }
        Value::Record(fields)
    }
}

impl FromValue for ProviderRecord {
    fn from_value(value: Value) -> Result<Self, ValueError> {
        let permission_modes = optional_text_list(&value, "permission_modes")?;
        Ok(Self {
            status: required(&value, "status")?,
            found: required(&value, "found")?,
            version: optional(&value, "version")?,
            sign_in_status: required(&value, "sign_in_status")?,
            message: optional(&value, "message")?,
            checked_at: required(&value, "checked_at")?,
            models: list_field(&value, "models")?,
            permission_modes,
        })
    }
}

fn optional_text_list(value: &Value, name: &str) -> Result<Vec<String>, ValueError> {
    match record_field(value, name) {
        Ok(field) => match field {
            Value::List(items) => items
                .iter()
                .cloned()
                .map(String::from_value)
                .collect::<Result<Vec<_>, _>>(),
            _ => Err(wrong_kind()),
        },
        Err(error) if error.kind == ErrorKind::MissingField => Ok(Vec::new()),
        Err(error) => Err(error),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderRecordChanged {
    pub provider_id: String,
    pub record: ProviderRecord,
}

impl ToValue for ProviderRecordChanged {
    fn to_value(&self) -> Value {
        let mut fields = Vec::new();
        push_text(&mut fields, "provider_id", &self.provider_id);
        fields.push(("record".to_string(), self.record.to_value()));
        Value::Record(fields)
    }
}

impl FromValue for ProviderRecordChanged {
    fn from_value(value: Value) -> Result<Self, ValueError> {
        Ok(Self {
            provider_id: required(&value, "provider_id")?,
            record: required(&value, "record")?,
        })
    }
}
