//! Texts of the file preview screen of spec 16 B17 to B23 and E1 to E9.

use crate::file_preview_model::{
    REASON_FILE_ACCESS_FAILED, REASON_NOT_A_FILE, REASON_PATH_OUTSIDE_FOLDER,
    REASON_PATH_RESOLVES_OUTSIDE_FOLDER, REASON_SCOPE_DENIED, REASON_UNREADABLE_AS_TEXT,
};

pub const LOADING_TEXT: &str = "Loading file";
pub const EMPTY_FILE_TEXT: &str = "This file is empty.";
pub const LIMIT_NOTICE_TEXT: &str =
    "This file is larger than 1 MiB. The preview shows the first 1 MiB.";
pub const WRAP_TOGGLE_LABEL: &str = "Word wrap";
pub const WRAP_ON_LABEL: &str = "Word wrap on";
pub const WRAP_OFF_LABEL: &str = "Word wrap off";
pub const COPY_CONTENTS_LABEL: &str = "Copy contents";
pub const COPIED_LABEL: &str = "Copied";
pub const ERROR_ARIA_LABEL: &str = "File preview error";
pub const ATTEMPTED_PATH_PREFIX: &str = "Attempted path: ";
pub const FOLDER_PATH_PREFIX: &str = "Folder: ";
pub const RESOLVED_PATH_PREFIX: &str = "Resolved path: ";

pub const REASON_FILE_ACCESS_FAILED_TEXT: &str = "The file could not be read.";
pub const REASON_NOT_A_FILE_TEXT: &str = "The path is not a regular file.";
pub const REASON_UNREADABLE_AS_TEXT_TEXT: &str = "The file is not readable as text.";
pub const REASON_PATH_OUTSIDE_FOLDER_TEXT: &str = "The path is outside the folder.";
pub const REASON_PATH_RESOLVES_OUTSIDE_FOLDER_TEXT: &str = "The path leads outside the folder.";
pub const REASON_SCOPE_DENIED_TEXT: &str = "The app is not allowed to read files.";
pub const UNKNOWN_REASON_PREFIX: &str = "The read failed: ";

pub fn wrap_label(on: bool) -> &'static str {
    if on { WRAP_ON_LABEL } else { WRAP_OFF_LABEL }
}

pub fn copy_label(copied: bool) -> &'static str {
    if copied {
        COPIED_LABEL
    } else {
        COPY_CONTENTS_LABEL
    }
}

pub fn copy_control_label(copied: bool) -> &'static str {
    if copied {
        COPIED_LABEL
    } else {
        COPY_CONTENTS_LABEL
    }
}

pub fn reason_text(reason: &str) -> String {
    match reason {
        REASON_FILE_ACCESS_FAILED => REASON_FILE_ACCESS_FAILED_TEXT.to_string(),
        REASON_NOT_A_FILE => REASON_NOT_A_FILE_TEXT.to_string(),
        REASON_UNREADABLE_AS_TEXT => REASON_UNREADABLE_AS_TEXT_TEXT.to_string(),
        REASON_PATH_OUTSIDE_FOLDER => REASON_PATH_OUTSIDE_FOLDER_TEXT.to_string(),
        REASON_PATH_RESOLVES_OUTSIDE_FOLDER => REASON_PATH_RESOLVES_OUTSIDE_FOLDER_TEXT.to_string(),
        REASON_SCOPE_DENIED => REASON_SCOPE_DENIED_TEXT.to_string(),
        "" => REASON_FILE_ACCESS_FAILED_TEXT.to_string(),
        other => format!("{UNKNOWN_REASON_PREFIX}{other}"),
    }
}

pub fn attempted_path_text(path: &str) -> String {
    format!("{ATTEMPTED_PATH_PREFIX}{path}")
}

pub fn folder_path_text(path: &str) -> String {
    format!("{FOLDER_PATH_PREFIX}{path}")
}

pub fn resolved_path_text(path: &str) -> String {
    format!("{RESOLVED_PATH_PREFIX}{path}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn b23_e1_e2_e3_e6_e7_e8_reason_maps_to_person_text() {
        assert_eq!(
            reason_text(REASON_FILE_ACCESS_FAILED),
            REASON_FILE_ACCESS_FAILED_TEXT
        );
        assert_eq!(reason_text(REASON_NOT_A_FILE), REASON_NOT_A_FILE_TEXT);
        assert_eq!(
            reason_text(REASON_UNREADABLE_AS_TEXT),
            REASON_UNREADABLE_AS_TEXT_TEXT
        );
        assert_eq!(
            reason_text(REASON_PATH_OUTSIDE_FOLDER),
            REASON_PATH_OUTSIDE_FOLDER_TEXT
        );
        assert_eq!(
            reason_text(REASON_PATH_RESOLVES_OUTSIDE_FOLDER),
            REASON_PATH_RESOLVES_OUTSIDE_FOLDER_TEXT
        );
        assert_eq!(reason_text(REASON_SCOPE_DENIED), REASON_SCOPE_DENIED_TEXT);
        assert_eq!(
            reason_text("some-new-reason"),
            format!("{UNKNOWN_REASON_PREFIX}some-new-reason")
        );
        assert_eq!(reason_text(""), REASON_FILE_ACCESS_FAILED_TEXT);
    }

    #[test]
    fn b21_b22_copy_and_wrap_labels_follow_state() {
        assert_eq!(copy_label(false), COPY_CONTENTS_LABEL);
        assert_eq!(copy_label(true), COPIED_LABEL);
        assert_eq!(wrap_label(true), WRAP_ON_LABEL);
        assert_eq!(wrap_label(false), WRAP_OFF_LABEL);
    }
}
