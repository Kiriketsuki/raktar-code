use crate::error::{HostError, HostErrorTag};
use crate::messages::{ChangedFile, FileChangeKind};

pub const MAX_PATCH_BYTES: usize = 1024 * 1024;
const MAX_UTF8_SEQUENCE_BYTES: usize = 4;
const UTF8_ASCII_MAX: u8 = 0x80;
const UTF8_CONTINUATION_MASK: u8 = 0b1100_0000;
const UTF8_CONTINUATION_BITS: u8 = 0b1000_0000;
const UTF8_TWO_BYTE_MIN: u8 = 0xC2;
const UTF8_TWO_BYTE_MAX: u8 = 0xDF;
const UTF8_THREE_BYTE_MIN: u8 = 0xE0;
const UTF8_THREE_BYTE_MAX: u8 = 0xEF;
const UTF8_FOUR_BYTE_MIN: u8 = 0xF0;
const UTF8_FOUR_BYTE_MAX: u8 = 0xF4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusPath {
    pub path: String,
    pub is_untracked: bool,
}

pub fn parse_status_paths(output: &str) -> Result<Vec<StatusPath>, HostError> {
    let mut paths = Vec::new();
    let mut entries = output.split('\0');
    while let Some(entry) = entries.next() {
        if entry.is_empty() {
            continue;
        }
        let status = entry.get(..2).ok_or_else(git_error)?;
        if entry.get(2..3) != Some(" ") {
            return Err(git_error());
        }
        let path = entry.get(3..).ok_or_else(git_error)?;
        if path.is_empty() {
            return Err(git_error());
        }
        let is_rename_or_copy = status.contains('R') || status.contains('C');
        paths.push(StatusPath {
            path: path.to_string(),
            is_untracked: status == "??",
        });
        if is_rename_or_copy {
            let _old_path = entries.next().ok_or_else(git_error)?;
        }
    }
    Ok(paths)
}

pub fn parse_numstat(output: &str) -> Result<Vec<ChangedFile>, HostError> {
    let mut files = Vec::new();
    let mut entries = output.split('\0');
    while let Some(record) = entries.next() {
        if record.is_empty() {
            continue;
        }
        let mut fields = record.splitn(3, '\t');
        let added_text = fields.next().ok_or_else(git_error)?;
        let removed_text = fields.next().ok_or_else(git_error)?;
        let rest = fields.next().ok_or_else(git_error)?;
        let added_lines = parse_line_count(added_text)?;
        let removed_lines = parse_line_count(removed_text)?;
        let path = if rest.is_empty() {
            let _old_path = entries.next().ok_or_else(git_error)?;
            entries.next().ok_or_else(git_error)?
        } else {
            rest
        };
        if path.is_empty() {
            return Err(git_error());
        }
        files.push(ChangedFile {
            path: path.to_string(),
            added_lines,
            removed_lines,
        });
    }
    Ok(files)
}

fn parse_line_count(text: &str) -> Result<u64, HostError> {
    let text = text.trim();
    if text == "-" {
        return Ok(0);
    }
    text.parse::<u64>().map_err(|_error| git_error())
}

pub fn patch_change_kind(patch: &str) -> FileChangeKind {
    for line in patch.lines() {
        if line.starts_with("rename from ") || line.starts_with("rename to ") {
            return FileChangeKind::Renamed;
        }
        if line.starts_with("new file mode ") {
            return FileChangeKind::Added;
        }
        if line.starts_with("deleted file mode ") {
            return FileChangeKind::Deleted;
        }
    }
    FileChangeKind::Changed
}

pub fn patch_from_bytes(bytes: &[u8], overflow: bool) -> (String, bool) {
    let cut = bytes.len().min(MAX_PATCH_BYTES);
    let prefix = bytes.get(..cut).unwrap_or_default();
    let end = utf8_boundary(prefix);
    let text = prefix.get(..end).unwrap_or_default();
    (String::from_utf8_lossy(text).into_owned(), overflow)
}

fn utf8_boundary(bytes: &[u8]) -> usize {
    let length = bytes.len();
    let scan = MAX_UTF8_SEQUENCE_BYTES.min(length);
    for back in 1..=scan {
        let Some(index) = length.checked_sub(back) else {
            break;
        };
        let Some(&byte) = bytes.get(index) else {
            break;
        };
        if byte < UTF8_ASCII_MAX {
            return length;
        }
        if byte & UTF8_CONTINUATION_MASK == UTF8_CONTINUATION_BITS {
            continue;
        }
        let expected = utf8_sequence_length(byte);
        if expected == 0 {
            return length;
        }
        return if back < expected { index } else { length };
    }
    length
}

fn utf8_sequence_length(byte: u8) -> usize {
    match byte {
        UTF8_TWO_BYTE_MIN..=UTF8_TWO_BYTE_MAX => 2,
        UTF8_THREE_BYTE_MIN..=UTF8_THREE_BYTE_MAX => 3,
        UTF8_FOUR_BYTE_MIN..=UTF8_FOUR_BYTE_MAX => 4,
        _ => 0,
    }
}

fn git_error() -> HostError {
    HostError::new(HostErrorTag::GitError)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patch_from_bytes_requires_overflow_for_truncation() {
        let patch = vec![b'a'; MAX_PATCH_BYTES];
        let (_, truncated) = patch_from_bytes(&patch, false);
        assert!(!truncated);
        let (_, truncated) = patch_from_bytes(&patch, true);
        assert!(truncated);
    }

    #[test]
    fn patch_from_bytes_drops_incomplete_utf8_tail() {
        let bytes = [b'a', 0xE2, 0x82];
        let (text, _) = patch_from_bytes(&bytes, true);
        assert_eq!(text, "a");
        let complete = [b'a', 0xE2, 0x82, 0xAC];
        let (text, _) = patch_from_bytes(&complete, false);
        assert_eq!(text, "a\u{20AC}");
    }
}
