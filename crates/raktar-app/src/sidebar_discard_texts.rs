//! Texts of the sidebar discard controls, draft mark, undo control and notices.
//! Spec 09 B70 to B72 and A36, A39.

pub const DISCARD_SYMBOL: &str = "×";
pub const DISCARD_DRAFT_LABEL: &str = "Discard draft";
pub const DISCARD_THREAD_TEXT_LABEL: &str = "Discard unsent text";
pub const THREAD_DRAFT_MARK: &str = "Draft";
pub const THREAD_DRAFT_MARK_ARIA_LABEL: &str = "Unsent draft";
pub const UNDO_LABEL: &str = "Undo";
pub const UNDO_ARIA_LABEL_ONE: &str = "Undo discard";
pub const UNDO_CONFLICT_NOTICE_ID: &str = "sidebar-discard-undo-conflict";
pub const UNDO_CONFLICT_NOTICE_ONE: &str =
    "Could not undo discarded text: the composer already holds new text.";

pub fn undo_button_label(count: usize) -> String {
    if count <= 1 {
        UNDO_LABEL.to_string()
    } else {
        format!("{UNDO_LABEL} ({count})")
    }
}

pub fn undo_aria_label(count: usize) -> String {
    if count <= 1 {
        UNDO_ARIA_LABEL_ONE.to_string()
    } else {
        format!("Undo {count} discards")
    }
}

pub fn undo_conflict_notice_text(conflict_count: usize) -> String {
    if conflict_count <= 1 {
        UNDO_CONFLICT_NOTICE_ONE.to_string()
    } else {
        format!(
            "Could not undo {conflict_count} discarded texts: their composers already hold new text."
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn b70_b71_b72_discard_and_undo_texts_cover_single_and_multiple_items() {
        assert_eq!(DISCARD_SYMBOL, "×");
        assert_eq!(DISCARD_DRAFT_LABEL, "Discard draft");
        assert_eq!(DISCARD_THREAD_TEXT_LABEL, "Discard unsent text");
        assert_eq!(THREAD_DRAFT_MARK, "Draft");
        assert_eq!(undo_button_label(1), "Undo");
        assert_eq!(undo_button_label(2), "Undo (2)");
        assert_eq!(undo_aria_label(1), "Undo discard");
        assert_eq!(undo_aria_label(3), "Undo 3 discards");
        assert_eq!(undo_conflict_notice_text(1), UNDO_CONFLICT_NOTICE_ONE);
        assert_eq!(
            undo_conflict_notice_text(2),
            "Could not undo 2 discarded texts: their composers already hold new text."
        );
    }
}
