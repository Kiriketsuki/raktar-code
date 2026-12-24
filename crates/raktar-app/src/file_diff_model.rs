//! Pure view model of the one-file diff tab. Spec 16 B30 to B42, B65, B66, A27.

use std::fmt;

use raktar_client::{ClientError, ClientErrorKind, FileChange, FileChangeKind, FileDiffResult};

use crate::code_tokenizer::{CodeLanguage, CodeState, tokenize_line};
use crate::file_diff_parser::{ParsedHunks, ParsedPatch, parse_unified_patch};
use crate::file_preview_model::{FilePreviewText, PreviewToken, language_for_path};

#[cfg(test)]
#[path = "file_diff_model_tests.rs"]
mod tests;

pub const REASON_FOLDER_NOT_ALLOWED: &str = "folder-not-allowed";
pub const REASON_PATH_OUTSIDE_REPOSITORY: &str = "path-outside-repository";
pub const REASON_PATH_OUTSIDE_FOLDER: &str = "path-outside-folder";
pub const REASON_GIT_ERROR: &str = "git-error";
pub const REASON_SCOPE_DENIED: &str = "scope-denied";
pub const REASON_DIFF_READ_FAILED: &str = "file-diff-failed";

const REASON_FIELD: &str = "reason";
const WINDOWS_OS: &str = "windows";
const REDACTED: &str = "<redacted>";
const EMPTY_ROW_COUNT: usize = 0;
const INITIAL_READ_NUMBER: u64 = 0;
const RELATIVE_DOT_SLASH: &str = "./";
const RELATIVE_DOT_BACKSLASH: &str = ".\\";
const WINDOWS_DRIVE_SEPARATOR: char = ':';

/// Layout mode of the one-file diff view. Spec 16 B34.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DiffLayout {
    #[default]
    OneColumn,
    Split,
}

/// Error state of a failed file diff read.
#[derive(Clone, PartialEq, Eq)]
pub struct FileDiffError {
    pub reason: String,
}

impl fmt::Debug for FileDiffError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("FileDiffError")
            .field("reason", &self.reason)
            .finish()
    }
}

/// Parsed content rendered inside the diff body.
#[derive(Clone, PartialEq, Eq)]
pub enum ParsedDiffContent {
    Hunks(ParsedHunks),
    Binary(String),
    Raw(FilePreviewText),
}

impl fmt::Debug for ParsedDiffContent {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Hunks(hunks) => formatter.debug_tuple("Hunks").field(hunks).finish(),
            Self::Binary(_) => formatter.debug_tuple("Binary").field(&REDACTED).finish(),
            Self::Raw(text) => formatter.debug_tuple("Raw").field(text).finish(),
        }
    }
}

/// One loaded diff result ready for rendering.
#[derive(Clone, PartialEq, Eq)]
pub struct RenderedDiff {
    pub file_change: Option<FileChange>,
    pub is_truncated: bool,
    pub language: CodeLanguage,
    pub content: ParsedDiffContent,
}

impl fmt::Debug for RenderedDiff {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RenderedDiff")
            .field("has_file_change", &self.file_change.is_some())
            .field(
                "change_kind",
                &self.file_change.as_ref().map(|change| change.change_kind),
            )
            .field(
                "added_lines",
                &self.file_change.as_ref().map(|change| change.added_lines),
            )
            .field(
                "removed_lines",
                &self.file_change.as_ref().map(|change| change.removed_lines),
            )
            .field("is_truncated", &self.is_truncated)
            .field("language", &self.language)
            .field("content", &self.content)
            .finish()
    }
}

/// View state of the one-file diff tab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiffViewState {
    Loading,
    Rendered(Box<RenderedDiff>),
    NoChange { is_truncated: bool },
    Failed(FileDiffError),
}

/// One reply of a file diff read.
#[derive(Clone, PartialEq, Eq)]
pub enum FileDiffOutcome {
    Result(FileDiffResult),
    Error(FileDiffError),
}

impl fmt::Debug for FileDiffOutcome {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Result(result) => formatter
                .debug_struct("Result")
                .field("has_file_change", &result.file_change.is_some())
                .field("is_truncated", &result.is_truncated)
                .field("patch", &REDACTED)
                .finish(),
            Self::Error(error) => formatter.debug_tuple("Error").field(error).finish(),
        }
    }
}

/// Per-thread state of the one-file diff tab. Spec 16 B34 to B37, B65, B66.
#[derive(Clone, PartialEq, Eq)]
pub struct FileDiffTab {
    pub read_number: u64,
    pub requested_path: String,
    pub request_path: String,
    pub read_folder: Option<String>,
    pub layout: DiffLayout,
    pub wrap_on: bool,
    pub ignore_white_space: bool,
    pub body_open: bool,
    pub copied_path: bool,
    pub state: DiffViewState,
}

impl fmt::Debug for FileDiffTab {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("FileDiffTab")
            .field("read_number", &self.read_number)
            .field("has_requested_path", &!self.requested_path.is_empty())
            .field("has_request_path", &!self.request_path.is_empty())
            .field("has_read_folder", &self.read_folder.is_some())
            .field("layout", &self.layout)
            .field("wrap_on", &self.wrap_on)
            .field("ignore_white_space", &self.ignore_white_space)
            .field("body_open", &self.body_open)
            .field("copied_path", &self.copied_path)
            .field("state", &self.state)
            .finish()
    }
}

impl Default for FileDiffTab {
    fn default() -> Self {
        Self::new(INITIAL_READ_NUMBER, String::new(), String::new())
    }
}

impl FileDiffTab {
    pub fn new(read_number: u64, requested_path: String, request_path: String) -> Self {
        Self {
            read_number,
            requested_path,
            request_path,
            read_folder: None,
            layout: DiffLayout::OneColumn,
            wrap_on: true,
            ignore_white_space: true,
            body_open: true,
            copied_path: false,
            state: DiffViewState::Loading,
        }
    }

    pub fn open_file(&mut self, requested_path: String, folder: &str, read_number: u64) {
        self.request_path = resolve_diff_request_path(folder, &requested_path);
        self.requested_path = requested_path;
        self.read_folder = None;
        self.read_number = read_number;
        self.body_open = true;
        self.copied_path = false;
        self.state = DiffViewState::Loading;
    }

    pub fn begin_whitespace_toggle(&mut self, read_number: u64) {
        self.ignore_white_space = !self.ignore_white_space;
        self.read_number = read_number;
        self.read_folder = None;
        self.copied_path = false;
        self.state = DiffViewState::Loading;
    }

    pub fn toggle_layout(&mut self) {
        self.layout = match self.layout {
            DiffLayout::OneColumn => DiffLayout::Split,
            DiffLayout::Split => DiffLayout::OneColumn,
        };
    }

    pub fn toggle_wrap(&mut self) {
        self.wrap_on = !self.wrap_on;
    }

    pub fn toggle_body(&mut self) {
        self.body_open = !self.body_open;
    }

    pub fn mark_copied(&mut self) {
        self.copied_path = true;
    }

    pub fn expire_copied(&mut self) -> bool {
        let was_copied = self.copied_path;
        self.copied_path = false;
        was_copied
    }

    pub fn apply_reply(&mut self, read_number: u64, outcome: FileDiffOutcome) -> bool {
        if read_number != self.read_number {
            return false;
        }
        self.state = match outcome {
            FileDiffOutcome::Result(diff) => build_view_state(diff, &self.requested_path),
            FileDiffOutcome::Error(error) => DiffViewState::Failed(error),
        };
        true
    }

    pub fn display_path(&self) -> &str {
        self.active_file_change()
            .map_or(self.requested_path.as_str(), |change| change.path.as_str())
    }

    pub fn previous_path(&self) -> Option<&str> {
        self.active_file_change()
            .and_then(|change| change.previous_path.as_deref())
    }

    pub fn change_kind(&self) -> Option<FileChangeKind> {
        self.active_file_change().map(|change| change.change_kind)
    }

    pub fn counts(&self) -> Option<(u64, u64)> {
        self.active_file_change()
            .map(|change| (change.added_lines, change.removed_lines))
    }

    pub fn copy_path(&self, environment_os: Option<&str>) -> Option<String> {
        let path = self.display_path();
        if path.is_empty() {
            None
        } else {
            Some(format_copied_path(path, environment_os))
        }
    }

    pub fn row_count(&self) -> usize {
        let DiffViewState::Rendered(rendered) = &self.state else {
            return EMPTY_ROW_COUNT;
        };
        match &rendered.content {
            ParsedDiffContent::Hunks(hunks) => match self.layout {
                DiffLayout::OneColumn => hunks.unified_rows.len(),
                DiffLayout::Split => hunks.split_rows.len(),
            },
            ParsedDiffContent::Raw(raw) => raw.line_count(),
            ParsedDiffContent::Binary(_) => EMPTY_ROW_COUNT,
        }
    }

    pub fn longest_row_index(&self) -> Option<usize> {
        let DiffViewState::Rendered(rendered) = &self.state else {
            return None;
        };
        match &rendered.content {
            ParsedDiffContent::Hunks(hunks) => match self.layout {
                DiffLayout::OneColumn => hunks.longest_unified_index,
                DiffLayout::Split => hunks.longest_split_index,
            },
            ParsedDiffContent::Raw(raw) => raw.longest_line_index(),
            ParsedDiffContent::Binary(_) => None,
        }
    }

    fn active_file_change(&self) -> Option<&FileChange> {
        match &self.state {
            DiffViewState::Rendered(rendered) => rendered.file_change.as_ref(),
            DiffViewState::Loading | DiffViewState::NoChange { .. } | DiffViewState::Failed(_) => {
                None
            }
        }
    }
}

fn build_view_state(diff: FileDiffResult, requested_path: &str) -> DiffViewState {
    if diff.file_change.is_none() && diff.patch.is_empty() {
        return DiffViewState::NoChange {
            is_truncated: diff.is_truncated,
        };
    }
    let language_path = diff
        .file_change
        .as_ref()
        .map_or(requested_path, |change| change.path.as_str());
    let language = language_for_path(language_path);
    let parsed = parse_unified_patch(&diff.patch, diff.file_change.as_ref(), diff.is_truncated);
    let content = match parsed {
        ParsedPatch::Hunks(hunks) => ParsedDiffContent::Hunks(hunks),
        ParsedPatch::Binary(notice) => ParsedDiffContent::Binary(notice),
        ParsedPatch::Unparsed => {
            let size = u64::try_from(diff.patch.len()).unwrap_or(u64::MAX);
            ParsedDiffContent::Raw(FilePreviewText::new(diff.patch, size, diff.is_truncated))
        }
    };
    DiffViewState::Rendered(Box::new(RenderedDiff {
        file_change: diff.file_change,
        is_truncated: diff.is_truncated,
        language,
        content,
    }))
}

/// Join a relative file path onto the folder with the folder separator. Spec 16 B66.
pub fn resolve_diff_request_path(folder: &str, file_path: &str) -> String {
    if file_path.is_empty() || is_absolute_diff_path(file_path) {
        return file_path.to_string();
    }
    let mut relative = file_path;
    while let Some(rest) = relative
        .strip_prefix(RELATIVE_DOT_SLASH)
        .or_else(|| relative.strip_prefix(RELATIVE_DOT_BACKSLASH))
    {
        relative = rest;
    }
    if folder.is_empty() {
        return relative.to_string();
    }
    if relative.is_empty() {
        return folder.to_string();
    }
    let separator = if folder.contains('\\') { '\\' } else { '/' };
    let folder_trimmed = folder.trim_end_matches(['/', '\\']);
    let normalized = if separator == '\\' {
        relative.replace('/', "\\")
    } else {
        relative.replace('\\', "/")
    };
    format!("{folder_trimmed}{separator}{normalized}")
}

fn is_absolute_diff_path(path: &str) -> bool {
    path.starts_with('/') || path.starts_with('\\') || is_windows_drive_path(path)
}

fn is_windows_drive_path(path: &str) -> bool {
    let mut chars = path.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_ascii_alphabetic() {
        return false;
    }
    if chars.next() != Some(WINDOWS_DRIVE_SEPARATOR) {
        return false;
    }
    chars
        .next()
        .is_some_and(|third| third == '\\' || third == '/')
}

/// Format a copied path with the separators of the environment operating system. Spec 16 B32.
pub fn format_copied_path(path: &str, environment_os: Option<&str>) -> String {
    let use_backslash = match environment_os {
        Some(os) => os.eq_ignore_ascii_case(WINDOWS_OS),
        None => cfg!(windows),
    };
    if use_backslash {
        path.replace('/', "\\")
    } else {
        path.replace('\\', "/")
    }
}

/// Extract a diff error reason from one client error.
pub fn file_diff_error_from_client_error(error: &ClientError) -> FileDiffError {
    let mut reason = REASON_DIFF_READ_FAILED.to_string();
    if let ClientErrorKind::Server(payload) = error.kind() {
        let details = payload.details.as_ref();
        if let Some(text) = details
            .and_then(|details| details.get(REASON_FIELD))
            .and_then(|value| value.as_str())
        {
            reason = text.to_string();
        } else if payload.tag.as_str() == REASON_SCOPE_DENIED {
            reason = REASON_SCOPE_DENIED.to_string();
        }
    }
    FileDiffError { reason }
}

/// Tokenize one visible diff line without scanning the full patch. Spec 16 B33.
pub fn tokenize_diff_text(language: CodeLanguage, text: &str) -> Vec<PreviewToken> {
    let (tokens, _) = tokenize_line(language, text, CodeState::default());
    tokens
        .into_iter()
        .map(|token| PreviewToken {
            text: token.text.to_string(),
            kind: token.kind,
        })
        .collect()
}
