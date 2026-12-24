//! Card text of an approval request.

use super::{ApprovalKind, NO_CARD_TEXT};
use agent_client_protocol::v1::schema::ToolKind;

const COMMAND_FIELD: &str = "command";
const EXECUTABLE_FIELD: &str = "executable";
const ARGS_FIELD: &str = "args";
const PART_SEPARATOR: &str = " ";

/// How the parts of the command text show on a card or in an item (B202).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CommandTextStyle {
    Card,
    Item,
}

impl CommandTextStyle {
    fn part(self, text: &str) -> &str {
        match self {
            Self::Card => text,
            Self::Item => text.trim(),
        }
    }
}

/// Spec 05 B202: the command text from the first source that exists.
pub(crate) fn command_text_for_call(
    tool_kind: ToolKind,
    title: Option<&str>,
    input_command: Option<String>,
    style: CommandTextStyle,
) -> Option<String> {
    input_command.or_else(|| title_command_text(tool_kind, title, style))
}

pub(crate) fn command_text_from_input(
    input: &serde_json::Value,
    style: CommandTextStyle,
) -> Option<String> {
    let fields = input.as_object()?;
    if let Some(command) = fields
        .get(COMMAND_FIELD)
        .and_then(|value| text_or_text_list(value, style))
    {
        return Some(command);
    }
    let executable = fields
        .get(EXECUTABLE_FIELD)
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())?;
    let mut command = executable.to_owned();
    if let Some(args) = fields
        .get(ARGS_FIELD)
        .and_then(|value| text_or_text_list(value, style))
    {
        command.push_str(PART_SEPARATOR);
        command.push_str(&args);
    }
    Some(command)
}

fn text_or_text_list(value: &serde_json::Value, style: CommandTextStyle) -> Option<String> {
    match value {
        serde_json::Value::String(text) => text_entry(text, style),
        serde_json::Value::Array(items) => {
            let parts: Vec<&str> = items
                .iter()
                .filter_map(serde_json::Value::as_str)
                .map(|text| style.part(text))
                .filter(|text| !is_blank(text))
                .collect();
            if parts.is_empty() {
                None
            } else {
                Some(parts.join(PART_SEPARATOR))
            }
        }
        _ => None,
    }
}

fn text_entry(text: &str, style: CommandTextStyle) -> Option<String> {
    let part = style.part(text);
    if is_blank(part) {
        None
    } else {
        Some(part.to_owned())
    }
}

fn is_blank(text: &str) -> bool {
    text.trim().is_empty()
}

fn title_command_text(
    tool_kind: ToolKind,
    title: Option<&str>,
    style: CommandTextStyle,
) -> Option<String> {
    if tool_kind != ToolKind::Execute {
        return None;
    }
    let title = title?;
    let start = title.find('`')?;
    let after_start = &title[start + 1..];
    let end = after_start.find('`')?;
    let part = style.part(&after_start[..end]);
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
) -> String {
    match kind {
        ApprovalKind::FileChange => file_change_prompt(readable_paths, command_text),
        ApprovalKind::Command => command_text
            .or(title)
            .map(str::to_owned)
            .unwrap_or_else(|| NO_CARD_TEXT.to_owned()),
        ApprovalKind::FileRead => title
            .map(str::to_owned)
            .unwrap_or_else(|| NO_CARD_TEXT.to_owned()),
    }
}

fn file_change_prompt(readable_paths: &[String], command_text: Option<&str>) -> String {
    let mut lines: Vec<String> = readable_paths.to_vec();
    if let Some(command) = command_text {
        lines.push(command.to_owned());
    }
    if lines.is_empty() {
        NO_CARD_TEXT.to_owned()
    } else {
        lines.join("\n")
    }
}
