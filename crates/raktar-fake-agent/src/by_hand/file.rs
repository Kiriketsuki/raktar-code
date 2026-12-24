//! File change text and diff for the by-hand `file` word.

use std::fs;
use std::io;
use std::path::Path;

use agent_client_protocol::v1::schema::Diff;

pub const NOTES_FILE: &str = "notes.md";
pub const TOOL_TITLE: &str = "Add a line to notes.md";
const ADDED_LINE: &str = "Added by the by-hand agent.";

pub fn read_optional(path: &Path) -> io::Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

pub fn new_content(old: Option<&str>) -> String {
    let line = format!("{ADDED_LINE}\n");
    match old {
        None | Some("") => line,
        Some(text) if text.ends_with('\n') => format!("{text}{line}"),
        Some(text) => format!("{text}\n{line}"),
    }
}

pub fn change_diff(old: Option<&str>, new: &str) -> Diff {
    let diff = Diff::new(NOTES_FILE, new.to_owned());
    match old {
        Some(text) => diff.old_text(text.to_owned()),
        None => diff,
    }
}
