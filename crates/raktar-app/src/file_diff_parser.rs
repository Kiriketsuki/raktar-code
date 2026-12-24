//! Pure unified patch parser for one-file diff views. Spec 16 B33, B40, B41, E12 to E14.

use std::fmt;
use std::sync::Arc;

use raktar_client::FileChange;

use crate::file_preview_lines::column_width;

#[cfg(test)]
#[path = "file_diff_parser_tests.rs"]
mod tests;

const REDACTED: &str = "<redacted>";
const HUNK_PREFIX: &str = "@@";
const HUNK_START_PREFIX: &str = "@@ -";
const HUNK_MARKER: &str = " @@";
const HUNK_RANGE_SEPARATOR: &str = " +";
const DEFAULT_HUNK_COUNT: u32 = 1;
const NO_LINES: u32 = 0;
const NO_LINE_COUNT: u64 = 0;
const ONE_LINE: u32 = 1;
const INITIAL_WIDTH: usize = 0;
const ESTIMATED_COLUMN_PX: usize = 8;
const BANNER_HORIZONTAL_CHROME_PX: usize = 16;
const UNIFIED_GUTTER_CHROME_PX: usize = 96;
const SPLIT_LEFT_GUTTER_CHROME_PX: usize = 57;
const SPLIT_RIGHT_GUTTER_CHROME_PX: usize = 56;
const SPLIT_SIDE_MIN_WIDTH_PX: usize = 220;
const CONTEXT_PREFIX: char = ' ';
const ADDED_PREFIX: char = '+';
const REMOVED_PREFIX: char = '-';
const NO_NEWLINE_PREFIX: char = '\\';
const BINARY_PREFIXES: [&str; 3] = ["Binary files ", "Binary file ", "GIT binary patch"];
const HEADER_PREFIXES: [&str; 14] = [
    "diff --git ",
    "index ",
    "old mode ",
    "new mode ",
    "deleted file mode ",
    "new file mode ",
    "similarity index ",
    "dissimilarity index ",
    "rename from ",
    "rename to ",
    "copy from ",
    "copy to ",
    "--- ",
    "+++ ",
];

/// Line kind inside one parsed hunk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffLineKind {
    Context,
    Added,
    Removed,
    NoNewline,
}

/// One parsed line of a diff hunk.
#[derive(Clone, PartialEq, Eq)]
pub struct DiffLine {
    pub kind: DiffLineKind,
    pub old_number: Option<u32>,
    pub new_number: Option<u32>,
    pub text: String,
}

impl fmt::Debug for DiffLine {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DiffLine")
            .field("kind", &self.kind)
            .field("old_number", &self.old_number)
            .field("new_number", &self.new_number)
            .field("text", &REDACTED)
            .finish()
    }
}

/// One parsed unified diff hunk.
#[derive(Clone, PartialEq, Eq)]
pub struct DiffHunk {
    pub header: String,
    pub old_start: u32,
    pub new_start: u32,
    pub lines: Vec<DiffLine>,
}

impl fmt::Debug for DiffHunk {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DiffHunk")
            .field("header", &REDACTED)
            .field("old_start", &self.old_start)
            .field("new_start", &self.new_start)
            .field("line_count", &self.lines.len())
            .finish()
    }
}

/// One display row of the one-column diff layout.
#[derive(Clone, PartialEq, Eq)]
pub enum DiffUnifiedRow {
    HunkHeader(String),
    Line {
        kind: DiffLineKind,
        old_number: Option<u32>,
        new_number: Option<u32>,
        text: String,
    },
    Note(String),
}

impl fmt::Debug for DiffUnifiedRow {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::HunkHeader(_) => formatter
                .debug_tuple("HunkHeader")
                .field(&REDACTED)
                .finish(),
            Self::Line {
                kind,
                old_number,
                new_number,
                ..
            } => formatter
                .debug_struct("Line")
                .field("kind", kind)
                .field("old_number", old_number)
                .field("new_number", new_number)
                .field("text", &REDACTED)
                .finish(),
            Self::Note(_) => formatter.debug_tuple("Note").field(&REDACTED).finish(),
        }
    }
}

/// One side of a paired row in the split diff layout.
#[derive(Clone, PartialEq, Eq)]
pub struct DiffSideLine {
    pub kind: DiffLineKind,
    pub number: Option<u32>,
    pub text: String,
}

impl fmt::Debug for DiffSideLine {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DiffSideLine")
            .field("kind", &self.kind)
            .field("number", &self.number)
            .field("text", &REDACTED)
            .finish()
    }
}

/// One display row of the split diff layout.
#[derive(Clone, PartialEq, Eq)]
pub enum DiffSplitRow {
    HunkHeader(String),
    Pair {
        left: Option<DiffSideLine>,
        right: Option<DiffSideLine>,
    },
    Note(String),
}

impl fmt::Debug for DiffSplitRow {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::HunkHeader(_) => formatter
                .debug_tuple("HunkHeader")
                .field(&REDACTED)
                .finish(),
            Self::Pair { left, right } => formatter
                .debug_struct("Pair")
                .field("left", left)
                .field("right", right)
                .finish(),
            Self::Note(_) => formatter.debug_tuple("Note").field(&REDACTED).finish(),
        }
    }
}

/// Parsed hunks with prebuilt rows and longest row indices.
#[derive(Clone, PartialEq, Eq)]
pub struct ParsedHunks {
    pub hunks: Arc<[DiffHunk]>,
    pub unified_rows: Arc<[DiffUnifiedRow]>,
    pub split_rows: Arc<[DiffSplitRow]>,
    pub longest_unified_index: Option<usize>,
    pub longest_split_index: Option<usize>,
}

impl fmt::Debug for ParsedHunks {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ParsedHunks")
            .field("hunk_count", &self.hunks.len())
            .field("unified_row_count", &self.unified_rows.len())
            .field("split_row_count", &self.split_rows.len())
            .field("longest_unified_index", &self.longest_unified_index)
            .field("longest_split_index", &self.longest_split_index)
            .finish()
    }
}

/// Result of parsing one patch string.
#[derive(Clone, PartialEq, Eq)]
pub enum ParsedPatch {
    Hunks(ParsedHunks),
    Binary(String),
    Unparsed,
}

impl fmt::Debug for ParsedPatch {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Hunks(hunks) => formatter.debug_tuple("Hunks").field(hunks).finish(),
            Self::Binary(_) => formatter.debug_tuple("Binary").field(&REDACTED).finish(),
            Self::Unparsed => formatter.write_str("Unparsed"),
        }
    }
}

struct ActiveHunk {
    header: String,
    old_start: u32,
    new_start: u32,
    old_line: u32,
    new_line: u32,
    old_remaining: u32,
    new_remaining: u32,
    lines: Vec<DiffLine>,
}

impl ActiveHunk {
    fn new(header: &str, old_start: u32, old_count: u32, new_start: u32, new_count: u32) -> Self {
        Self {
            header: header.to_string(),
            old_start,
            new_start,
            old_line: old_start,
            new_line: new_start,
            old_remaining: old_count,
            new_remaining: new_count,
            lines: Vec::new(),
        }
    }

    fn is_complete(&self) -> bool {
        self.old_remaining == NO_LINES && self.new_remaining == NO_LINES
    }

    fn into_hunk(self) -> DiffHunk {
        DiffHunk {
            header: self.header,
            old_start: self.old_start,
            new_start: self.new_start,
            lines: self.lines,
        }
    }

    fn push_context(&mut self, text: &str) -> bool {
        if self.old_remaining == NO_LINES || self.new_remaining == NO_LINES {
            return false;
        }
        self.lines.push(DiffLine {
            kind: DiffLineKind::Context,
            old_number: Some(self.old_line),
            new_number: Some(self.new_line),
            text: text.to_string(),
        });
        self.old_line = self.old_line.saturating_add(ONE_LINE);
        self.new_line = self.new_line.saturating_add(ONE_LINE);
        self.old_remaining = self.old_remaining.saturating_sub(ONE_LINE);
        self.new_remaining = self.new_remaining.saturating_sub(ONE_LINE);
        true
    }

    fn push_added(&mut self, text: &str) -> bool {
        if self.new_remaining == NO_LINES {
            return false;
        }
        self.lines.push(DiffLine {
            kind: DiffLineKind::Added,
            old_number: None,
            new_number: Some(self.new_line),
            text: text.to_string(),
        });
        self.new_line = self.new_line.saturating_add(ONE_LINE);
        self.new_remaining = self.new_remaining.saturating_sub(ONE_LINE);
        true
    }

    fn push_removed(&mut self, text: &str) -> bool {
        if self.old_remaining == NO_LINES {
            return false;
        }
        self.lines.push(DiffLine {
            kind: DiffLineKind::Removed,
            old_number: Some(self.old_line),
            new_number: None,
            text: text.to_string(),
        });
        self.old_line = self.old_line.saturating_add(ONE_LINE);
        self.old_remaining = self.old_remaining.saturating_sub(ONE_LINE);
        true
    }

    fn has_preceding_content_line(&self) -> bool {
        matches!(
            self.lines.last().map(|line| line.kind),
            Some(DiffLineKind::Context | DiffLineKind::Added | DiffLineKind::Removed)
        )
    }

    fn push_no_newline(&mut self, text: &str) {
        self.lines.push(DiffLine {
            kind: DiffLineKind::NoNewline,
            old_number: None,
            new_number: None,
            text: text.to_string(),
        });
    }
}

/// Parse unified diff text into hunks, layout rows, binary notice, or unparsed fallback.
pub fn parse_unified_patch(
    patch: &str,
    file_change: Option<&FileChange>,
    is_truncated: bool,
) -> ParsedPatch {
    let lines = split_patch_lines(patch);
    if lines.is_empty() {
        return ParsedPatch::Unparsed;
    }
    let has_hunk_header = lines.iter().any(|line| line.starts_with(HUNK_PREFIX));
    if !has_hunk_header {
        if let Some(notice) = find_binary_notice(&lines) {
            return ParsedPatch::Binary(notice.to_string());
        }
        if let Some(change) = file_change
            && all_git_headers(&lines)
            && (is_truncated
                || (change.added_lines == NO_LINE_COUNT && change.removed_lines == NO_LINE_COUNT))
        {
            return ParsedPatch::Hunks(empty_parsed_hunks());
        }
        return ParsedPatch::Unparsed;
    }
    let Some(hunks) = parse_hunks(&lines, is_truncated) else {
        return ParsedPatch::Unparsed;
    };
    if hunks.is_empty() {
        return ParsedPatch::Unparsed;
    }
    ParsedPatch::Hunks(build_parsed_hunks(hunks))
}

fn split_patch_lines(patch: &str) -> Vec<&str> {
    let trimmed = patch.strip_suffix('\n').unwrap_or(patch);
    if trimmed.is_empty() {
        return Vec::new();
    }
    trimmed
        .split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        .collect()
}

fn find_binary_notice<'a>(lines: &[&'a str]) -> Option<&'a str> {
    for line in lines.iter().copied() {
        if is_binary_notice(line) {
            return Some(line);
        }
        if !is_git_header(line) {
            return None;
        }
    }
    None
}

fn is_binary_notice(line: &str) -> bool {
    BINARY_PREFIXES
        .iter()
        .any(|prefix| line.starts_with(prefix))
}

fn is_git_header(line: &str) -> bool {
    HEADER_PREFIXES
        .iter()
        .any(|prefix| line.starts_with(prefix))
}

fn all_git_headers(lines: &[&str]) -> bool {
    !lines.is_empty() && lines.iter().all(|line| is_git_header(line))
}

fn parse_hunks(lines: &[&str], is_truncated: bool) -> Option<Vec<DiffHunk>> {
    let mut hunks = Vec::new();
    let mut active: Option<ActiveHunk> = None;
    for (index, line) in lines.iter().copied().enumerate() {
        let is_last = index.saturating_add(1) == lines.len();
        if line.starts_with(HUNK_PREFIX) {
            if !finish_active_hunk(&mut active, &mut hunks, false) {
                return None;
            }
            match parse_hunk_header(line) {
                Some(hunk) => active = Some(hunk),
                None if is_truncated && is_last && !hunks.is_empty() => break,
                None => return None,
            }
            continue;
        }
        if let Some(current) = active.as_mut() {
            if !apply_hunk_line(current, line, is_truncated, is_last) {
                return None;
            }
        } else if !is_git_header(line) {
            return None;
        }
    }
    if !finish_active_hunk(&mut active, &mut hunks, is_truncated) {
        return None;
    }
    Some(hunks)
}

fn finish_active_hunk(
    active: &mut Option<ActiveHunk>,
    hunks: &mut Vec<DiffHunk>,
    allow_incomplete: bool,
) -> bool {
    let Some(hunk) = active.take() else {
        return true;
    };
    if !allow_incomplete && !hunk.is_complete() {
        return false;
    }
    hunks.push(hunk.into_hunk());
    true
}

fn apply_hunk_line(
    current: &mut ActiveHunk,
    line: &str,
    is_truncated: bool,
    is_last: bool,
) -> bool {
    if line.is_empty() {
        if current.old_remaining > NO_LINES && current.new_remaining > NO_LINES {
            return current.push_context("");
        }
        return is_last;
    }
    let Some(first) = line.chars().next() else {
        return true;
    };
    let rest = line.get(first.len_utf8()..).unwrap_or("");
    match first {
        CONTEXT_PREFIX => current.push_context(rest),
        ADDED_PREFIX => current.push_added(rest),
        REMOVED_PREFIX => current.push_removed(rest),
        NO_NEWLINE_PREFIX => {
            if rest.starts_with(CONTEXT_PREFIX) && current.has_preceding_content_line() {
                current.push_no_newline(rest.trim_start());
                true
            } else {
                false
            }
        }
        _ => is_truncated && is_last,
    }
}

fn parse_hunk_header(line: &str) -> Option<ActiveHunk> {
    let rest = line.strip_prefix(HUNK_START_PREFIX)?;
    let (ranges, context) = rest.split_once(HUNK_MARKER)?;
    if !context.is_empty() && !context.starts_with(CONTEXT_PREFIX) {
        return None;
    }
    let (old_spec, new_spec) = ranges.split_once(HUNK_RANGE_SEPARATOR)?;
    let (old_start, old_count) = parse_hunk_range(old_spec)?;
    let (new_start, new_count) = parse_hunk_range(new_spec)?;
    Some(ActiveHunk::new(
        line, old_start, old_count, new_start, new_count,
    ))
}

fn parse_hunk_range(spec: &str) -> Option<(u32, u32)> {
    let (start, count) = match spec.split_once(',') {
        Some((start, count)) => (parse_digits(start)?, parse_digits(count)?),
        None => (parse_digits(spec)?, DEFAULT_HUNK_COUNT),
    };
    if start == NO_LINES && count > NO_LINES {
        return None;
    }
    Some((start, count))
}

fn parse_digits(text: &str) -> Option<u32> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse::<u32>().ok()
}

fn empty_parsed_hunks() -> ParsedHunks {
    ParsedHunks {
        hunks: Arc::from(Vec::new()),
        unified_rows: Arc::from(Vec::new()),
        split_rows: Arc::from(Vec::new()),
        longest_unified_index: None,
        longest_split_index: None,
    }
}

fn build_parsed_hunks(hunks: Vec<DiffHunk>) -> ParsedHunks {
    let unified_rows = build_unified_rows(&hunks);
    let split_rows = build_split_rows(&hunks);
    let longest_unified_index = longest_index(&unified_rows, unified_row_width);
    let longest_split_index = longest_index(&split_rows, split_row_width);
    ParsedHunks {
        hunks: Arc::from(hunks),
        unified_rows: Arc::from(unified_rows),
        split_rows: Arc::from(split_rows),
        longest_unified_index,
        longest_split_index,
    }
}

fn build_unified_rows(hunks: &[DiffHunk]) -> Vec<DiffUnifiedRow> {
    let mut rows = Vec::new();
    for hunk in hunks {
        rows.push(DiffUnifiedRow::HunkHeader(hunk.header.clone()));
        for line in &hunk.lines {
            if line.kind == DiffLineKind::NoNewline {
                rows.push(DiffUnifiedRow::Note(line.text.clone()));
            } else {
                rows.push(DiffUnifiedRow::Line {
                    kind: line.kind,
                    old_number: line.old_number,
                    new_number: line.new_number,
                    text: line.text.clone(),
                });
            }
        }
    }
    rows
}

fn build_split_rows(hunks: &[DiffHunk]) -> Vec<DiffSplitRow> {
    let mut rows = Vec::new();
    let mut removed = Vec::new();
    let mut added = Vec::new();
    for hunk in hunks {
        rows.push(DiffSplitRow::HunkHeader(hunk.header.clone()));
        for line in &hunk.lines {
            push_split_line(&mut rows, &mut removed, &mut added, line);
        }
        flush_pending_pairs(&mut rows, &mut removed, &mut added);
    }
    rows
}

fn push_split_line(
    rows: &mut Vec<DiffSplitRow>,
    removed: &mut Vec<DiffSideLine>,
    added: &mut Vec<DiffSideLine>,
    line: &DiffLine,
) {
    match line.kind {
        DiffLineKind::Removed => {
            if !added.is_empty() {
                flush_pending_pairs(rows, removed, added);
            }
            removed.push(DiffSideLine {
                kind: DiffLineKind::Removed,
                number: line.old_number,
                text: line.text.clone(),
            });
        }
        DiffLineKind::Added => {
            added.push(DiffSideLine {
                kind: DiffLineKind::Added,
                number: line.new_number,
                text: line.text.clone(),
            });
        }
        DiffLineKind::Context => {
            flush_pending_pairs(rows, removed, added);
            rows.push(DiffSplitRow::Pair {
                left: Some(DiffSideLine {
                    kind: DiffLineKind::Context,
                    number: line.old_number,
                    text: line.text.clone(),
                }),
                right: Some(DiffSideLine {
                    kind: DiffLineKind::Context,
                    number: line.new_number,
                    text: line.text.clone(),
                }),
            });
        }
        DiffLineKind::NoNewline => {
            flush_pending_pairs(rows, removed, added);
            rows.push(DiffSplitRow::Note(line.text.clone()));
        }
    }
}

fn flush_pending_pairs(
    rows: &mut Vec<DiffSplitRow>,
    removed: &mut Vec<DiffSideLine>,
    added: &mut Vec<DiffSideLine>,
) {
    let pair_count = removed.len().max(added.len());
    let mut removed_iter = removed.drain(..);
    let mut added_iter = added.drain(..);
    for _ in 0..pair_count {
        rows.push(DiffSplitRow::Pair {
            left: removed_iter.next(),
            right: added_iter.next(),
        });
    }
}

fn unified_row_width(row: &DiffUnifiedRow) -> usize {
    match row {
        DiffUnifiedRow::HunkHeader(text) | DiffUnifiedRow::Note(text) => {
            BANNER_HORIZONTAL_CHROME_PX
                .saturating_add(column_width(text).saturating_mul(ESTIMATED_COLUMN_PX))
        }
        DiffUnifiedRow::Line { text, .. } => UNIFIED_GUTTER_CHROME_PX
            .saturating_add(column_width(text).saturating_mul(ESTIMATED_COLUMN_PX)),
    }
}

fn split_side_width(side: Option<&DiffSideLine>, gutter_chrome_px: usize) -> usize {
    let text_cols = side.map_or(INITIAL_WIDTH, |line| column_width(&line.text));
    gutter_chrome_px
        .saturating_add(text_cols.saturating_mul(ESTIMATED_COLUMN_PX))
        .max(SPLIT_SIDE_MIN_WIDTH_PX)
}

fn split_row_width(row: &DiffSplitRow) -> usize {
    match row {
        DiffSplitRow::HunkHeader(text) | DiffSplitRow::Note(text) => BANNER_HORIZONTAL_CHROME_PX
            .saturating_add(column_width(text).saturating_mul(ESTIMATED_COLUMN_PX)),
        DiffSplitRow::Pair { left, right } => {
            split_side_width(left.as_ref(), SPLIT_LEFT_GUTTER_CHROME_PX).saturating_add(
                split_side_width(right.as_ref(), SPLIT_RIGHT_GUTTER_CHROME_PX),
            )
        }
    }
}

fn longest_index<T, F>(rows: &[T], width: F) -> Option<usize>
where
    F: Fn(&T) -> usize,
{
    let mut best_index = None;
    let mut best_width = INITIAL_WIDTH;
    for (index, row) in rows.iter().enumerate() {
        let row_width = width(row);
        if best_index.is_none() || row_width > best_width {
            best_index = Some(index);
            best_width = row_width;
        }
    }
    best_index
}
