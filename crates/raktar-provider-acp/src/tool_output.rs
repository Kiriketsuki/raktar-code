//! Tool call output and input text and their limits (spec 05 B171 to B180).

use agent_client_protocol::v1::schema::{ContentBlock, ToolCallContent, ToolKind};
use serde_json::{Map, Value};

use crate::approval::{CommandTextStyle, command_text_for_call, command_text_from_input};
use crate::content::render_content_block;
use crate::limits::{trim_white_space, utf16_length};

/// Maximum UTF-16 code units kept for one tool output text or raw output field (B177).
pub const MAX_TOOL_OUTPUT_CODE_UNITS: usize = 8_000;
/// Maximum UTF-8 bytes of one tool output that a person sees (B178).
pub const MAX_TOOL_OUTPUT_BYTES: usize = 262_144;
/// Marker placed in front of a cut tool output tail (B177).
pub const TOOL_OUTPUT_TAIL_MARKER: &str = "[earlier output is missing]\n";
/// Marker placed at the end of an output cut at the byte limit (B178).
pub const TOOL_OUTPUT_END_MARKER: &str = "\n[rest of output is missing]";

const FIELD_SEPARATOR: &str = "\n";
const DETAIL_SEPARATOR: &str = ", ";
const STDOUT_FIELD: &str = "stdout";
const STDERR_FIELD: &str = "stderr";
const OUTPUT_FIELD: &str = "output";
const CONTENT_FIELD: &str = "content";
const TEXT_FIELD: &str = "text";
const MESSAGE_FIELD: &str = "message";
const RESULT_FIELD: &str = "result";
const STRUCTURED_CONTENT_FIELD: &str = "structuredContent";
const IS_ERROR_FIELD: &str = "isError";
const META_FIELD: &str = "_meta";
const TYPE_FIELD: &str = "type";
const BLOCK_TYPE_TEXT: &str = "text";
const COMMAND_TEXT_FIELDS: [&str; 6] = [
    STDOUT_FIELD,
    STDERR_FIELD,
    OUTPUT_FIELD,
    CONTENT_FIELD,
    TEXT_FIELD,
    MESSAGE_FIELD,
];
const BOUNDED_RAW_FIELDS: [&str; 4] = [CONTENT_FIELD, STDOUT_FIELD, STDERR_FIELD, OUTPUT_FIELD];
const MCP_RESULT_FIELDS: [&str; 4] = [
    CONTENT_FIELD,
    STRUCTURED_CONTENT_FIELD,
    IS_ERROR_FIELD,
    META_FIELD,
];
const BLOCK_DETAIL_FIELDS: [&str; 7] = [
    "mimeType",
    "mime_type",
    "uri",
    "name",
    "title",
    "description",
    "id",
];
const DIFF_KIND: &str = "diff";
const TERMINAL_KIND: &str = "terminal";
const SESSION_KIND: &str = "session";
const OTHER_KIND: &str = "other";

/// Build the bounded output of one tool item from its last sources (B171).
pub(crate) fn build_tool_output(
    command: bool,
    raw_output: Option<&Value>,
    content: &[ToolCallContent],
) -> Option<String> {
    let bounded_raw = raw_output.map(bound_raw_output_fields);
    let output = if command {
        command_output(bounded_raw.as_ref(), content)
    } else {
        generic_output(bounded_raw.as_ref(), content)
    };
    output.map(limit_output_bytes)
}

/// Build the input text of one tool call, cut at the byte limit (B180, B202).
pub(crate) fn build_tool_input(
    command: bool,
    input_command: Option<&str>,
    generic_input: Option<&str>,
    title: Option<&str>,
    previous_command: Option<&str>,
) -> Option<String> {
    if command {
        command_item_input(input_command, title, previous_command)
    } else {
        generic_input.map(str::to_owned)
    }
}

/// Spec 05 B202 and B180: the command text of one input for a command item.
pub(crate) fn command_input_text(raw_input: &Value) -> Option<String> {
    command_text_from_input(raw_input, CommandTextStyle::Item).map(limit_output_bytes)
}

/// Spec 05 B180: the input text of a generic tool item.
pub(crate) fn generic_input_text(raw_input: &Value) -> String {
    let text = match raw_input {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    };
    limit_output_bytes(text)
}

fn command_item_input(
    input_command: Option<&str>,
    title: Option<&str>,
    previous_command: Option<&str>,
) -> Option<String> {
    let resolved = command_text_for_call(
        ToolKind::Execute,
        title,
        input_command.map(str::to_owned),
        CommandTextStyle::Item,
    );
    match resolved {
        Some(text) => Some(limit_output_bytes(text)),
        None => previous_command.map(str::to_owned),
    }
}

fn bound_raw_output_fields(value: &Value) -> Value {
    let Value::Object(map) = value else {
        return value.clone();
    };
    let mut bounded = map.clone();
    for field in BOUNDED_RAW_FIELDS {
        if let Some(Value::String(text)) = map.get(field) {
            bounded.insert(field.to_owned(), Value::String(bound_raw_field(text)));
        }
    }
    Value::Object(bounded)
}

fn command_output(raw_output: Option<&Value>, content: &[ToolCallContent]) -> Option<String> {
    if let Some(raw) = raw_output
        && let Some(text) = command_raw_text(raw)
    {
        return Some(text);
    }
    content_entries_output(content, false)
}

fn command_raw_text(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => non_blank_text(text),
        Value::Array(items) => command_list_text(items),
        Value::Object(map) => command_record_text(map),
        _ => None,
    }
}

fn command_list_text(items: &[Value]) -> Option<String> {
    let lines: Vec<String> = items.iter().filter_map(command_raw_text).collect();
    join_lines(lines)
}

fn command_record_text(map: &Map<String, Value>) -> Option<String> {
    let first = COMMAND_TEXT_FIELDS.iter().find_map(|field| {
        let value = map.get(*field)?.as_str()?;
        if trim_white_space(value).is_empty() {
            return None;
        }
        Some((*field, value))
    });
    if let Some((field, value)) = first {
        return Some(command_field_output(map, field, value));
    }
    match map.get(RESULT_FIELD) {
        Some(Value::Object(result)) => command_record_text(result),
        _ => None,
    }
}

fn command_field_output(map: &Map<String, Value>, field: &str, value: &str) -> String {
    if field != STDOUT_FIELD {
        return value.to_owned();
    }
    let stderr = map
        .get(STDERR_FIELD)
        .and_then(Value::as_str)
        .filter(|text| !trim_white_space(text).is_empty());
    match stderr {
        Some(stderr) => format!("{value}{FIELD_SEPARATOR}{stderr}"),
        None => value.to_owned(),
    }
}

fn bound_raw_field(value: &str) -> String {
    if utf16_length(value) <= MAX_TOOL_OUTPUT_CODE_UNITS {
        return value.to_owned();
    }
    let tail = tail_utf16(value, MAX_TOOL_OUTPUT_CODE_UNITS);
    format!("{TOOL_OUTPUT_TAIL_MARKER}{tail}")
}

fn content_entries_output(
    entries: &[ToolCallContent],
    include_other_entries: bool,
) -> Option<String> {
    let mut texts = Vec::new();
    for entry in entries {
        if let Some(text) = entry_text(entry, include_other_entries)
            && !trim_white_space(&text).is_empty()
        {
            texts.push(text);
        }
    }
    if texts.is_empty() {
        return None;
    }
    bound_content_texts(&texts)
}

fn entry_text(entry: &ToolCallContent, include_other_entries: bool) -> Option<String> {
    match entry {
        ToolCallContent::Content(inner) => Some(render_content_block(&inner.content)),
        ToolCallContent::Diff(diff) if include_other_entries => {
            Some(format!("{DIFF_KIND}: {}", diff.path.display()))
        }
        ToolCallContent::Terminal(terminal) if include_other_entries => {
            Some(format!("{TERMINAL_KIND}: {}", terminal.terminal_id))
        }
        ToolCallContent::Session(session) if include_other_entries => {
            Some(format!("{SESSION_KIND}: {}", session.session_id))
        }
        ToolCallContent::Diff(_) | ToolCallContent::Terminal(_) | ToolCallContent::Session(_) => {
            None
        }
        _ if include_other_entries => Some(OTHER_KIND.to_owned()),
        _ => None,
    }
}

fn bound_content_texts(texts: &[String]) -> Option<String> {
    let trimmed: Vec<&str> = texts
        .iter()
        .map(|text| trim_white_space(text))
        .filter(|text| !text.is_empty())
        .collect();
    let joined = trimmed.join(FIELD_SEPARATOR);
    if utf16_length(&joined) > MAX_TOOL_OUTPUT_CODE_UNITS {
        let tail = tail_utf16(&joined, MAX_TOOL_OUTPUT_CODE_UNITS);
        return Some(format!("{TOOL_OUTPUT_TAIL_MARKER}{tail}"));
    }
    let mut parts = Vec::new();
    for text in texts {
        let kept = if utf16_length(text) > MAX_TOOL_OUTPUT_CODE_UNITS {
            trim_white_space(text)
        } else {
            text.as_str()
        };
        if !trim_white_space(kept).is_empty() {
            parts.push(kept.to_owned());
        }
    }
    join_lines(parts)
}

fn generic_output(raw_output: Option<&Value>, content: &[ToolCallContent]) -> Option<String> {
    match raw_output {
        Some(raw) => generic_raw_output(raw),
        None => content_entries_output(content, true),
    }
}

fn generic_raw_output(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => non_blank_text(text),
        Value::Array(items) if items.is_empty() => None,
        Value::Array(items) => generic_list_output(value, items),
        Value::Object(map) => generic_object_output(value, map),
        _ => Some(value.to_string()),
    }
}

fn generic_list_output(value: &Value, items: &[Value]) -> Option<String> {
    let mut lines = Vec::new();
    for item in items {
        let Some(text) = raw_list_text_item(item) else {
            return Some(value.to_string());
        };
        lines.push(text);
    }
    let kept: Vec<String> = lines
        .into_iter()
        .filter(|text| !trim_white_space(text).is_empty())
        .collect();
    join_lines(kept)
}

fn raw_list_text_item(item: &Value) -> Option<String> {
    match item {
        Value::String(text) => Some(text.clone()),
        Value::Object(map) => {
            if map.get(TYPE_FIELD).and_then(Value::as_str) != Some(BLOCK_TYPE_TEXT) {
                return None;
            }
            let text = map.get(TEXT_FIELD).and_then(Value::as_str)?;
            Some(text.to_owned())
        }
        _ => None,
    }
}

fn generic_object_output(value: &Value, map: &Map<String, Value>) -> Option<String> {
    if map.is_empty() {
        return None;
    }
    if let Some(record) = mcp_wrapped_record(map) {
        return mcp_output_from_record(record, false);
    }
    if is_mcp_result_record(map) {
        return mcp_output_from_record(map, true);
    }
    Some(value.to_string())
}

fn is_mcp_result_record(map: &Map<String, Value>) -> bool {
    map.contains_key(CONTENT_FIELD)
        && map
            .keys()
            .all(|key| MCP_RESULT_FIELDS.contains(&key.as_str()))
}

fn mcp_wrapped_record(map: &Map<String, Value>) -> Option<&Map<String, Value>> {
    let Value::Object(record) = map.get(RESULT_FIELD)? else {
        return None;
    };
    is_mcp_result_record(record).then_some(record)
}

fn mcp_output_from_record(record: &Map<String, Value>, content_first: bool) -> Option<String> {
    if content_first {
        let content = mcp_content_output(record);
        if content.has_text {
            return content.rendered;
        }
        structured_content_text(record).or(content.rendered)
    } else {
        structured_content_text(record).or_else(|| mcp_content_output(record).rendered)
    }
}

struct McpContentOutput {
    has_text: bool,
    rendered: Option<String>,
}

fn mcp_content_output(record: &Map<String, Value>) -> McpContentOutput {
    let Some(value) = record.get(CONTENT_FIELD) else {
        return McpContentOutput {
            has_text: false,
            rendered: None,
        };
    };
    match value {
        Value::String(text) => {
            let has_text = !trim_white_space(text).is_empty();
            McpContentOutput {
                has_text,
                rendered: non_blank_text(text),
            }
        }
        Value::Array(blocks) => mcp_content_blocks_output(blocks),
        Value::Object(_) => mcp_block_output(value),
        _ => McpContentOutput {
            has_text: false,
            rendered: None,
        },
    }
}

fn mcp_content_blocks_output(blocks: &[Value]) -> McpContentOutput {
    let mut has_text = false;
    let mut lines = Vec::new();
    for block in blocks {
        let rendered = mcp_block_output(block);
        has_text = has_text || rendered.has_text;
        if let Some(line) = rendered.rendered {
            lines.push(line);
        }
    }
    McpContentOutput {
        has_text,
        rendered: join_lines(lines),
    }
}

fn mcp_block_output(block: &Value) -> McpContentOutput {
    match block {
        Value::String(text) => McpContentOutput {
            has_text: !trim_white_space(text).is_empty(),
            rendered: non_blank_text(text),
        },
        Value::Object(map) => {
            if map.get(TYPE_FIELD).and_then(Value::as_str) == Some(BLOCK_TYPE_TEXT) {
                let text = map.get(TEXT_FIELD).and_then(Value::as_str);
                return McpContentOutput {
                    has_text: text.is_some_and(|value| !trim_white_space(value).is_empty()),
                    rendered: text.and_then(non_blank_text),
                };
            }
            let rendered = match serde_json::from_value::<ContentBlock>(block.clone()) {
                Ok(parsed) => {
                    let rendered = render_content_block(&parsed);
                    non_blank_text(&rendered)
                }
                Err(_) => fallback_block_text(map),
            };
            McpContentOutput {
                has_text: false,
                rendered,
            }
        }
        _ => McpContentOutput {
            has_text: false,
            rendered: None,
        },
    }
}

fn fallback_block_text(map: &Map<String, Value>) -> Option<String> {
    let kind = map
        .get(TYPE_FIELD)
        .and_then(Value::as_str)
        .map(trim_white_space)
        .filter(|kind| !kind.is_empty())
        .unwrap_or(OTHER_KIND);
    let mut details = Vec::new();
    for field in BLOCK_DETAIL_FIELDS {
        if let Some(text) = map.get(field).and_then(Value::as_str) {
            let trimmed = trim_white_space(text);
            if !trimmed.is_empty() {
                details.push(trimmed);
            }
        }
    }
    if details.is_empty() {
        Some(kind.to_owned())
    } else {
        Some(format!("{kind}: {}", details.join(DETAIL_SEPARATOR)))
    }
}

fn structured_content_text(record: &Map<String, Value>) -> Option<String> {
    let value = record.get(STRUCTURED_CONTENT_FIELD)?;
    if is_empty_structured_content(value) {
        return None;
    }
    Some(value.to_string())
}

fn is_empty_structured_content(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(text) => text.is_empty(),
        Value::Array(items) => items.is_empty(),
        Value::Object(map) => map.is_empty(),
        _ => false,
    }
}

fn non_blank_text(text: &str) -> Option<String> {
    if trim_white_space(text).is_empty() {
        None
    } else {
        Some(text.to_owned())
    }
}

fn join_lines(lines: Vec<String>) -> Option<String> {
    if lines.is_empty() {
        None
    } else {
        Some(lines.join(FIELD_SEPARATOR))
    }
}

fn limit_output_bytes(output: String) -> String {
    if output.len() <= MAX_TOOL_OUTPUT_BYTES {
        return output;
    }
    let prefix_limit = MAX_TOOL_OUTPUT_BYTES.saturating_sub(TOOL_OUTPUT_END_MARKER.len());
    let prefix = cut_utf8(&output, prefix_limit);
    format!("{prefix}{TOOL_OUTPUT_END_MARKER}")
}

fn cut_utf8(text: &str, limit: usize) -> &str {
    if text.len() <= limit {
        return text;
    }
    let mut end = limit;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    text.get(..end).unwrap_or_default()
}

fn tail_utf16(text: &str, limit: usize) -> &str {
    let mut units = 0usize;
    let mut start = text.len();
    for (index, character) in text.char_indices().rev() {
        let next = units.saturating_add(character.len_utf16());
        if next > limit {
            break;
        }
        units = next;
        start = index;
    }
    text.get(start..).unwrap_or_default()
}
