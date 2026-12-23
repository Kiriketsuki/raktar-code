//! Card text of an approval request.

use super::ApprovalKind;
use agent_client_protocol::v1::schema::ToolKind;

const COMMAND_FIELD: &str = "command";
const EXECUTABLE_FIELD: &str = "executable";
const ARGS_FIELD: &str = "args";

pub(super) fn command_text_from_input(input: &serde_json::Value) -> Option<String> {
    let fields = input.as_object()?;
    if let Some(command) = fields.get(COMMAND_FIELD).and_then(text_or_text_list) {
        return Some(command);
    }
    let executable = fields
        .get(EXECUTABLE_FIELD)
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())?;
    let mut command = executable.to_owned();
    if let Some(args) = fields.get(ARGS_FIELD).and_then(text_or_text_list) {
        command.push(' ');
        command.push_str(&args);
    }
    Some(command)
}

fn text_or_text_list(value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::String(text) => text_entry(text),
        serde_json::Value::Array(items) => {
            let parts: Vec<&str> = items
                .iter()
                .filter_map(serde_json::Value::as_str)
                .filter(|text| !is_blank(text))
                .collect();
            if parts.is_empty() {
                None
            } else {
                Some(parts.join(" "))
            }
        }
        _ => None,
    }
}

fn text_entry(text: &str) -> Option<String> {
    if is_blank(text) {
        None
    } else {
        Some(text.to_owned())
    }
}

fn is_blank(text: &str) -> bool {
    text.trim().is_empty()
}

fn title_command_text(tool_kind: ToolKind, title: Option<&str>) -> Option<String> {
    if tool_kind != ToolKind::Execute {
        return None;
    }
    let title = title?;
    let start = title.find('`')?;
    let after_start = &title[start + 1..];
    let end = after_start.find('`')?;
    let part = &after_start[..end];
    if is_blank(part) {
        None
    } else {
        Some(part.to_owned())
    }
}

pub(super) fn approval_prompt(
    kind: ApprovalKind,
    command_text: Option<&str>,
    title: Option<&str>,
    readable_paths: &[String],
    call_id: &str,
) -> String {
    match kind {
        ApprovalKind::FileChange => file_change_prompt(readable_paths, command_text, call_id),
        ApprovalKind::Command => command_text
            .or(title)
            .map(str::to_owned)
            .unwrap_or_else(|| call_id.to_owned()),
        ApprovalKind::FileRead => title
            .map(str::to_owned)
            .unwrap_or_else(|| call_id.to_owned()),
    }
}

fn file_change_prompt(
    readable_paths: &[String],
    command_text: Option<&str>,
    call_id: &str,
) -> String {
    let mut lines: Vec<String> = readable_paths.to_vec();
    if let Some(command) = command_text {
        lines.push(command.to_owned());
    }
    if lines.is_empty() {
        call_id.to_owned()
    } else {
        lines.join("\n")
    }
}
