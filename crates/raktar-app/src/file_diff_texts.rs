//! Texts of the one-file diff view. Spec 16 B32, B34 to B41, B54, E10 to E14, E24.

use raktar_client::FileChangeKind;

use crate::file_diff_model::{
    DiffLayout, REASON_DIFF_READ_FAILED, REASON_FOLDER_NOT_ALLOWED, REASON_GIT_ERROR,
    REASON_PATH_OUTSIDE_FOLDER, REASON_PATH_OUTSIDE_REPOSITORY, REASON_SCOPE_DENIED,
};

pub const LOADING_TEXT: &str = "Loading diff";
pub const HEADER_SINCE_COMMIT_TEXT: &str = "Changes since the last commit";

pub const CHANGE_KIND_ADDED: &str = "Added";
pub const CHANGE_KIND_DELETED: &str = "Deleted";
pub const CHANGE_KIND_CHANGED: &str = "Changed";
pub const CHANGE_KIND_RENAMED: &str = "Renamed";

pub const COPY_PATH_LABEL: &str = "Copy path";
pub const COPIED_PATH_LABEL: &str = "Copied";

pub const LAYOUT_ARIA_LABEL: &str = "Diff layout";
pub const LAYOUT_ONE_COLUMN_LABEL: &str = "One column";
pub const LAYOUT_SPLIT_LABEL: &str = "Split";

pub const WRAP_ARIA_LABEL: &str = "Word wrap";
pub const WRAP_ON_LABEL: &str = "Word wrap on";
pub const WRAP_OFF_LABEL: &str = "Word wrap off";

pub const WHITESPACE_ARIA_LABEL: &str = "Ignore whitespace";
pub const WHITESPACE_ON_LABEL: &str = "Ignore whitespace on";
pub const WHITESPACE_OFF_LABEL: &str = "Ignore whitespace off";

pub const BODY_HIDE_LABEL: &str = "Hide diff body";
pub const BODY_SHOW_LABEL: &str = "Show diff body";

pub const NO_CHANGE_TEXT: &str = "This file has no changes since the last commit.";
pub const NO_CHANGE_IGNORE_WHITESPACE_TEXT: &str =
    "This file has no changes since the last commit. White space changes are left out.";
pub const TRUNCATED_NOTICE_TEXT: &str =
    "This diff is cut off. Shown changes are incomplete, and totals include all changes.";
pub const BINARY_NOTICE_TEXT: &str = "Binary file. No text diff is shown.";
pub const UNPARSED_NOTICE_TEXT: &str =
    "This patch has an unsupported format or could not be parsed. Raw text is shown below.";
pub const ERROR_ARIA_LABEL: &str = "File diff error";

pub const REASON_FOLDER_NOT_ALLOWED_TEXT: &str =
    "The folder is outside the allowed workspace folders.";
pub const REASON_PATH_OUTSIDE_REPOSITORY_TEXT: &str =
    "The file is outside the repository of the folder.";
pub const REASON_PATH_OUTSIDE_FOLDER_TEXT: &str =
    "The file is outside the allowed workspace folders.";
pub const REASON_GIT_ERROR_TEXT: &str = "Git could not read the file diff.";
pub const REASON_SCOPE_DENIED_TEXT: &str = "The app is not allowed to read files.";
pub const REASON_DIFF_READ_FAILED_TEXT: &str = "The file diff could not be read.";
pub const UNKNOWN_REASON_PREFIX: &str = "The diff read failed: ";
pub const RENAME_FROM_PREFIX: &str = "From ";

pub fn change_kind_label(kind: FileChangeKind) -> &'static str {
    match kind {
        FileChangeKind::Added => CHANGE_KIND_ADDED,
        FileChangeKind::Deleted => CHANGE_KIND_DELETED,
        FileChangeKind::Changed => CHANGE_KIND_CHANGED,
        FileChangeKind::Renamed => CHANGE_KIND_RENAMED,
    }
}

pub fn counts_text(added: u64, removed: u64) -> String {
    format!("+{added} -{removed}")
}

pub fn rename_from_text(previous: &str) -> String {
    format!("{RENAME_FROM_PREFIX}{previous}")
}

pub fn no_change_text(ignore_white_space: bool) -> &'static str {
    if ignore_white_space {
        NO_CHANGE_IGNORE_WHITESPACE_TEXT
    } else {
        NO_CHANGE_TEXT
    }
}

pub fn layout_label(layout: DiffLayout) -> &'static str {
    match layout {
        DiffLayout::OneColumn => LAYOUT_ONE_COLUMN_LABEL,
        DiffLayout::Split => LAYOUT_SPLIT_LABEL,
    }
}

pub fn wrap_label(on: bool) -> &'static str {
    if on { WRAP_ON_LABEL } else { WRAP_OFF_LABEL }
}

pub fn whitespace_label(on: bool) -> &'static str {
    if on {
        WHITESPACE_ON_LABEL
    } else {
        WHITESPACE_OFF_LABEL
    }
}

pub fn copy_path_label(copied: bool) -> &'static str {
    if copied {
        COPIED_PATH_LABEL
    } else {
        COPY_PATH_LABEL
    }
}

pub fn reason_text(reason: &str) -> String {
    match reason {
        REASON_FOLDER_NOT_ALLOWED => REASON_FOLDER_NOT_ALLOWED_TEXT.to_string(),
        REASON_PATH_OUTSIDE_REPOSITORY => REASON_PATH_OUTSIDE_REPOSITORY_TEXT.to_string(),
        REASON_PATH_OUTSIDE_FOLDER => REASON_PATH_OUTSIDE_FOLDER_TEXT.to_string(),
        REASON_GIT_ERROR => REASON_GIT_ERROR_TEXT.to_string(),
        REASON_SCOPE_DENIED => REASON_SCOPE_DENIED_TEXT.to_string(),
        REASON_DIFF_READ_FAILED | "" => REASON_DIFF_READ_FAILED_TEXT.to_string(),
        other => format!("{UNKNOWN_REASON_PREFIX}{other}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn b54_a17_no_change_text_mentions_whitespace_when_ignored() {
        assert_eq!(no_change_text(false), NO_CHANGE_TEXT);
        assert_eq!(no_change_text(true), NO_CHANGE_IGNORE_WHITESPACE_TEXT);
        assert!(no_change_text(false).contains("since the last commit"));
        assert!(no_change_text(true).contains("White space changes are left out"));
    }

    #[test]
    fn e10_e24_reason_texts_map_all_known_reasons() {
        assert_eq!(
            reason_text(REASON_FOLDER_NOT_ALLOWED),
            REASON_FOLDER_NOT_ALLOWED_TEXT
        );
        assert_eq!(
            reason_text(REASON_PATH_OUTSIDE_REPOSITORY),
            REASON_PATH_OUTSIDE_REPOSITORY_TEXT
        );
        assert_eq!(
            reason_text(REASON_PATH_OUTSIDE_FOLDER),
            REASON_PATH_OUTSIDE_FOLDER_TEXT
        );
        assert_eq!(reason_text(REASON_GIT_ERROR), REASON_GIT_ERROR_TEXT);
        assert_eq!(reason_text(REASON_SCOPE_DENIED), REASON_SCOPE_DENIED_TEXT);
        assert_eq!(
            reason_text(REASON_DIFF_READ_FAILED),
            REASON_DIFF_READ_FAILED_TEXT
        );
        assert_eq!(reason_text(""), REASON_DIFF_READ_FAILED_TEXT);
        assert_eq!(
            reason_text("custom"),
            format!("{UNKNOWN_REASON_PREFIX}custom")
        );
    }

    #[test]
    fn b32_change_kind_and_control_labels_follow_state() {
        assert_eq!(change_kind_label(FileChangeKind::Added), CHANGE_KIND_ADDED);
        assert_eq!(
            change_kind_label(FileChangeKind::Deleted),
            CHANGE_KIND_DELETED
        );
        assert_eq!(
            change_kind_label(FileChangeKind::Changed),
            CHANGE_KIND_CHANGED
        );
        assert_eq!(
            change_kind_label(FileChangeKind::Renamed),
            CHANGE_KIND_RENAMED
        );
        assert_eq!(counts_text(4, 2), "+4 -2");
        assert_eq!(rename_from_text("old.rs"), "From old.rs");
        assert_eq!(layout_label(DiffLayout::OneColumn), LAYOUT_ONE_COLUMN_LABEL);
        assert_eq!(layout_label(DiffLayout::Split), LAYOUT_SPLIT_LABEL);
        assert_eq!(wrap_label(true), WRAP_ON_LABEL);
        assert_eq!(wrap_label(false), WRAP_OFF_LABEL);
        assert_eq!(whitespace_label(true), WHITESPACE_ON_LABEL);
        assert_eq!(whitespace_label(false), WHITESPACE_OFF_LABEL);
        assert_eq!(copy_path_label(false), COPY_PATH_LABEL);
        assert_eq!(copy_path_label(true), COPIED_PATH_LABEL);
    }
}
