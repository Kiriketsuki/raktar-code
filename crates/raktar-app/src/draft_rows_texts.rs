//! Texts of the draft rows in the sidebar list of spec 09 B66 and B67.

pub const DRAFT_ROW_MARK: &str = "Draft";
pub const DRAFT_ROW_ELLIPSIS: &str = "...";

pub fn draft_row_screen_reader_name(first_line: &str, project_name: &str) -> String {
    format!("{DRAFT_ROW_MARK}, {first_line}, {project_name}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn b67_draft_row_has_mark_and_screen_reader_name_in_order() {
        assert_eq!(DRAFT_ROW_MARK, "Draft");
        assert_eq!(
            draft_row_screen_reader_name("first line", "Harbor Notes"),
            "Draft, first line, Harbor Notes"
        );
    }
}
