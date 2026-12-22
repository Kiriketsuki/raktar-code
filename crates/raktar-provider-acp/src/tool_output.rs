//! Tool call output text shaping for spec 05 input limits and B160.

use agent_client_protocol::v1::schema::{ContentBlock, ToolCallContent};

use crate::content::{render_content_block, render_tool_content};
use crate::limits::{
    MAX_TOOL_OUTPUT_TAIL_CODE_UNITS, TOOL_OUTPUT_TAIL_MARKER, tail_utf16, trim_white_space,
    utf16_length,
};

const OUTPUT_PART_SEPARATOR: &str = "\n";

pub(crate) fn tool_output(
    content: &[ToolCallContent],
    raw_output: Option<String>,
) -> Option<String> {
    let mut texts = Vec::new();
    for entry in content {
        match entry {
            ToolCallContent::Content(inner) => match &inner.content {
                ContentBlock::Text(text) => {
                    texts.push(trim_white_space(&text.text).to_owned());
                }
                _ => texts.push(render_content_block(&inner.content)),
            },
            _ => texts.push(render_tool_content(entry)),
        }
    }
    if texts.is_empty() {
        raw_output.map(|text| bound_raw_output(&text))
    } else {
        Some(bounded_output_tail(
            &texts.join(OUTPUT_PART_SEPARATOR),
            true,
        ))
    }
}

pub(crate) fn bound_raw_output(raw: &str) -> String {
    bounded_output_tail(raw, false)
}

fn bounded_output_tail(text: &str, trim: bool) -> String {
    let source = if trim { trim_white_space(text) } else { text };
    if utf16_length(source) <= MAX_TOOL_OUTPUT_TAIL_CODE_UNITS {
        return source.to_owned();
    }
    let tail = tail_utf16(source, MAX_TOOL_OUTPUT_TAIL_CODE_UNITS);
    format!("{TOOL_OUTPUT_TAIL_MARKER}{tail}")
}
