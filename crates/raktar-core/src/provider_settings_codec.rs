use crate::local_agent_settings::{normalize_display_name, normalize_environment_variable};
use crate::text::{trim_white_space, utf16_length};
use crate::{CoreError, SettingsFileRejected};
use raktar_messages::{
    ErrorKind, FromValue, LocalAgentEnvironmentVariable, LocalAgentSettings, MessageError, ToValue,
    VALUE_VERSION, Value, read, record_field, write,
};

/// Spec 05 Data: the ACP driver name for Slice 1.
pub const ACP_DRIVER_NAME: &str = "acp";
/// Spec 05 input limits: minimum provider driver length in UTF-16 code units.
pub const PROVIDER_DRIVER_MIN_CHARS: usize = 1;
/// Spec 05 input limits: maximum provider driver length in UTF-16 code units.
pub const PROVIDER_DRIVER_MAX_CHARS: usize = 64;
/// Spec 05 input limits: optional accent color is nonblank after trim.
pub const LOCAL_AGENT_ACCENT_COLOR_MIN_CHARS: usize = 1;

const SAFE_CONFIG_VALUE_MAX_CHARS: usize = 20;
const SAFE_CONFIG_MAX_DIGITS: usize = 5;
const VALID_DRIVER_SOURCES: [&str; 4] = ["registry", "local", "local_command", "local-command"];
const VALID_DISTRIBUTION_PREFERENCES: [&str; 4] = ["automatic", "binary", "npx", "uvx"];
const OPTIONAL_DRIVER_TEXT_FIELDS: [&str; 4] = [
    "executable_override",
    "agent_id",
    "local_command",
    "auth_method_id",
];
const SECRET_PREFIXES: [&str; 17] = [
    "ghp_", "gho_", "ghu_", "ghs_", "ghr_", "sk-", "sk_", "pk_", "rk_", "api_", "tok_", "pat_",
    "key_", "xox", "bearer", "token", "secret",
];

const FIELD_DRIVER: &str = "driver";
const FIELD_ENABLED: &str = "enabled";
const FIELD_DISPLAY_NAME: &str = "display_name";
const FIELD_ACCENT_COLOR: &str = "accent_color";
const FIELD_ENVIRONMENT: &str = "environment";
const FIELD_EXECUTABLE: &str = "executable";
const FIELD_ARGUMENTS: &str = "arguments";
const FIELD_DRIVER_CONFIG: &str = "driver_config";
const FIELD_SOURCE: &str = "source";
const FIELD_DISTRIBUTION_PREFERENCE: &str = "distribution_preference";

/// Decoded stored configured provider record (spec 05 B159, spec 15 B160, B170).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoredProviderSettings {
    Valid(LocalAgentSettings),
    Unavailable {
        settings: LocalAgentSettings,
        error: String,
    },
}

impl StoredProviderSettings {
    pub fn into_settings(self) -> LocalAgentSettings {
        match self {
            Self::Valid(settings) | Self::Unavailable { settings, .. } => settings,
        }
    }

    pub fn settings(&self) -> &LocalAgentSettings {
        match self {
            Self::Valid(settings) | Self::Unavailable { settings, .. } => settings,
        }
    }

    pub fn unavailable_error(&self) -> Option<&str> {
        match self {
            Self::Valid(_) => None,
            Self::Unavailable { error, .. } => Some(error.as_str()),
        }
    }
}

/// Spec 05 B152 and input limits: check trimmed driver bounds and character set.
pub fn is_valid_provider_driver(driver: &str) -> bool {
    let length = utf16_length(driver);
    if !(PROVIDER_DRIVER_MIN_CHARS..=PROVIDER_DRIVER_MAX_CHARS).contains(&length) {
        return false;
    }
    let mut characters = driver.chars();
    let Some(first) = characters.next() else {
        return false;
    };
    first.is_ascii_alphabetic()
        && characters.all(|character| {
            character.is_ascii_alphanumeric() || character == '_' || character == '-'
        })
}

/// Spec 05 input limits: trim a provider driver name, then validate it.
pub fn normalize_provider_driver(driver: &str) -> Result<String, CoreError> {
    let trimmed = trim_white_space(driver);
    if !is_valid_provider_driver(trimmed) {
        return Err(CoreError::InvalidLocalAgentSettings);
    }
    Ok(trimmed.to_string())
}

/// Spec 05 B159 and input limits: optional accent color is nonblank after trim.
pub fn normalize_accent_color(accent_color: Option<String>) -> Result<Option<String>, CoreError> {
    let Some(accent_color) = accent_color else {
        return Ok(None);
    };
    let trimmed = trim_white_space(&accent_color);
    if utf16_length(trimmed) < LOCAL_AGENT_ACCENT_COLOR_MIN_CHARS {
        return Err(CoreError::InvalidLocalAgentSettings);
    }
    Ok(Some(trimmed.to_string()))
}

/// Encode a local agent settings row with the required Slice 1 ACP driver field.
pub fn encode_local_agent_settings_record(
    settings: &LocalAgentSettings,
) -> Result<String, CoreError> {
    let mut value = settings.to_value();
    if let Value::Record(fields) = &mut value {
        fields.push((
            FIELD_DRIVER.to_string(),
            Value::Text(ACP_DRIVER_NAME.to_string()),
        ));
    }
    write(&value, VALUE_VERSION).map_err(|error| CoreError::Message(MessageError::Write(error)))
}

/// Spec 05 B159, spec 15 B160, B166, B167, B170: decode one stored provider settings row.
pub fn decode_stored_provider_settings(
    record_text: &str,
) -> Result<StoredProviderSettings, SettingsFileRejected> {
    let decoded = read(record_text).map_err(|_| SettingsFileRejected)?;
    if decoded.value_version != VALUE_VERSION {
        return Err(SettingsFileRejected);
    }
    decode_provider_settings_value(&decoded.value, true)
}

/// Decode one stored local agent settings row into its settings fields.
pub fn decode_local_agent_settings(
    record_text: &str,
) -> Result<LocalAgentSettings, SettingsFileRejected> {
    decode_stored_provider_settings(record_text).map(StoredProviderSettings::into_settings)
}

pub(crate) fn decode_provider_settings_value(
    value: &Value,
    require_driver: bool,
) -> Result<StoredProviderSettings, SettingsFileRejected> {
    if !matches!(value, Value::Record(_)) {
        return Err(SettingsFileRejected);
    }
    let driver = read_driver(value, require_driver)?;
    let enabled = read_optional_bool(value, FIELD_ENABLED)?.unwrap_or(true);
    let display_name = read_optional_display_name(value)?;
    let _accent_color = read_optional_accent_color(value)?;
    let environment = read_environment(value)?;
    if driver != ACP_DRIVER_NAME {
        let (executable, arguments, _) = parse_driver_config(value);
        let settings = build_settings(enabled, display_name, executable, arguments, environment);
        let error = format!("Provider driver '{driver}' is unknown.");
        return Ok(StoredProviderSettings::Unavailable { settings, error });
    }
    let (executable, arguments, config_error) = parse_driver_config(value);
    let settings = build_settings(enabled, display_name, executable, arguments, environment);
    match config_error {
        Some(error) => Ok(StoredProviderSettings::Unavailable { settings, error }),
        None => Ok(StoredProviderSettings::Valid(settings)),
    }
}

fn build_settings(
    enabled: bool,
    display_name: Option<String>,
    executable: String,
    arguments: Vec<String>,
    environment: Vec<LocalAgentEnvironmentVariable>,
) -> LocalAgentSettings {
    LocalAgentSettings {
        enabled,
        display_name,
        executable,
        arguments,
        environment,
    }
}

fn read_driver(value: &Value, require_driver: bool) -> Result<String, SettingsFileRejected> {
    match record_field(value, FIELD_DRIVER) {
        Ok(Value::Text(text)) => normalize_provider_driver(text).map_err(|_| SettingsFileRejected),
        Ok(_) => Err(SettingsFileRejected),
        Err(error) if error.kind == ErrorKind::MissingField && !require_driver => {
            Ok(ACP_DRIVER_NAME.to_string())
        }
        Err(_) => Err(SettingsFileRejected),
    }
}

fn read_optional_bool(value: &Value, field: &str) -> Result<Option<bool>, SettingsFileRejected> {
    match record_field(value, field) {
        Ok(Value::Bool(flag)) => Ok(Some(*flag)),
        Ok(_) => Err(SettingsFileRejected),
        Err(error) if error.kind == ErrorKind::MissingField => Ok(None),
        Err(_) => Err(SettingsFileRejected),
    }
}

fn read_optional_display_name(value: &Value) -> Result<Option<String>, SettingsFileRejected> {
    match record_field(value, FIELD_DISPLAY_NAME) {
        Ok(Value::Text(text)) => {
            normalize_display_name(Some(text.clone())).map_err(|_| SettingsFileRejected)
        }
        Ok(_) => Err(SettingsFileRejected),
        Err(error) if error.kind == ErrorKind::MissingField => Ok(None),
        Err(_) => Err(SettingsFileRejected),
    }
}

fn read_optional_accent_color(value: &Value) -> Result<Option<String>, SettingsFileRejected> {
    match record_field(value, FIELD_ACCENT_COLOR) {
        Ok(Value::Text(text)) => {
            normalize_accent_color(Some(text.clone())).map_err(|_| SettingsFileRejected)
        }
        Ok(_) => Err(SettingsFileRejected),
        Err(error) if error.kind == ErrorKind::MissingField => Ok(None),
        Err(_) => Err(SettingsFileRejected),
    }
}

fn read_environment(
    value: &Value,
) -> Result<Vec<LocalAgentEnvironmentVariable>, SettingsFileRejected> {
    let items = match record_field(value, FIELD_ENVIRONMENT) {
        Ok(Value::List(items)) => items,
        Ok(_) => return Err(SettingsFileRejected),
        Err(error) if error.kind == ErrorKind::MissingField => return Ok(Vec::new()),
        Err(_) => return Err(SettingsFileRejected),
    };
    let mut environment = Vec::with_capacity(items.len());
    for item in items {
        let decoded = LocalAgentEnvironmentVariable::from_value(item.clone())
            .map_err(|_| SettingsFileRejected)?;
        let normalized =
            normalize_environment_variable(decoded).map_err(|_| SettingsFileRejected)?;
        environment.push(normalized);
    }
    Ok(environment)
}

#[derive(Default)]
struct DriverConfigScan {
    executable: String,
    arguments: Vec<String>,
    error: Option<String>,
}

impl DriverConfigScan {
    fn record_error(&mut self, message: String) {
        if self.error.is_none() {
            self.error = Some(message);
        }
    }
}

fn parse_driver_config(value: &Value) -> (String, Vec<String>, Option<String>) {
    let mut scan = DriverConfigScan::default();
    scan_driver_fields(value, &mut scan);
    match record_field(value, FIELD_DRIVER_CONFIG) {
        Ok(config @ Value::Record(_)) => scan_driver_fields(config, &mut scan),
        Ok(other) => scan.record_error(wrong_kind_error(FIELD_DRIVER_CONFIG, "record", other)),
        Err(error) if error.kind == ErrorKind::MissingField => {}
        Err(_) => scan.record_error(unreadable_field_error(FIELD_DRIVER_CONFIG)),
    }
    (scan.executable, scan.arguments, scan.error)
}

fn scan_driver_fields(record: &Value, scan: &mut DriverConfigScan) {
    scan_executable(record, scan);
    scan_arguments(record, scan);
    scan_enum_field(record, FIELD_SOURCE, &VALID_DRIVER_SOURCES, scan);
    scan_enum_field(
        record,
        FIELD_DISTRIBUTION_PREFERENCE,
        &VALID_DISTRIBUTION_PREFERENCES,
        scan,
    );
    for field in OPTIONAL_DRIVER_TEXT_FIELDS {
        scan_optional_text_field(record, field, scan);
    }
}

fn scan_executable(record: &Value, scan: &mut DriverConfigScan) {
    match record_field(record, FIELD_EXECUTABLE) {
        Ok(Value::Text(text)) => {
            if scan.executable.is_empty() {
                scan.executable = trim_white_space(text).to_string();
            }
        }
        Ok(other) => scan.record_error(wrong_kind_error(FIELD_EXECUTABLE, "text", other)),
        Err(error) if error.kind == ErrorKind::MissingField => {}
        Err(_) => scan.record_error(unreadable_field_error(FIELD_EXECUTABLE)),
    }
}

fn scan_arguments(record: &Value, scan: &mut DriverConfigScan) {
    let items = match record_field(record, FIELD_ARGUMENTS) {
        Ok(Value::List(items)) => items,
        Ok(other) => {
            scan.record_error(wrong_kind_error(FIELD_ARGUMENTS, "list", other));
            return;
        }
        Err(error) if error.kind == ErrorKind::MissingField => return,
        Err(_) => {
            scan.record_error(unreadable_field_error(FIELD_ARGUMENTS));
            return;
        }
    };
    let mut parsed = Vec::with_capacity(items.len());
    for item in items {
        match item {
            Value::Text(text) => parsed.push(text.clone()),
            other => {
                scan.record_error(wrong_kind_error(FIELD_ARGUMENTS, "list of text", other));
                return;
            }
        }
    }
    if scan.arguments.is_empty() {
        scan.arguments = parsed;
    }
}

fn scan_enum_field(record: &Value, field: &str, allowed: &[&str], scan: &mut DriverConfigScan) {
    match record_field(record, field) {
        Ok(Value::Text(text)) => {
            let trimmed = trim_white_space(text);
            if !allowed.contains(&trimmed) {
                scan.record_error(unsupported_enum_error(field, trimmed));
            }
        }
        Ok(other) => scan.record_error(wrong_kind_error(field, "text", other)),
        Err(error) if error.kind == ErrorKind::MissingField => {}
        Err(_) => scan.record_error(unreadable_field_error(field)),
    }
}

fn scan_optional_text_field(record: &Value, field: &str, scan: &mut DriverConfigScan) {
    match record_field(record, field) {
        Ok(Value::Text(_)) => {}
        Ok(other) => scan.record_error(wrong_kind_error(field, "text", other)),
        Err(error) if error.kind == ErrorKind::MissingField => {}
        Err(_) => scan.record_error(unreadable_field_error(field)),
    }
}

fn unsupported_enum_error(field: &str, value: &str) -> String {
    if is_safe_config_identifier(value) {
        format!("Invalid driver configuration: {field} '{value}' is not supported.")
    } else {
        format!("Invalid driver configuration: {field} is not supported.")
    }
}

fn is_safe_config_identifier(value: &str) -> bool {
    let length = utf16_length(value);
    if !(1..=SAFE_CONFIG_VALUE_MAX_CHARS).contains(&length) {
        return false;
    }
    let mut characters = value.chars();
    let Some(first) = characters.next() else {
        return false;
    };
    if !first.is_ascii_alphabetic()
        || !characters.all(|character| {
            character.is_ascii_alphanumeric() || character == '_' || character == '-'
        })
    {
        return false;
    }
    let lower = value.to_ascii_lowercase();
    if SECRET_PREFIXES
        .iter()
        .any(|prefix| lower.starts_with(prefix))
    {
        return false;
    }
    !looks_like_token(value)
}

fn looks_like_token(value: &str) -> bool {
    let digits = value
        .chars()
        .filter(|character| character.is_ascii_digit())
        .count();
    let has_upper = value
        .chars()
        .any(|character| character.is_ascii_uppercase());
    let has_lower = value
        .chars()
        .any(|character| character.is_ascii_lowercase());
    digits > SAFE_CONFIG_MAX_DIGITS || (digits > 0 && has_upper && has_lower)
}

fn unreadable_field_error(field: &str) -> String {
    format!("Invalid driver configuration: {field} could not be read.")
}

fn wrong_kind_error(field: &str, expected: &str, actual: &Value) -> String {
    let actual_text = describe_bad_value(actual);
    format!("Invalid driver configuration: {field} must be {expected}, got {actual_text}.")
}

fn describe_bad_value(value: &Value) -> String {
    match value {
        Value::Bool(flag) => format!("boolean {flag}"),
        Value::I64(number) => format!("number {number}"),
        Value::U64(number) => format!("number {number}"),
        Value::Text(_) => "text".to_string(),
        Value::List(_) => "list".to_string(),
        Value::Record(_) => "record".to_string(),
        Value::Variant { .. } => "variant".to_string(),
    }
}
