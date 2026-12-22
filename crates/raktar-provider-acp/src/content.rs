//! Text shown for content blocks that are not plain text (spec 05 B160).

use agent_client_protocol::v1::schema::{
    ContentBlock, EmbeddedResource, EmbeddedResourceResource, ResourceLink, ToolCallContent,
};

use crate::limits::{
    MAX_ADDRESS_CODE_UNITS, MAX_LINK_DESCRIPTION_CODE_UNITS, MAX_MEDIA_TYPE_CODE_UNITS,
    MAX_RESOURCE_TEXT_CODE_UNITS, MAX_TITLE_OR_NAME_CODE_UNITS, MAX_UNKNOWN_KIND_CODE_UNITS,
    cut_utf16, trim_white_space,
};

const KIND_IMAGE: &str = "image";
const KIND_AUDIO: &str = "audio";
const KIND_RESOURCE: &str = "resource";
const KIND_DIFF: &str = "diff";
const KIND_TERMINAL: &str = "terminal";
const KIND_SESSION: &str = "session";
const KIND_OTHER: &str = "other";
const DATA_ADDRESS_PREFIX: &str = "data:";
const FIELD_SEPARATOR: &str = "\n";
const DETAIL_SEPARATOR: &str = ", ";

/// Text shown for one content block of an agent message or a tool call (B160).
pub(crate) fn render_content_block(block: &ContentBlock) -> String {
    match block {
        ContentBlock::Text(text) => text.text.clone(),
        ContentBlock::Image(image) => {
            render_other_block(KIND_IMAGE, Some(&image.mime_type), image.uri.as_deref())
        }
        ContentBlock::Audio(audio) => render_other_block(KIND_AUDIO, Some(&audio.mime_type), None),
        ContentBlock::ResourceLink(link) => render_resource_link(link),
        ContentBlock::Resource(resource) => render_resource(resource),
        _ => render_other_block(KIND_OTHER, None, None),
    }
}

/// Text shown for one tool call content entry.
pub(crate) fn render_tool_content(entry: &ToolCallContent) -> String {
    match entry {
        ToolCallContent::Content(inner) => render_content_block(&inner.content),
        ToolCallContent::Diff(diff) => {
            let path = diff.path.display().to_string();
            render_other_block(KIND_DIFF, None, Some(&path))
        }
        ToolCallContent::Terminal(terminal) => {
            let id = terminal.terminal_id.to_string();
            render_other_block(KIND_TERMINAL, None, Some(&id))
        }
        ToolCallContent::Session(session) => {
            let id = session.session_id.to_string();
            render_other_block(KIND_SESSION, None, Some(&id))
        }
        _ => render_other_block(KIND_OTHER, None, None),
    }
}

pub(crate) fn render_other_block(
    kind: &str,
    mime_type: Option<&str>,
    address: Option<&str>,
) -> String {
    let kind = cut_utf16(trim_white_space(kind), MAX_UNKNOWN_KIND_CODE_UNITS);
    let mut details = Vec::new();
    if let Some(mime_type) = normalized_field(mime_type, MAX_MEDIA_TYPE_CODE_UNITS) {
        details.push(mime_type);
    }
    if let Some(address) = normalized_address(address) {
        details.push(address);
    }
    if details.is_empty() {
        kind.to_owned()
    } else {
        format!("{kind}: {}", details.join(DETAIL_SEPARATOR))
    }
}

fn render_resource_link(link: &ResourceLink) -> String {
    let title_source = link
        .title
        .as_deref()
        .filter(|title| !trim_white_space(title).is_empty())
        .unwrap_or(link.name.as_str());
    let title = cut_utf16(trim_white_space(title_source), MAX_TITLE_OR_NAME_CODE_UNITS);
    let mut parts = Vec::new();
    if !title.is_empty() {
        parts.push(title.to_owned());
    }
    if let Some(description) =
        normalized_field(link.description.as_deref(), MAX_LINK_DESCRIPTION_CODE_UNITS)
    {
        parts.push(description);
    }
    if let Some(address) = normalized_address(Some(link.uri.as_str())) {
        parts.push(address);
    }
    parts.join(FIELD_SEPARATOR)
}

fn render_resource(resource: &EmbeddedResource) -> String {
    match &resource.resource {
        EmbeddedResourceResource::TextResourceContents(text) => {
            cut_utf16(&text.text, MAX_RESOURCE_TEXT_CODE_UNITS).to_owned()
        }
        EmbeddedResourceResource::BlobResourceContents(blob) => {
            render_other_block(KIND_RESOURCE, blob.mime_type.as_deref(), Some(&blob.uri))
        }
        _ => render_other_block(KIND_RESOURCE, None, None),
    }
}

fn normalized_field(value: Option<&str>, limit: usize) -> Option<String> {
    let value = value?;
    let trimmed = trim_white_space(value);
    if trimmed.is_empty() {
        return None;
    }
    Some(cut_utf16(trimmed, limit).to_owned())
}

fn normalized_address(value: Option<&str>) -> Option<String> {
    let value = normalized_field(value, MAX_ADDRESS_CODE_UNITS)?;
    if value.starts_with(DATA_ADDRESS_PREFIX) {
        return None;
    }
    Some(value)
}

#[cfg(test)]
mod tests {
    use super::render_other_block;
    use crate::limits::MAX_UNKNOWN_KIND_CODE_UNITS;

    #[test]
    fn b160_unknown_kind_is_cut_at_128_code_units() {
        let at_bound = "k".repeat(MAX_UNKNOWN_KIND_CODE_UNITS);
        assert_eq!(render_other_block(&at_bound, None, None), at_bound);
        let over = "k".repeat(MAX_UNKNOWN_KIND_CODE_UNITS + 1);
        assert_eq!(
            render_other_block(&over, None, None),
            "k".repeat(MAX_UNKNOWN_KIND_CODE_UNITS)
        );
    }
}
