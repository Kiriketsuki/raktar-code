//! Pure timeline selection state and block extraction on `TimelineModel`.

use std::ops::Range;

use crate::approval_card::{ApprovalCard, ApprovalKind};
use crate::approval_text::ApprovalText;
use crate::message_text_parser::parse_message_text;
use crate::message_text_prepared::prepare_text;
use crate::texts;
use crate::timeline_rows::TimelineRow;
use crate::timeline_selection::TimelineSelection;
use crate::tool_rows::{ToolRow, ToolRowKind};

use super::TimelineModel;

pub const REASONING_BLOCK_OFFSET: usize = 1;

impl TimelineModel {
    pub fn selection(&self) -> &TimelineSelection {
        &self.selection
    }

    pub fn has_selection(&self) -> bool {
        self.selection.has_selection()
    }

    pub fn is_selecting(&self) -> bool {
        self.selection.is_dragging()
    }

    pub fn row_order(&self, row_id: &str) -> Option<usize> {
        self.row_positions.get(row_id).copied()
    }

    pub fn clear_selection(&mut self) -> bool {
        self.selection.clear()
    }

    pub fn finish_selection(&mut self) -> bool {
        self.selection.finish_drag()
    }

    pub fn begin_selection(
        &mut self,
        row_id: &str,
        block_index: usize,
        byte_offset: usize,
        block_text: &str,
        click_count: usize,
        shift: bool,
    ) -> bool {
        self.selection.begin_press(
            row_id,
            block_index,
            byte_offset,
            block_text,
            click_count,
            shift,
        )
    }

    pub fn extend_selection(
        &mut self,
        row_id: &str,
        block_index: usize,
        byte_offset: usize,
        block_text: &str,
    ) -> bool {
        let positions = &self.row_positions;
        self.selection
            .extend_drag(row_id, block_index, byte_offset, block_text, |id| {
                positions.get(id).copied()
            })
    }

    pub fn selection_range_for_block(
        &self,
        row_id: &str,
        block_index: usize,
        block_text: &str,
    ) -> Option<Range<usize>> {
        self.selection
            .range_for_block(row_id, block_index, block_text, |id| {
                self.row_positions.get(id).copied()
            })
    }

    pub fn selection_row_span(&self) -> Option<(usize, usize)> {
        let ((start_row, _), (end_row, _)) = self
            .selection
            .ordered_endpoints(|id| self.row_positions.get(id).copied())?;
        Some((start_row, end_row))
    }

    pub fn selected_text(&self) -> Option<String> {
        self.selected_text_with_blocks(|_| None)
    }

    pub fn selected_text_with_blocks(
        &self,
        mut override_blocks: impl FnMut(&TimelineRow) -> Option<Vec<(usize, String)>>,
    ) -> Option<String> {
        self.selection.selected_text(
            |id| self.row_positions.get(id).copied(),
            |row_index| match self.rows.get(row_index) {
                Some(row) => {
                    override_blocks(row).unwrap_or_else(|| self.row_selectable_blocks(row))
                }
                None => Vec::new(),
            },
        )
    }

    pub fn row_selectable_blocks(&self, row: &TimelineRow) -> Vec<(usize, String)> {
        match row {
            TimelineRow::User(message) => message_blocks(&message.text, true, false),
            TimelineRow::Assistant(message) => {
                message_blocks(&message.text, false, message.empty_response)
            }
            TimelineRow::Tool(tool) => self.tool_blocks(tool),
            TimelineRow::Fold(fold) => fold_blocks(fold.above.as_deref(), &fold.label),
            TimelineRow::Approval(approval) => approval_blocks(approval),
        }
    }

    pub(super) fn reconcile_selection(&mut self) {
        let positions = &self.row_positions;
        let _ = self
            .selection
            .reconcile_rows(|id| positions.contains_key(id));
    }

    fn tool_blocks(&self, tool: &ToolRow) -> Vec<(usize, String)> {
        let open = tool.has_detail && self.open_rows.contains(&tool.item_id);
        let mut blocks = vec![(0, tool.display_label(open))];
        let mut next = 1usize;
        if matches!(
            tool.kind,
            ToolRowKind::Notice | ToolRowKind::Error | ToolRowKind::InterruptedRun
        ) && let Some(text) = tool.text.as_ref()
        {
            blocks.push((next, text.to_string()));
            next = next.saturating_add(1);
        }
        if !open {
            return blocks;
        }
        if tool.kind == ToolRowKind::Reasoning {
            self.push_reasoning_blocks(&tool.item_id, &mut blocks);
            return blocks;
        }
        self.push_plain_tool_blocks(tool, next, &mut blocks);
        blocks
    }

    fn push_reasoning_blocks(&self, item_id: &str, blocks: &mut Vec<(usize, String)>) {
        let Some(detail) = self.tool_detail(item_id) else {
            return;
        };
        let Some(section) = detail.first() else {
            return;
        };
        for (leaf_id, text) in prepared_blocks(&section.text, false) {
            blocks.push((REASONING_BLOCK_OFFSET.saturating_add(leaf_id), text));
        }
    }

    fn push_plain_tool_blocks(
        &self,
        tool: &ToolRow,
        mut next: usize,
        blocks: &mut Vec<(usize, String)>,
    ) {
        if let Some(detail) = self.tool_detail(&tool.item_id) {
            for section in detail.iter() {
                if let Some(label) = section.label.as_ref() {
                    blocks.push((next, label.to_string()));
                    next = next.saturating_add(1);
                }
                blocks.push((next, section.text.to_string()));
                next = next.saturating_add(1);
            }
        }
        if tool.kind == ToolRowKind::FileChange {
            for path in &tool.changed_files {
                blocks.push((next, ApprovalText::parse(path).display_text()));
                next = next.saturating_add(1);
            }
        }
    }
}

fn message_blocks(
    text: &str,
    preserve_line_breaks: bool,
    empty_response: bool,
) -> Vec<(usize, String)> {
    if empty_response {
        return vec![(0, texts::TIMELINE_EMPTY_RESPONSE_NOTE.to_string())];
    }
    if text.is_empty() {
        return Vec::new();
    }
    prepared_blocks(text, preserve_line_breaks)
}

fn prepared_blocks(text: &str, preserve_line_breaks: bool) -> Vec<(usize, String)> {
    let parsed = parse_message_text(text, preserve_line_breaks);
    let prepared = prepare_text(&parsed);
    prepared
        .leaves()
        .map(|(id, leaf)| (id, leaf.text.to_string()))
        .collect()
}

fn fold_blocks(above: Option<&str>, label: &str) -> Vec<(usize, String)> {
    match above {
        Some(above) => vec![(0, above.to_string()), (1, label.to_string())],
        None => vec![(0, label.to_string())],
    }
}

fn approval_blocks(approval: &crate::approval_card::ApprovalRow) -> Vec<(usize, String)> {
    let kind = ApprovalKind::from_wire(&approval.kind)
        .kind_word()
        .to_string();
    let detail = ApprovalText::parse(ApprovalCard::detail_source(approval)).display_text();
    let mut blocks = vec![(0, kind), (1, detail)];
    if approval.shows_card()
        && approval.pending.is_some()
        && let Some(reason) = ApprovalCard::reason_source(approval)
    {
        blocks.push((2, ApprovalText::parse(reason).display_text()));
    }
    blocks
}
