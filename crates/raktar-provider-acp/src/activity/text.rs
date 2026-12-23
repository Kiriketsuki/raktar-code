use agent_client_protocol::v1::schema::{ContentBlock, ContentChunk};

use crate::content::render_content_block;
use crate::limits::{MAX_MESSAGE_CHUNK_CODE_UNITS, cut_utf16};

use super::{ActivityBody, ActivityItemChange, ActivityKind, ActivityMapper, ActivityStatus};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TextSource {
    AgentMessage,
    UserMessage,
    Reasoning,
}

#[derive(Debug, Clone)]
pub(super) struct OpenText {
    item_id: String,
    kind: ActivityKind,
    source: TextSource,
    message_id: Option<String>,
}

impl ActivityMapper {
    pub(super) fn text_chunk(
        &mut self,
        source: TextSource,
        chunk: &ContentChunk,
    ) -> Vec<ActivityItemChange> {
        let Some(text) = chunk_text(source, chunk) else {
            return Vec::new();
        };
        let mut out = self.close_other_texts(source);
        let message_id = chunk.message_id.as_ref().map(|id| id.to_string());
        if let Some(index) = self
            .open_texts
            .iter()
            .position(|open| open.source == source)
        {
            if same_message(&self.open_texts[index].message_id, &message_id) {
                let open = &self.open_texts[index];
                out.push(text_part_change(open, text, ActivityStatus::Running, true));
                return out;
            }
            let closed = self.open_texts.remove(index);
            out.push(text_end_change(&closed, ActivityStatus::Completed));
        }
        let kind = match source {
            TextSource::Reasoning => ActivityKind::Reasoning,
            _ => ActivityKind::Message,
        };
        let open = OpenText {
            item_id: self.allocate_id(),
            kind,
            source,
            message_id,
        };
        out.push(text_part_change(&open, text, ActivityStatus::Running, true));
        self.open_texts.push(open);
        out
    }

    fn close_other_texts(&mut self, keep: TextSource) -> Vec<ActivityItemChange> {
        let open_texts = std::mem::take(&mut self.open_texts);
        let mut changes = Vec::new();
        for open in open_texts {
            if open.source == keep {
                self.open_texts.push(open);
            } else {
                changes.push(text_end_change(&open, ActivityStatus::Completed));
            }
        }
        changes
    }

    pub(super) fn close_texts(&mut self, status: ActivityStatus) -> Vec<ActivityItemChange> {
        std::mem::take(&mut self.open_texts)
            .iter()
            .map(|open| text_end_change(open, status))
            .collect()
    }
}

fn chunk_text(source: TextSource, chunk: &ContentChunk) -> Option<String> {
    match source {
        TextSource::AgentMessage => {
            let rendered = render_content_block(&chunk.content);
            let cut = cut_utf16(&rendered, MAX_MESSAGE_CHUNK_CODE_UNITS);
            if cut.is_empty() {
                return None;
            }
            Some(cut.to_owned())
        }
        TextSource::Reasoning | TextSource::UserMessage => {
            let text = text_content(&chunk.content)?;
            if source == TextSource::Reasoning && text.is_empty() {
                return None;
            }
            Some(text.to_owned())
        }
    }
}

fn text_content(content: &ContentBlock) -> Option<&str> {
    match content {
        ContentBlock::Text(text) => Some(&text.text),
        _ => None,
    }
}

fn same_message(left: &Option<String>, right: &Option<String>) -> bool {
    match (left, right) {
        (Some(left), Some(right)) => left == right,
        _ => true,
    }
}

fn text_part_change(
    open: &OpenText,
    text: String,
    status: ActivityStatus,
    streaming: bool,
) -> ActivityItemChange {
    ActivityItemChange {
        item_id: open.item_id.clone(),
        kind: open.kind,
        status,
        streaming,
        body: ActivityBody::TextPart { text },
    }
}

fn text_end_change(open: &OpenText, status: ActivityStatus) -> ActivityItemChange {
    ActivityItemChange {
        item_id: open.item_id.clone(),
        kind: open.kind,
        status,
        streaming: false,
        body: ActivityBody::TextPart {
            text: String::new(),
        },
    }
}
