//! Pure copy feedback and text selection rules for notices. Spec 08 B72 and A38.

use std::fmt;
use std::ops::Range;
use std::time::Duration;

pub const NOTICE_COPIED_DURATION: Duration = Duration::from_secs(2);
pub const COPY_REASON_LABEL: &str = "Copy";
pub const COPIED_REASON_LABEL: &str = "Copied";
pub const COPY_REASON_ARIA_LABEL: &str = "Copy reason";

/// Return the visible label for the shared notice reason copy control.
pub const fn notice_copy_label(copied: bool) -> &'static str {
    if copied {
        COPIED_REASON_LABEL
    } else {
        COPY_REASON_LABEL
    }
}

/// Clamp a byte offset down to a valid UTF-8 character boundary in `text`.
pub fn clamp_char_boundary(text: &str, offset: usize) -> usize {
    let mut index = offset.min(text.len());
    while index > 0 && !text.is_char_boundary(index) {
        index = index.saturating_sub(1);
    }
    index
}

/// Track short-lived copied feedback for one notice copy control.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct NoticeCopyFeedback {
    copied_id: Option<String>,
    until: Option<Duration>,
}

impl fmt::Debug for NoticeCopyFeedback {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Never print notice identifiers or reason text in debug output.
        formatter
            .debug_struct("NoticeCopyFeedback")
            .field("active", &self.copied_id.is_some())
            .field("until", &self.until)
            .finish()
    }
}

impl NoticeCopyFeedback {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn mark_copied(&mut self, id: &str, now: Duration) {
        self.copied_id = Some(id.to_string());
        self.until = Some(now.saturating_add(NOTICE_COPIED_DURATION));
    }

    pub fn is_copied(&self, id: &str, now: Duration) -> bool {
        self.copied_id.as_deref() == Some(id) && self.until.is_some_and(|until| now < until)
    }

    pub fn expire(&mut self, now: Duration) -> bool {
        if self.until.is_some_and(|until| now >= until) {
            self.copied_id = None;
            self.until = None;
            true
        } else {
            false
        }
    }

    pub fn clear_if_id(&mut self, id: &str) {
        if self.copied_id.as_deref() == Some(id) {
            self.copied_id = None;
            self.until = None;
        }
    }
}

/// Track pointer drag selection across one notice text block.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct NoticeTextSelection {
    active_id: Option<String>,
    anchor: usize,
    head: usize,
    selecting: bool,
}

impl fmt::Debug for NoticeTextSelection {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Never print notice text or identifiers in debug output.
        formatter
            .debug_struct("NoticeTextSelection")
            .field("has_active", &self.active_id.is_some())
            .field("anchor", &self.anchor)
            .field("head", &self.head)
            .field("selecting", &self.selecting)
            .finish()
    }
}

impl NoticeTextSelection {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn begin(&mut self, id: &str, byte_offset: usize, text: &str) {
        let clamped = clamp_char_boundary(text, byte_offset);
        self.active_id = Some(id.to_string());
        self.anchor = clamped;
        self.head = clamped;
        self.selecting = true;
    }

    pub fn extend(&mut self, id: &str, byte_offset: usize, text: &str) -> bool {
        if !self.selecting || self.active_id.as_deref() != Some(id) {
            return false;
        }
        let clamped = clamp_char_boundary(text, byte_offset);
        if self.head == clamped {
            return false;
        }
        self.head = clamped;
        true
    }

    pub fn finish(&mut self) {
        self.selecting = false;
    }

    pub fn selected_range(&self, id: &str, text: &str) -> Option<Range<usize>> {
        if self.active_id.as_deref() != Some(id) {
            return None;
        }
        let anchor = clamp_char_boundary(text, self.anchor);
        let head = clamp_char_boundary(text, self.head);
        let start = anchor.min(head);
        let end = anchor.max(head);
        (start < end).then_some(start..end)
    }

    pub fn selected_text<'a>(&self, id: &str, text: &'a str) -> Option<&'a str> {
        let range = self.selected_range(id, text)?;
        text.get(range)
    }

    pub fn clear(&mut self) {
        self.active_id = None;
        self.anchor = 0;
        self.head = 0;
        self.selecting = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_label_matches_feedback_state() {
        assert_eq!(notice_copy_label(false), COPY_REASON_LABEL);
        assert_eq!(notice_copy_label(true), COPIED_REASON_LABEL);
    }

    #[test]
    fn feedback_marks_expires_and_clears_by_id() {
        let mut feedback = NoticeCopyFeedback::new();
        feedback.mark_copied("n1", Duration::from_secs(1));
        assert!(feedback.is_copied("n1", Duration::from_secs(1)));
        assert!(feedback.is_copied("n1", Duration::from_millis(2999)));
        assert!(!feedback.is_copied("n2", Duration::from_secs(1)));
        assert!(!feedback.is_copied("n1", Duration::from_secs(3)));
        assert!(!feedback.expire(Duration::from_millis(2999)));
        assert!(feedback.expire(Duration::from_secs(3)));
        assert!(!feedback.expire(Duration::from_secs(4)));
        feedback.mark_copied("n1", Duration::ZERO);
        feedback.clear_if_id("n2");
        assert!(feedback.is_copied("n1", Duration::ZERO));
        feedback.clear_if_id("n1");
        assert!(!feedback.is_copied("n1", Duration::ZERO));
    }

    #[test]
    fn selection_clamps_utf8_and_supports_reverse_drag() {
        let text = "aé中z";
        let mut sel = NoticeTextSelection::new();
        sel.begin("n1", 2, text);
        assert_eq!(sel.selected_text("n1", text), None);
        assert!(sel.extend("n1", 5, text));
        assert_eq!(sel.selected_range("n1", text), Some(1..3));
        assert_eq!(sel.selected_text("n1", text), Some("é"));
        assert!(!sel.extend("n2", 6, text));
        assert!(sel.extend("n1", 0, text));
        assert_eq!(sel.selected_text("n1", text), Some("a"));
        assert!(sel.extend("n1", 999, text));
        assert_eq!(sel.selected_text("n1", text), Some("é中z"));
        sel.finish();
        assert!(!sel.extend("n1", 0, text));
        assert_eq!(sel.selected_text("n1", text), Some("é中z"));
        sel.clear();
        assert_eq!(sel.selected_text("n1", text), None);
    }

    #[test]
    fn debug_output_redacts_ids_and_text() {
        let secret = "secret-user-path";
        let mut feedback = NoticeCopyFeedback::new();
        feedback.mark_copied(secret, Duration::ZERO);
        assert!(!format!("{feedback:?}").contains(secret));
        let mut sel = NoticeTextSelection::new();
        sel.begin(secret, 0, secret);
        assert!(!format!("{sel:?}").contains(secret));
    }
}
