use std::time::Duration;

use agent_client_protocol::v1::schema::{PermissionOptionKind, ToolKind};

use crate::options::{ModelEntry, ScriptOptions};

pub(crate) const MODELS_FLAG: &str = "--models";
pub(crate) const EXIT_ON_PROMPT_FLAG: &str = "--exit-on-prompt";
pub(crate) const SLOW_HANDSHAKE_FLAG: &str = "--slow-handshake-ms";
pub(crate) const BY_HAND_FLAG_PREFIX: &str = "--by-hand=";
pub(crate) const MODES_FLAG: &str = "--modes";

pub(crate) fn parse_tool_kind(value: &str) -> Result<ToolKind, String> {
    match value {
        "read" => Ok(ToolKind::Read),
        "edit" => Ok(ToolKind::Edit),
        "delete" => Ok(ToolKind::Delete),
        "move" => Ok(ToolKind::Move),
        "search" => Ok(ToolKind::Search),
        "execute" => Ok(ToolKind::Execute),
        "think" => Ok(ToolKind::Think),
        "switch-mode" => Ok(ToolKind::SwitchMode),
        "fetch" => Ok(ToolKind::Fetch),
        "other" => Ok(ToolKind::Other),
        other => Err(format!("unknown tool kind: {other}")),
    }
}

pub(crate) fn parse_permission_options(value: &str) -> Result<Vec<PermissionOptionKind>, String> {
    if value == "none" {
        return Ok(Vec::new());
    }
    let mut kinds = Vec::new();
    for item in value.split(',') {
        let kind = match item {
            "allow-once" => PermissionOptionKind::AllowOnce,
            "allow-always" => PermissionOptionKind::AllowAlways,
            "reject-once" => PermissionOptionKind::RejectOnce,
            "reject-always" => PermissionOptionKind::RejectAlways,
            other => return Err(format!("unknown permission option: {other}")),
        };
        kinds.push(kind);
    }
    Ok(kinds)
}

pub(crate) fn parse_locations(value: &str) -> Vec<String> {
    value
        .split('|')
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(str::to_owned)
        .collect()
}

pub(crate) fn parse_env_pair(value: &str) -> Result<(String, String), String> {
    let Some((name, expected)) = value.split_once('=') else {
        return Err(format!("invalid environment check: {value}"));
    };
    if name.is_empty() {
        return Err(format!("invalid environment check: {value}"));
    }
    Ok((name.to_owned(), expected.to_owned()))
}

pub(crate) fn parse_models_arg(
    options: &mut ScriptOptions,
    value: Option<String>,
) -> Result<(), String> {
    parse_models_arg_into(&mut options.models, value)
}

pub(crate) fn parse_models_arg_into(
    target: &mut Vec<ModelEntry>,
    value: Option<String>,
) -> Result<(), String> {
    let value = value.ok_or_else(|| format!("missing value for {MODELS_FLAG}"))?;
    for item in value.split(',') {
        let Some((id, name)) = item.split_once('=') else {
            return Err(format!("invalid model entry: {item}"));
        };
        if id.is_empty() || name.is_empty() {
            return Err(format!("invalid model entry: {item}"));
        }
        target.push(ModelEntry {
            id: id.to_owned(),
            name: name.to_owned(),
        });
    }
    Ok(())
}

pub(crate) fn parse_prompt_count(value: Option<String>) -> Result<usize, String> {
    let value = parse_text_arg(EXIT_ON_PROMPT_FLAG, value)?;
    let count = value
        .parse::<usize>()
        .map_err(|_| format!("invalid prompt count: {value}"))?;
    if count == 0 {
        return Err("prompt count must be positive".to_string());
    }
    Ok(count)
}

pub(crate) fn parse_millis_arg(value: Option<String>) -> Result<Duration, String> {
    let value = value.ok_or_else(|| format!("missing value for {SLOW_HANDSHAKE_FLAG}"))?;
    let millis = value
        .parse::<u64>()
        .map_err(|_| format!("invalid millisecond value: {value}"))?;
    Ok(Duration::from_millis(millis))
}

pub(crate) fn parse_i32_arg(flag: &str, value: Option<String>) -> Result<i32, String> {
    let value = parse_text_arg(flag, value)?;
    value
        .parse::<i32>()
        .map_err(|_| format!("invalid integer value: {value}"))
}

pub(crate) fn parse_count_arg(flag: &str, value: Option<String>) -> Result<usize, String> {
    let value = value.ok_or_else(|| format!("missing value for {flag}"))?;
    value
        .parse::<usize>()
        .map_err(|_| format!("invalid count value: {value}"))
}

pub(crate) fn parse_positive_count_arg(flag: &str, value: Option<String>) -> Result<usize, String> {
    let value = parse_text_arg(flag, value)?;
    let count = value
        .parse::<usize>()
        .map_err(|_| format!("invalid count value: {value}"))?;
    if count == 0 {
        return Err(format!("{flag} must be positive"));
    }
    Ok(count)
}

pub(crate) fn parse_text_arg(flag: &str, value: Option<String>) -> Result<String, String> {
    let Some(value) = value else {
        return Err(format!("missing value for {flag}"));
    };
    if value.is_empty() {
        return Err(format!("empty value for {flag}"));
    }
    Ok(value)
}

pub(crate) fn parse_by_hand_arg(arg: &str) -> Result<String, String> {
    let Some(folder) = arg.strip_prefix(BY_HAND_FLAG_PREFIX) else {
        return Err(format!("unknown argument: {arg}"));
    };
    if folder.trim().is_empty() {
        return Err(format!("empty value for {BY_HAND_FLAG_PREFIX}"));
    }
    Ok(folder.to_owned())
}

pub(crate) fn parse_millis_for_flag(flag: &str, value: Option<String>) -> Result<Duration, String> {
    let value = parse_text_arg(flag, value)?;
    let millis = value
        .parse::<u64>()
        .map_err(|_| format!("invalid millisecond value: {value}"))?;
    Ok(Duration::from_millis(millis))
}

pub(crate) fn parse_modes_arg(
    value: Option<String>,
) -> Result<(String, Vec<(String, String)>), String> {
    let value = parse_text_arg(MODES_FLAG, value)?;
    let Some((current, list)) = value.split_once(':') else {
        return Err(format!("invalid modes value: {value}"));
    };
    if current.is_empty() || list.is_empty() {
        return Err(format!("invalid modes value: {value}"));
    }
    let mut entries = Vec::new();
    for item in list.split(',') {
        let Some((id, name)) = item.split_once('=') else {
            return Err(format!("invalid mode entry: {item}"));
        };
        if id.is_empty() || name.is_empty() {
            return Err(format!("invalid mode entry: {item}"));
        }
        entries.push((id.to_owned(), name.to_owned()));
    }
    Ok((current.to_owned(), entries))
}
