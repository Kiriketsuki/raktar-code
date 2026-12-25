//! Pure file preview view model of spec 16 B14 to B23, B72, E1 to E9 and E18.

use std::fmt;
use std::ops::Range;
use std::sync::Arc;

use raktar_client::{ClientError, ClientErrorKind};

use crate::code_tokenizer::{
    CodeLanguage, CodeState, TokenKind, language_from_info, tokenize_line,
};
use crate::file_preview_lines::FilePreviewLines;
use crate::file_preview_selection::{FilePreviewSelection, PreviewPoint};

/// Raw reason text of a failed read. Spec 16 E1.
pub const REASON_FILE_ACCESS_FAILED: &str = "file-access-failed";
/// Raw reason text of a folder or special path. Spec 16 E2.
pub const REASON_NOT_A_FILE: &str = "not-a-file";
/// Raw reason text of a file with binary bytes. Spec 16 E3.
pub const REASON_UNREADABLE_AS_TEXT: &str = "unreadable-as-text";
/// Raw reason text of a path outside the folder. Spec 16 E6.
pub const REASON_PATH_OUTSIDE_FOLDER: &str = "path-outside-folder";
/// Raw reason text of a link that leaves the folder. Spec 16 E7.
pub const REASON_PATH_RESOLVES_OUTSIDE_FOLDER: &str = "path-resolves-outside-folder";
/// Raw reason text of a read without the files-read scope. Spec 16 E8.
pub const REASON_SCOPE_DENIED: &str = "scope-denied";

const REASON_FIELD: &str = "reason";
const RESOLVED_PATH_FIELD: &str = "resolved_path";
const HOME_MARKER: &str = "~";
const HOME_PREFIXES: [&str; 2] = ["~/", "~\\"];
const NETWORK_PREFIXES: [&str; 2] = ["//", "\\\\"];
const WINDOWS_PATH_SEPARATOR: char = ':';
const FIRST_LINE_NUMBER: u32 = 1;
const EMPTY_LINE_COUNT: usize = 0;
const ONE_LINE: usize = 1;

/// Text returned by one successful File content read.
#[derive(Clone, PartialEq, Eq)]
pub struct FilePreviewText {
    pub contents: Arc<str>,
    pub size_in_bytes: u64,
    pub is_truncated: bool,
    lines: Arc<FilePreviewLines>,
}

impl fmt::Debug for FilePreviewText {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("FilePreviewText")
            .field("contents", &"<redacted>")
            .field("size_in_bytes", &self.size_in_bytes)
            .field("is_truncated", &self.is_truncated)
            .finish()
    }
}

impl FilePreviewText {
    pub fn new(contents: String, size_in_bytes: u64, is_truncated: bool) -> Self {
        let lines = FilePreviewLines::new(&contents);
        Self {
            contents: Arc::from(contents),
            size_in_bytes,
            is_truncated,
            lines: Arc::new(lines),
        }
    }

    pub fn lines(&self) -> Vec<&str> {
        self.lines.lines(&self.contents)
    }

    pub fn line(&self, index: usize) -> Option<&str> {
        self.lines.line(&self.contents, index)
    }

    pub fn line_byte_range(&self, index: usize) -> Option<Range<usize>> {
        self.lines.line_byte_range(index)
    }

    pub fn longest_line_index(&self) -> Option<usize> {
        self.lines.longest_line_index()
    }

    pub fn line_count(&self) -> usize {
        self.lines.line_count()
    }

    pub fn copy_text(&self) -> Option<&str> {
        if self.is_truncated || self.contents.is_empty() {
            None
        } else {
            Some(self.contents.as_ref())
        }
    }
}

/// Error view content for a failed read. Spec 16 B23 and E1 to E8.
#[derive(Clone, PartialEq, Eq)]
pub struct FilePreviewError {
    pub reason: String,
    pub attempted_path: String,
    pub folder_path: Option<String>,
    pub resolved_path: Option<String>,
}

impl fmt::Debug for FilePreviewError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("FilePreviewError")
            .field("reason", &self.reason)
            .field("has_attempted_path", &!self.attempted_path.is_empty())
            .field("has_folder_path", &self.folder_path.is_some())
            .field("has_resolved_path", &self.resolved_path.is_some())
            .finish()
    }
}

impl FilePreviewError {
    pub fn new(
        reason: impl Into<String>,
        attempted_path: impl Into<String>,
        folder: impl Into<String>,
        resolved_path: Option<String>,
    ) -> Self {
        let attempted_path = attempted_path.into();
        let folder = folder.into();
        let folder_path = is_workspace_path(&attempted_path).then_some(folder);
        Self {
            reason: reason.into(),
            attempted_path,
            folder_path,
            resolved_path,
        }
    }

    pub fn shows_attempted_path(&self) -> bool {
        self.reason != REASON_PATH_OUTSIDE_FOLDER && !self.attempted_path.is_empty()
    }
}

/// One reply of a File content read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FilePreviewOutcome {
    Text(FilePreviewText),
    Error(FilePreviewError),
}

/// Per-tab preview state. Spec 16 B17 to B23 and B72.
#[derive(Clone, PartialEq, Eq)]
pub struct FilePreviewTab {
    pub read_number: u64,
    pub read_folder: Option<String>,
    pub text: Option<Box<FilePreviewText>>,
    pub error: Option<FilePreviewError>,
    pub wrap_on: bool,
    pub copied: bool,
    pub pending_scroll_to_line: bool,
    pub selection: FilePreviewSelection,
}

impl fmt::Debug for FilePreviewTab {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("FilePreviewTab")
            .field("read_number", &self.read_number)
            .field("has_read_folder", &self.read_folder.is_some())
            .field("has_text", &self.text.is_some())
            .field("error", &self.error)
            .field("wrap_on", &self.wrap_on)
            .field("copied", &self.copied)
            .field("pending_scroll_to_line", &self.pending_scroll_to_line)
            .field("selection", &self.selection)
            .finish()
    }
}

impl Default for FilePreviewTab {
    fn default() -> Self {
        Self::new(0, false)
    }
}

impl FilePreviewTab {
    pub fn new(read_number: u64, pending_scroll_to_line: bool) -> Self {
        Self {
            read_number,
            read_folder: None,
            text: None,
            error: None,
            wrap_on: true,
            copied: false,
            pending_scroll_to_line,
            selection: FilePreviewSelection::new(),
        }
    }

    pub fn begin_read(&mut self, read_number: u64) {
        self.read_number = read_number;
        self.read_folder = None;
        self.copied = false;
        self.selection.finish_drag();
    }

    pub fn apply_reply(&mut self, read_number: u64, outcome: FilePreviewOutcome) -> bool {
        if read_number != self.read_number {
            return false;
        }
        match outcome {
            FilePreviewOutcome::Text(text) => {
                let unchanged = self
                    .text
                    .as_deref()
                    .is_some_and(|old| old.contents == text.contents);
                if unchanged {
                    self.selection.clamp_to(&text);
                } else {
                    self.selection.clear();
                }
                self.text = Some(Box::new(text));
                self.error = None;
            }
            FilePreviewOutcome::Error(error) => {
                self.text = None;
                self.error = Some(error);
                self.selection.clear();
            }
        }
        true
    }

    pub fn selected_text(&self) -> Option<String> {
        self.text
            .as_deref()
            .and_then(|text| self.selection.selected_text(text))
    }

    pub fn has_selection(&self) -> bool {
        self.selection.has_selection()
    }

    pub fn begin_selection(
        &mut self,
        point: PreviewPoint,
        click_count: usize,
        extend: bool,
    ) -> bool {
        let Some(text) = self.text.as_deref() else {
            return self.selection.clear();
        };
        self.selection.begin_click(point, click_count, extend, text)
    }

    pub fn drag_selection(&mut self, point: PreviewPoint) -> bool {
        let Some(text) = self.text.as_deref() else {
            return false;
        };
        self.selection.drag_to(point, text)
    }

    pub fn finish_selection(&mut self) -> bool {
        self.selection.finish_drag()
    }

    pub fn select_all(&mut self) -> bool {
        let Some(text) = self.text.as_deref() else {
            return self.selection.clear();
        };
        self.selection.select_all(text)
    }

    pub fn set_selection_range(&mut self, anchor: PreviewPoint, head: PreviewPoint) -> bool {
        let Some(text) = self.text.as_deref() else {
            return self.selection.clear();
        };
        self.selection.set_range(anchor, head, text)
    }

    pub fn toggle_wrap(&mut self) {
        self.wrap_on = !self.wrap_on;
    }

    pub fn mark_copied(&mut self) {
        self.copied = true;
    }

    pub fn expire_copied(&mut self) -> bool {
        let was_copied = self.copied;
        self.copied = false;
        was_copied
    }

    pub fn copy_text(&self) -> Option<&str> {
        self.text.as_deref().and_then(FilePreviewText::copy_text)
    }

    pub fn take_pending_scroll(&mut self) -> bool {
        let pending = self.pending_scroll_to_line;
        self.pending_scroll_to_line = false;
        pending
    }

    pub fn is_loading(&self) -> bool {
        self.text.is_none() && self.error.is_none()
    }

    pub fn is_empty_text(&self) -> bool {
        self.text
            .as_ref()
            .is_some_and(|text| text.contents.is_empty())
    }

    pub fn is_truncated(&self) -> bool {
        self.text.as_ref().is_some_and(|text| text.is_truncated)
    }

    pub fn is_copy_visible(&self) -> bool {
        self.copy_text().is_some()
    }
}

/// One coloured token of a visible line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewToken {
    pub text: String,
    pub kind: TokenKind,
}

/// One visible line with its number, tokens and mark.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewLine {
    pub number: u32,
    pub tokens: Vec<PreviewToken>,
    pub marked: bool,
}

pub fn preview_line_count(contents: &str) -> usize {
    if contents.is_empty() {
        EMPTY_LINE_COUNT
    } else {
        contents.lines().count().max(ONE_LINE)
    }
}

pub fn effective_marked_line(line_target: Option<u32>, line_count: usize) -> Option<u32> {
    let target = line_target?;
    if line_count == EMPTY_LINE_COUNT {
        return None;
    }
    let last = u32::try_from(line_count)
        .unwrap_or(u32::MAX)
        .max(FIRST_LINE_NUMBER);
    Some(target.max(FIRST_LINE_NUMBER).min(last))
}

pub fn language_for_path(file_path: &str) -> CodeLanguage {
    let name = file_path
        .rsplit(['/', '\\'])
        .find(|part| !part.is_empty())
        .unwrap_or(file_path);
    let extension = name.rsplit_once('.').map_or("", |(_, extension)| extension);
    language_from_info(extension)
}

/// Tokenize only the lines in the visible range. Spec 16 B18.
pub fn visible_text_lines(
    language: CodeLanguage,
    text: &FilePreviewText,
    first_line: usize,
    count: usize,
    marked_line: Option<u32>,
) -> Vec<PreviewLine> {
    if text.contents.is_empty() || count == 0 {
        return Vec::new();
    }
    let total = text.line_count();
    let end = first_line.saturating_add(count).min(total);
    let mut state = CodeState::default();
    let mut lines = Vec::new();
    for index in first_line..end {
        let Some(line) = text.line(index) else {
            continue;
        };
        let number = u32::try_from(index.saturating_add(1)).unwrap_or(u32::MAX);
        let (tokens, next_state) = tokenize_line(language, line, state);
        state = next_state;
        let tokens = tokens
            .into_iter()
            .map(|token| PreviewToken {
                text: token.text.to_string(),
                kind: token.kind,
            })
            .collect();
        lines.push(PreviewLine {
            number,
            tokens,
            marked: marked_line == Some(number),
        });
    }
    lines
}

pub fn is_workspace_path(file_path: &str) -> bool {
    if file_path.is_empty()
        || file_path == HOME_MARKER
        || HOME_PREFIXES
            .iter()
            .any(|prefix| file_path.starts_with(prefix))
        || NETWORK_PREFIXES
            .iter()
            .any(|prefix| file_path.starts_with(prefix))
    {
        return false;
    }
    let mut chars = file_path.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if first == '/' || first == '\\' {
        return false;
    }
    let is_drive = first.is_ascii_alphabetic()
        && chars
            .next()
            .is_some_and(|second| second == WINDOWS_PATH_SEPARATOR);
    !is_drive
}

pub fn file_preview_error_from_client_error(
    error: &ClientError,
    file_path: &str,
    folder: &str,
) -> FilePreviewError {
    let mut reason = REASON_FILE_ACCESS_FAILED.to_string();
    let mut resolved_path = None;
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
        resolved_path = details
            .and_then(|details| details.get(RESOLVED_PATH_FIELD))
            .and_then(|value| value.as_str())
            .map(str::to_string);
    }
    FilePreviewError::new(reason, file_path, folder, resolved_path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use raktar_wire::{ErrorPayload, ErrorTag};
    use serde_json::json;

    fn error_with_details(details: serde_json::Value) -> ClientError {
        let map = details.as_object().cloned().unwrap_or_default();
        ClientError::server(
            ErrorPayload::new(ErrorTag::InvalidRequest, "the file could not be read")
                .with_details(map),
        )
    }

    #[test]
    fn b18_b19_e9_visible_lines_mark_and_clamp() {
        let contents = "fn main() {\n    let x = 1;\n}\n";
        let text = FilePreviewText::new(contents.to_string(), contents.len() as u64, false);
        let lines = visible_text_lines(CodeLanguage::Rust, &text, 0, 2, Some(99));
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].number, 1);
        assert_eq!(lines[1].number, 2);
        assert!(
            lines[0]
                .tokens
                .iter()
                .any(|token| token.kind == TokenKind::Keyword)
        );
        let clamped = effective_marked_line(Some(99), 3);
        assert_eq!(clamped, Some(3));
        assert_eq!(effective_marked_line(Some(2), 3), Some(2));
        assert_eq!(effective_marked_line(Some(0), 3), Some(1));
        assert_eq!(effective_marked_line(None, 3), None);
        assert_eq!(effective_marked_line(Some(2), 0), None);
    }

    #[test]
    fn b18_visible_lines_tokenizer_runs_only_for_visible_lines() {
        let contents = (1..=40)
            .map(|value| format!("let value_{value} = {value};"))
            .collect::<Vec<_>>()
            .join("\n");
        let size = contents.len() as u64;
        let text = FilePreviewText::new(contents, size, false);
        crate::code_tokenizer::reset_tokenize_calls();
        let lines = visible_text_lines(CodeLanguage::Rust, &text, 10, 3, None);
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0].number, 11);
        assert_eq!(crate::code_tokenizer::tokenize_call_count(), 3);
    }

    #[test]
    fn b20_b21_e4_e5_e18_copy_and_empty_and_limit() {
        let normal = FilePreviewText::new("a\nb".to_string(), 3, false);
        assert_eq!(normal.copy_text(), Some("a\nb"));
        assert_eq!(normal.line_count(), 2);
        let truncated = FilePreviewText::new("a\nb".to_string(), 2_000_000, true);
        assert_eq!(truncated.copy_text(), None);
        let empty = FilePreviewText::new(String::new(), 0, false);
        assert_eq!(empty.copy_text(), None);
        assert_eq!(empty.line_count(), 0);
        let tab = FilePreviewTab::default();
        assert!(tab.is_loading());
        assert!(tab.wrap_on);
        assert!(!tab.is_copy_visible());
        let mut loaded = FilePreviewTab::new(1, false);
        assert!(loaded.apply_reply(1, FilePreviewOutcome::Text(normal.clone())));
        assert!(loaded.is_copy_visible());
        loaded.toggle_wrap();
        assert!(!loaded.wrap_on);
        loaded.mark_copied();
        assert!(loaded.copied);
        assert!(loaded.expire_copied());
        assert!(!loaded.expire_copied());
    }

    #[test]
    fn b20_e4_limit_notice_follows_server_flag_only() {
        let truncated = FilePreviewText::new("abc".to_string(), 2_000_000, true);
        let tab = FilePreviewTab {
            text: Some(Box::new(truncated)),
            ..FilePreviewTab::default()
        };
        assert!(tab.is_truncated());
        assert!(!tab.is_copy_visible());
        let large_but_whole = FilePreviewText::new("abc".to_string(), 2_000_000, false);
        let whole = FilePreviewTab {
            text: Some(Box::new(large_but_whole)),
            ..FilePreviewTab::default()
        };
        assert!(!whole.is_truncated());
        assert!(whole.is_copy_visible());
    }

    #[test]
    fn b17_b72_reply_number_and_late_reply_are_per_tab() {
        let mut tab = FilePreviewTab::new(1, false);
        assert!(tab.is_loading());
        tab.begin_read(2);
        let old = FilePreviewOutcome::Text(FilePreviewText::new("old".into(), 3, false));
        assert!(!tab.apply_reply(1, old.clone()));
        assert!(tab.is_loading());
        let new = FilePreviewOutcome::Text(FilePreviewText::new("new".into(), 3, false));
        assert!(tab.apply_reply(2, new));
        assert_eq!(
            tab.text.as_ref().map(|text| text.contents.as_ref()),
            Some("new")
        );
        assert!(!tab.apply_reply(1, old));
        assert_eq!(
            tab.text.as_ref().map(|text| text.contents.as_ref()),
            Some("new")
        );
    }

    #[test]
    fn b72_refresh_keeps_text_and_error_reply_replaces_it() {
        let mut tab = FilePreviewTab::new(1, false);
        assert!(tab.apply_reply(
            1,
            FilePreviewOutcome::Text(FilePreviewText::new("first".into(), 5, false))
        ));
        tab.begin_read(2);
        assert_eq!(
            tab.text.as_ref().map(|text| text.contents.as_ref()),
            Some("first")
        );
        assert!(tab.apply_reply(
            2,
            FilePreviewOutcome::Error(FilePreviewError::new(
                REASON_FILE_ACCESS_FAILED,
                "a.txt",
                "/work",
                None
            ))
        ));
        assert!(tab.text.is_none());
        assert!(tab.error.is_some());
    }

    #[test]
    fn b23_e1_e2_e3_e6_e7_e8_error_reasons_and_paths() {
        let missing = error_with_details(json!({"reason": "file-access-failed"}));
        let error = file_preview_error_from_client_error(&missing, "a.txt", "/work");
        assert_eq!(error.reason, REASON_FILE_ACCESS_FAILED);
        assert!(error.shows_attempted_path());
        assert_eq!(error.folder_path.as_deref(), Some("/work"));
        let folder = error_with_details(json!({"reason": "not-a-file"}));
        assert_eq!(
            file_preview_error_from_client_error(&folder, "src", "/work").reason,
            REASON_NOT_A_FILE
        );
        let binary = error_with_details(json!({"reason": "unreadable-as-text"}));
        assert_eq!(
            file_preview_error_from_client_error(&binary, "a.bin", "/work").reason,
            REASON_UNREADABLE_AS_TEXT
        );
        let outside = error_with_details(json!({"reason": "path-outside-folder"}));
        let outside = file_preview_error_from_client_error(&outside, "../a.txt", "/work");
        assert_eq!(outside.reason, REASON_PATH_OUTSIDE_FOLDER);
        assert!(!outside.shows_attempted_path());
        let resolved = error_with_details(json!({
            "reason": "path-resolves-outside-folder",
            "resolved_path": "/other/a.txt"
        }));
        let resolved = file_preview_error_from_client_error(&resolved, "a.txt", "/work");
        assert_eq!(resolved.reason, REASON_PATH_RESOLVES_OUTSIDE_FOLDER);
        assert_eq!(resolved.resolved_path.as_deref(), Some("/other/a.txt"));
        let scope = ClientError::server(ErrorPayload::new(ErrorTag::ScopeDenied, "missing scope"));
        let scope = file_preview_error_from_client_error(&scope, "a.txt", "/work");
        assert_eq!(scope.reason, REASON_SCOPE_DENIED);
        let transport = ClientError::runtime("the connection client is not running");
        let transport = file_preview_error_from_client_error(&transport, "a.txt", "/work");
        assert_eq!(transport.reason, REASON_FILE_ACCESS_FAILED);
    }

    #[test]
    fn b23_workspace_path_shows_folder_and_absolutes_do_not() {
        assert!(is_workspace_path("src/main.rs"));
        assert!(!is_workspace_path("/work/a.txt"));
        assert!(!is_workspace_path("C:\\work\\a.txt"));
        assert!(!is_workspace_path("~/a.txt"));
        assert!(!is_workspace_path("~"));
        assert!(!is_workspace_path("//server/share/a.txt"));
        let relative = FilePreviewError::new("not-a-file", "src/a.txt", "/work", None);
        assert_eq!(relative.folder_path.as_deref(), Some("/work"));
        let absolute = FilePreviewError::new("not-a-file", "/work/a.txt", "/work", None);
        assert_eq!(absolute.folder_path, None);
    }

    #[test]
    fn b18_language_comes_from_path_and_empty_file_has_no_lines() {
        assert_eq!(language_for_path("src/main.rs"), CodeLanguage::Rust);
        assert_eq!(language_for_path("C:\\work\\app.py"), CodeLanguage::Python);
        assert_eq!(language_for_path("docs/readme.md"), CodeLanguage::Markdown);
        assert_eq!(language_for_path("data.json"), CodeLanguage::Json);
        assert_eq!(language_for_path("Makefile"), CodeLanguage::Plain);
        let empty = FilePreviewText::new(String::new(), 0, false);
        assert!(visible_text_lines(CodeLanguage::Rust, &empty, 0, 10, None).is_empty());
        let text = FilePreviewText::new("\n".into(), 1, false);
        assert_eq!(text.line_count(), 1);
    }

    #[test]
    fn b17_b22_wrap_defaults_on_and_toggle_keeps_it_per_tab() {
        let mut first = FilePreviewTab::new(1, false);
        let second = FilePreviewTab::new(2, false);
        assert!(first.wrap_on && second.wrap_on);
        first.toggle_wrap();
        assert!(!first.wrap_on);
        assert!(second.wrap_on);
    }

    #[test]
    fn b23_a5_debug_output_hides_file_contents_and_paths() {
        let text = FilePreviewText::new("secret-contents".into(), 15, false);
        assert!(!format!("{text:?}").contains("secret-contents"));
        let error = FilePreviewError::new(
            "not-a-file",
            "secret-path.txt",
            "/secret-folder",
            Some("/secret-resolved.txt".to_string()),
        );
        let error_debug = format!("{error:?}");
        assert!(!error_debug.contains("secret-path"));
        assert!(!error_debug.contains("secret-folder"));
        assert!(!error_debug.contains("secret-resolved"));
        let tab = FilePreviewTab {
            text: Some(Box::new(text)),
            error: Some(error),
            ..FilePreviewTab::default()
        };
        let tab_debug = format!("{tab:?}");
        assert!(!tab_debug.contains("secret"));
        let result = raktar_client::FileContentResult {
            file_path: "secret-path.txt".to_string(),
            contents: "secret-contents".to_string(),
            size_in_bytes: 15,
            is_truncated: false,
            is_read_only: None,
        };
        let reply = crate::shell_runner::FileContentReply(Ok(result));
        let reply_debug = format!("{reply:?}");
        assert!(!reply_debug.contains("secret"));
    }

    #[test]
    fn b16_work_panel_debug_hides_preview_paths() {
        let key = crate::work_panel_model::WorkPanelThreadKey::new("env", "thread");
        let model = crate::work_panel_model::WorkPanelModel::new().open_preview(
            &key,
            "secret/path.rs",
            None,
        );
        let debug = format!("{model:?}");
        assert!(!debug.contains("secret"));
        assert!(!debug.contains("path.rs"));
    }

    #[test]
    fn b16_b72_a29_read_numbers_rise_and_latest_reply_wins() {
        use crate::work_panel_model::{WorkPanelModel, WorkPanelTab, WorkPanelThreadKey};
        let key = WorkPanelThreadKey::new("env", "t1");
        let model = WorkPanelModel::new().open_preview(&key, "a.txt", Some(2));
        let first = model.thread(&key).tabs()[0]
            .file_preview()
            .expect("preview")
            .read_number;
        let model = model.open_preview(&key, "b.txt", None);
        let second = model.thread(&key).tabs()[1]
            .file_preview()
            .expect("preview")
            .read_number;
        assert!(second > first);
        let model = model.open_preview(&key, "a.txt", None);
        let state = model.thread(&key);
        let third = state.tabs()[0].file_preview().expect("preview").read_number;
        assert!(third > second);
        assert_eq!(state.tabs()[0].preview_line_target(), Some(2));
        let active = state.active_tab().and_then(WorkPanelTab::file_preview);
        assert_eq!(active.map(|preview| preview.read_number), Some(third));
        let (model, applied) = model.apply_preview_reply(
            first,
            FilePreviewOutcome::Text(FilePreviewText::new("stale".into(), 5, false)),
        );
        assert!(applied.is_none());
        let (model, applied) = model.apply_preview_reply(
            third,
            FilePreviewOutcome::Text(FilePreviewText::new("fresh".into(), 5, false)),
        );
        assert!(applied.is_some());
        assert_eq!(
            model.thread(&key).tabs()[0]
                .file_preview()
                .and_then(|preview| preview.text.as_ref())
                .map(|text| text.contents.as_ref()),
            Some("fresh")
        );
        let activated = model.activate(&key, 1);
        let next = activated.thread(&key).tabs()[1]
            .file_preview()
            .expect("preview")
            .read_number;
        assert!(next > third);
    }

    #[test]
    fn b21_b72_a4_16_a4_06_apply_reply_handles_unchanged_changed_and_error_reloads() {
        let mut tab = FilePreviewTab::new(1, false);
        let original = FilePreviewText::new("alpha\nbeta".into(), 10, false);
        assert!(tab.apply_reply(1, FilePreviewOutcome::Text(original.clone())));
        assert!(tab.begin_selection(PreviewPoint::new(0, 1), 1, false));
        assert!(tab.drag_selection(PreviewPoint::new(1, 2)));
        assert!(tab.selection.is_dragging());
        assert_eq!(tab.selected_text().as_deref(), Some("lpha\nbe"));
        tab.begin_read(2);
        assert!(!tab.selection.is_dragging());
        assert_eq!(tab.selected_text().as_deref(), Some("lpha\nbe"));
        assert!(tab.apply_reply(2, FilePreviewOutcome::Text(original)));
        assert!(!tab.selection.is_dragging());
        assert_eq!(tab.selected_text().as_deref(), Some("lpha\nbe"));
        tab.begin_read(3);
        let changed = FilePreviewText::new("different\ntext".into(), 14, false);
        assert!(tab.apply_reply(3, FilePreviewOutcome::Text(changed)));
        assert!(!tab.has_selection());
        assert_eq!(tab.selected_text(), None);
        assert!(tab.set_selection_range(PreviewPoint::new(0, 0), PreviewPoint::new(0, 4)));
        assert_eq!(tab.selected_text().as_deref(), Some("diff"));
        tab.begin_read(4);
        let err = FilePreviewError::new(REASON_FILE_ACCESS_FAILED, "a.txt", "/work", None);
        assert!(tab.apply_reply(4, FilePreviewOutcome::Error(err)));
        assert!(!tab.has_selection());
        assert_eq!(tab.selected_text(), None);
    }
}
