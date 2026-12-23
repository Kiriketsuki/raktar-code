//! Pure view model for message text parsing, controls and selection.

use std::collections::BTreeSet;
use std::ops::Range;
use std::time::Duration;

use crate::message_text_parser::{Block, ParsedText};

pub const PARSE_MIN_INTERVAL: Duration = Duration::from_millis(100);
pub const COPY_CONFIRMATION_DURATION: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseRequest {
    None,
    Start {
        generation: u64,
        text: String,
        preserve_line_breaks: bool,
    },
    Wait(Duration),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CopyFeedback {
    block: usize,
    until: Duration,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextSelection {
    pub block: usize,
    pub range: Range<usize>,
    pub text: String,
}

#[derive(Debug, Clone)]
pub struct MessageTextModel {
    text: String,
    preserve_line_breaks: bool,
    generation: u64,
    applied_generation: u64,
    in_flight: Option<u64>,
    last_parse_start: Option<Duration>,
    parsed: ParsedText,
    wrap_off: BTreeSet<usize>,
    copy_feedback: Option<CopyFeedback>,
    selection: Option<TextSelection>,
    selection_anchor: Option<(usize, usize)>,
}

impl MessageTextModel {
    pub fn new(preserve_line_breaks: bool) -> Self {
        Self {
            text: String::new(),
            preserve_line_breaks,
            generation: 0,
            applied_generation: 0,
            in_flight: None,
            last_parse_start: None,
            parsed: ParsedText::default(),
            wrap_off: BTreeSet::new(),
            copy_feedback: None,
            selection: None,
            selection_anchor: None,
        }
    }

    pub fn set_text(&mut self, text: impl Into<String>, now: Duration) -> ParseRequest {
        let text = text.into();
        if text == self.text {
            return ParseRequest::None;
        }
        self.text = text;
        self.generation = self.generation.saturating_add(1);
        self.clear_selection();
        self.request_parse(now)
    }

    pub fn set_preserve_line_breaks(&mut self, preserve: bool, now: Duration) -> ParseRequest {
        if preserve == self.preserve_line_breaks {
            return ParseRequest::None;
        }
        self.preserve_line_breaks = preserve;
        self.generation = self.generation.saturating_add(1);
        self.request_parse(now)
    }

    pub fn request_parse(&mut self, now: Duration) -> ParseRequest {
        if self.in_flight.is_some() || self.applied_generation == self.generation {
            return ParseRequest::None;
        }
        if let Some(last) = self.last_parse_start
            && let Some(next) = last.checked_add(PARSE_MIN_INTERVAL)
            && now < next
        {
            return ParseRequest::Wait(next - now);
        }
        self.in_flight = Some(self.generation);
        self.last_parse_start = Some(now);
        ParseRequest::Start {
            generation: self.generation,
            text: self.text.clone(),
            preserve_line_breaks: self.preserve_line_breaks,
        }
    }

    pub fn apply_parse(&mut self, generation: u64, parsed: ParsedText) -> bool {
        if self.in_flight == Some(generation) {
            self.in_flight = None;
        }
        if generation != self.generation {
            return false;
        }
        self.parsed = parsed;
        self.applied_generation = generation;
        self.clear_selection();
        true
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn applied_generation(&self) -> u64 {
        self.applied_generation
    }

    pub fn blocks(&self) -> &[Block] {
        &self.parsed.blocks
    }

    pub fn wrap_enabled(&self, block: usize) -> bool {
        !self.wrap_off.contains(&block)
    }

    pub fn toggle_wrap(&mut self, block: usize) -> bool {
        if self.wrap_off.remove(&block) {
            true
        } else {
            self.wrap_off.insert(block);
            false
        }
    }

    pub fn report_copied(&mut self, block: usize, now: Duration) {
        self.copy_feedback = Some(CopyFeedback {
            block,
            until: now.saturating_add(COPY_CONFIRMATION_DURATION),
        });
    }

    pub fn is_copied(&self, block: usize, now: Duration) -> bool {
        self.copy_feedback
            .is_some_and(|feedback| feedback.block == block && now < feedback.until)
    }

    pub fn expire_copy_feedback(&mut self, now: Duration) -> bool {
        if self
            .copy_feedback
            .is_some_and(|feedback| now >= feedback.until)
        {
            self.copy_feedback = None;
            true
        } else {
            false
        }
    }

    pub fn begin_selection(&mut self, block: usize, index: usize, text: &str) {
        let index = clamp_boundary(text, index);
        self.selection_anchor = Some((block, index));
        self.selection = None;
    }

    pub fn is_selecting(&self) -> bool {
        self.selection_anchor.is_some()
    }

    pub fn extend_selection(&mut self, block: usize, index: usize, text: &str) -> bool {
        let Some((anchor_block, anchor)) = self.selection_anchor else {
            return false;
        };
        if anchor_block != block {
            return false;
        }
        let index = clamp_boundary(text, index);
        if anchor == index {
            self.selection = None;
            return true;
        }
        let start = anchor.min(index);
        let end = anchor.max(index);
        let Some(selected) = text.get(start..end) else {
            return false;
        };
        self.selection = Some(TextSelection {
            block,
            range: start..end,
            text: selected.to_string(),
        });
        true
    }

    pub fn finish_selection(&mut self) {
        self.selection_anchor = None;
    }

    pub fn clear_selection(&mut self) {
        self.selection_anchor = None;
        self.selection = None;
    }

    pub fn selection(&self) -> Option<&TextSelection> {
        self.selection.as_ref()
    }

    pub fn selected_text(&self) -> Option<&str> {
        self.selection
            .as_ref()
            .map(|selection| selection.text.as_str())
    }

    pub fn selection_range(&self, block: usize) -> Option<Range<usize>> {
        self.selection
            .as_ref()
            .filter(|selection| selection.block == block)
            .map(|selection| selection.range.clone())
    }
}

fn clamp_boundary(text: &str, index: usize) -> usize {
    let mut index = index.min(text.len());
    while index > 0 && !text.is_char_boundary(index) {
        index -= 1;
    }
    index
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::message_text_parser::parse_message_text;

    #[test]
    fn b24_parse_is_rate_limited_and_old_results_are_ignored() {
        let mut model = MessageTextModel::new(false);
        let first = model.set_text("one", Duration::ZERO);
        assert!(matches!(first, ParseRequest::Start { generation: 1, .. }));
        assert_eq!(
            model.set_text("two", Duration::from_millis(10)),
            ParseRequest::None
        );
        assert!(!model.apply_parse(1, parse_message_text("one", false)));
        assert!(model.blocks().is_empty());
        assert_eq!(
            model.request_parse(Duration::from_millis(10)),
            ParseRequest::Wait(Duration::from_millis(90))
        );
        let second = model.request_parse(PARSE_MIN_INTERVAL);
        assert!(
            matches!(second, ParseRequest::Start { generation: 2, ref text, .. } if text == "two")
        );
        assert!(model.apply_parse(2, parse_message_text("two", false)));
        assert_eq!(model.generation(), model.applied_generation());
        assert!(matches!(
            model.set_text("three", Duration::from_millis(150)),
            ParseRequest::Wait(_)
        ));
        assert!(matches!(
            model.request_parse(Duration::from_millis(200)),
            ParseRequest::Start { generation: 3, .. }
        ));
    }

    #[test]
    fn b49_wrap_starts_on_and_toggles() {
        let mut model = MessageTextModel::new(false);
        assert!(model.wrap_enabled(0));
        assert!(!model.toggle_wrap(0));
        assert!(!model.wrap_enabled(0));
        assert!(model.toggle_wrap(0));
        assert!(model.wrap_enabled(0));
    }

    #[test]
    fn b61_copy_feedback_uses_the_given_clock() {
        let mut model = MessageTextModel::new(false);
        model.report_copied(0, Duration::ZERO);
        assert!(model.is_copied(0, Duration::from_secs(1)));
        assert!(!model.is_copied(1, Duration::from_secs(1)));
        assert!(!model.is_copied(0, COPY_CONFIRMATION_DURATION));
        assert!(model.expire_copy_feedback(COPY_CONFIRMATION_DURATION));
        assert!(!model.is_copied(0, Duration::from_secs(1)));
    }

    #[test]
    fn b62_selection_stays_in_one_block_and_copies_text() {
        let mut model = MessageTextModel::new(false);
        let text = "héllo";
        model.begin_selection(0, 1, text);
        assert!(model.is_selecting());
        assert!(model.extend_selection(0, 3, text));
        assert_eq!(model.selected_text(), Some("hé"));
        assert_eq!(model.selection_range(0), Some(0..3));
        assert!(!model.extend_selection(1, 4, text));
        model.finish_selection();
        assert!(!model.is_selecting());
        assert_eq!(model.selected_text(), Some("hé"));
        model.begin_selection(0, 0, text);
        model.extend_selection(0, 1, text);
        assert_eq!(model.selected_text(), None);
    }
}
