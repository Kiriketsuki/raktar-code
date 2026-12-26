use std::path::{Path, PathBuf};

use raktar_host::FileIdentity;

use crate::state_home;
use crate::workspace_folders::AllowedWorkspaceFolders;

#[cfg(all(windows, test))]
pub(super) use super::super::file_paths::windows_drive_form;
use super::super::file_paths::{
    convert_windows_drive_form, is_absolute_host_path, is_host_network_path,
    normalize_host_network_path, normalize_lexical, normalized_key, path_is_same,
    path_is_strictly_within, path_is_within, relative_into_folder,
};

pub(super) const MAX_FILE_PATH_CHARS: usize = 4096;
pub(super) const CONTENT_LIMIT_BYTES: usize = 1024 * 1024;

const HOME_MARKER: &str = "~";
const HOME_MARKER_PREFIXES: [&str; 2] = ["~/", "~\\"];
const VERBATIM_PREFIX: &str = r"\\?\";
const VERBATIM_PREFIX_FORWARD: &str = "//?/";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SessionKind {
    LocalDesktop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FileReadReason {
    FileAccessFailed,
    NotAFile,
    UnreadableAsText,
    PathOutsideFolder,
    PathResolvesOutsideFolder,
}

impl FileReadReason {
    pub(super) const fn as_str(self) -> &'static str {
        match self {
            Self::FileAccessFailed => "file-access-failed",
            Self::NotAFile => "not-a-file",
            Self::UnreadableAsText => "unreadable-as-text",
            Self::PathOutsideFolder => "path-outside-folder",
            Self::PathResolvesOutsideFolder => "path-resolves-outside-folder",
        }
    }

    pub(super) const fn message(self) -> &'static str {
        match self {
            Self::FileAccessFailed => "the file could not be read",
            Self::NotAFile => "the path is not a regular file",
            Self::UnreadableAsText => "the file is not readable as text",
            Self::PathOutsideFolder => "the file path is outside the folder",
            Self::PathResolvesOutsideFolder => "the file path resolves outside the folder",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct FileReadFailure {
    pub(super) reason: FileReadReason,
    pub(super) resolved_path: Option<String>,
}

impl FileReadFailure {
    pub(super) const fn new(reason: FileReadReason) -> Self {
        Self {
            reason,
            resolved_path: None,
        }
    }

    pub(super) fn with_resolved_path(reason: FileReadReason, path: &Path) -> Self {
        Self {
            reason,
            resolved_path: Some(display_resolved_path(path)),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PathPlan {
    pub(super) target: PathBuf,
    pub(super) folder: PathBuf,
    pub(super) reply_path: String,
    pub(super) is_relative: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RelativeResolution {
    Inside,
    OutsideLocal,
    OutsideNetwork,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PostOpenComparison {
    Same,
    Different,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct DecodedText {
    pub(super) contents: String,
    pub(super) is_truncated: bool,
}

pub(super) fn file_path_within_limit(file_path: &str) -> bool {
    file_path.encode_utf16().count() <= MAX_FILE_PATH_CHARS
}

#[allow(clippy::match_single_binding, clippy::unnecessary_wraps)]
pub(super) fn check_folder(
    kind: SessionKind,
    _folder: &Path,
    _allowed: Option<&AllowedWorkspaceFolders>,
) -> Result<(), FileReadFailure> {
    match kind {
        SessionKind::LocalDesktop => Ok(()),
    }
}

pub(super) fn plan_request_paths(
    folder_text: &str,
    file_path: &str,
    home_folder: Option<&Path>,
) -> Result<PathPlan, FileReadFailure> {
    let folder = normalize_lexical(&PathBuf::from(folder_text));
    let expanded = expand_home_marker(file_path, home_folder)?;
    let network_text = if is_home_marker(file_path) {
        expanded.to_string_lossy().into_owned()
    } else {
        file_path.to_string()
    };
    if is_request_network_path(&network_text) {
        return plan_network_path(folder_text, &expanded, &folder, file_path);
    }
    let converted = convert_windows_drive_form(&expanded.to_string_lossy());
    let candidate = PathBuf::from(converted);
    if is_absolute_host_path(&candidate) {
        let target = folder.join(&candidate);
        if is_request_network_path(&target.to_string_lossy()) {
            return plan_network_path(folder_text, &target, &folder, file_path);
        }
        return Ok(PathPlan {
            target,
            folder,
            reply_path: file_path.to_string(),
            is_relative: false,
        });
    }
    let Some((target, reply_path)) = relative_into_folder(&folder, &candidate) else {
        return Err(FileReadFailure::new(FileReadReason::PathOutsideFolder));
    };
    Ok(PathPlan {
        target,
        folder,
        reply_path,
        is_relative: true,
    })
}

pub(super) fn is_request_network_path(text: &str) -> bool {
    starts_with_two_separators(text)
}

pub(super) fn is_resolved_network_path(text: &str) -> bool {
    if !starts_with_two_separators(text) {
        return false;
    }
    let mut chars = text.chars();
    let _first = chars.next();
    let _second = chars.next();
    let rest = chars.as_str();
    let mut rest_chars = rest.chars();
    match rest_chars.next() {
        Some('?') => verbatim_target_is_network(rest_chars.as_str()),
        Some('.') => {
            let tail = rest_chars.as_str();
            tail.is_empty() || starts_separator(tail)
        }
        _ => true,
    }
}

pub(super) fn display_resolved_path(path: &Path) -> String {
    let text = path.to_string_lossy().into_owned();
    strip_windows_verbatim_prefix(&text)
}

pub(super) fn strip_windows_verbatim_prefix(text: &str) -> String {
    let Some(rest) = text
        .strip_prefix(VERBATIM_PREFIX)
        .or_else(|| text.strip_prefix(VERBATIM_PREFIX_FORWARD))
    else {
        return text.to_string();
    };
    let mut chars = rest.chars();
    let prefix_matches = matches!(chars.next(), Some('u' | 'U'))
        && matches!(chars.next(), Some('n' | 'N'))
        && matches!(chars.next(), Some('c' | 'C'));
    if prefix_matches && starts_separator(chars.as_str()) {
        let tail = strip_separator(chars.as_str()).unwrap_or("");
        return format!("\\\\{tail}");
    }
    rest.to_string()
}

pub(super) fn classify_relative_resolution(
    resolved_target: &Path,
    resolved_folder: &Path,
) -> RelativeResolution {
    if path_is_within(resolved_target, resolved_folder) {
        return RelativeResolution::Inside;
    }
    let text = resolved_target.to_string_lossy();
    if is_resolved_network_path(&text) {
        RelativeResolution::OutsideNetwork
    } else {
        RelativeResolution::OutsideLocal
    }
}

pub(super) fn compare_post_open(
    first_path: &Path,
    first_identity: FileIdentity,
    second_path: &Path,
    second_identity: FileIdentity,
) -> PostOpenComparison {
    if path_is_same(first_path, second_path) && first_identity == second_identity {
        PostOpenComparison::Same
    } else {
        PostOpenComparison::Different
    }
}

pub(super) fn is_protected_server_file(
    resolved_target: &Path,
    planned_target: &Path,
    resolved_state_home: &Path,
    resolved_sensitive: &Path,
) -> bool {
    if is_macos_dev_fd(planned_target) || is_macos_dev_fd(resolved_target) {
        return true;
    }
    if is_direct_state_home_protected(resolved_target, resolved_state_home) {
        return true;
    }
    path_is_strictly_within(resolved_target, resolved_sensitive)
}

pub(super) fn decode_text(
    bytes: &[u8],
    size_in_bytes: u64,
    limit_bytes: usize,
) -> Result<DecodedText, FileReadFailure> {
    let is_truncated = size_in_bytes > limit_bytes as u64;
    let prefix = bytes.get(..bytes.len().min(limit_bytes)).unwrap_or(bytes);
    if prefix.contains(&0) {
        return Err(FileReadFailure::new(FileReadReason::UnreadableAsText));
    }
    let text = decode_utf8_prefix(prefix, is_truncated, limit_bytes)
        .ok_or(FileReadFailure::new(FileReadReason::UnreadableAsText))?;
    let contents = text.strip_prefix('\u{feff}').unwrap_or(text).to_string();
    Ok(DecodedText {
        contents,
        is_truncated,
    })
}

pub(super) fn is_home_marker(raw: &str) -> bool {
    raw == HOME_MARKER
        || HOME_MARKER_PREFIXES
            .iter()
            .any(|prefix| raw.starts_with(prefix))
}

pub(super) fn expand_home_marker(
    raw: &str,
    home_folder: Option<&Path>,
) -> Result<PathBuf, FileReadFailure> {
    if !is_home_marker(raw) {
        return Ok(PathBuf::from(raw));
    }
    let Some(home_folder) = home_folder else {
        return Err(FileReadFailure::new(FileReadReason::FileAccessFailed));
    };
    if raw == HOME_MARKER {
        return Ok(home_folder.to_path_buf());
    }
    let rest = HOME_MARKER_PREFIXES
        .iter()
        .find_map(|prefix| raw.strip_prefix(prefix))
        .unwrap_or("");
    let mut path = home_folder.to_path_buf();
    for part in rest.split(['/', '\\']).filter(|part| !part.is_empty()) {
        path.push(part);
    }
    Ok(path)
}

fn plan_network_path(
    folder_text: &str,
    expanded: &Path,
    folder: &Path,
    reply_path: &str,
) -> Result<PathPlan, FileReadFailure> {
    let raw_folder = Path::new(folder_text);
    if !is_valid_host_network_path(raw_folder) || !is_valid_host_network_path(expanded) {
        return Err(FileReadFailure::new(FileReadReason::PathOutsideFolder));
    }
    let Some(normalized_folder) = normalize_host_network_path(raw_folder) else {
        return Err(FileReadFailure::new(FileReadReason::PathOutsideFolder));
    };
    let Some(target) = normalize_host_network_path(expanded) else {
        return Err(FileReadFailure::new(FileReadReason::PathOutsideFolder));
    };
    if !is_valid_host_network_path(folder)
        || !is_valid_host_network_path(&normalized_folder)
        || !is_valid_host_network_path(&target)
    {
        return Err(FileReadFailure::new(FileReadReason::PathOutsideFolder));
    }
    if !path_is_within(&target, &normalized_folder) {
        return Err(FileReadFailure::new(FileReadReason::PathOutsideFolder));
    }
    Ok(PathPlan {
        target,
        folder: normalized_folder,
        reply_path: reply_path.to_string(),
        is_relative: false,
    })
}

fn is_valid_host_network_path(path: &Path) -> bool {
    is_host_network_path(path) && is_request_network_path(&path.to_string_lossy())
}

fn decode_utf8_prefix(prefix: &[u8], is_truncated: bool, limit_bytes: usize) -> Option<&str> {
    match std::str::from_utf8(prefix) {
        Ok(text) => Some(text),
        Err(error)
            if is_truncated && prefix.len() == limit_bytes && error.error_len().is_none() =>
        {
            let valid = prefix.get(..error.valid_up_to()).unwrap_or(&[]);
            std::str::from_utf8(valid).ok()
        }
        Err(_) => None,
    }
}

fn verbatim_target_is_network(after_question: &str) -> bool {
    let Some(after_separator) = strip_separator(after_question) else {
        return false;
    };
    let mut chars = after_separator.chars();
    let prefix_matches = matches!(chars.next(), Some('u' | 'U'))
        && matches!(chars.next(), Some('n' | 'N'))
        && matches!(chars.next(), Some('c' | 'C'));
    prefix_matches && starts_separator(chars.as_str())
}

fn is_direct_state_home_protected(target: &Path, state_home: &Path) -> bool {
    let Some(parent) = target.parent() else {
        return false;
    };
    if !path_is_same(parent, state_home) {
        return false;
    }
    let Some(name) = target.file_name().and_then(|part| part.to_str()) else {
        return false;
    };
    normalized_key(name) == normalized_key(state_home::LOCK_FILE_NAME)
        || state_database_name_match(name)
}

fn state_database_name_match(name: &str) -> bool {
    let Some((_, extension)) = state_home::STATE_DB_FILE_NAME.rsplit_once('.') else {
        return false;
    };
    let ending = format!(".{}", normalized_key(extension));
    normalized_key(name).contains(&ending)
}

fn starts_with_two_separators(text: &str) -> bool {
    let mut chars = text.chars();
    matches!(chars.next(), Some('/' | '\\')) && matches!(chars.next(), Some('/' | '\\'))
}

fn starts_separator(text: &str) -> bool {
    matches!(text.chars().next(), Some('/' | '\\'))
}

fn strip_separator(text: &str) -> Option<&str> {
    text.strip_prefix('/').or_else(|| text.strip_prefix('\\'))
}

#[cfg(target_os = "macos")]
fn is_macos_dev_fd(path: &Path) -> bool {
    path.to_string_lossy().starts_with("/dev/fd/")
}

#[cfg(not(target_os = "macos"))]
fn is_macos_dev_fd(_path: &Path) -> bool {
    false
}
