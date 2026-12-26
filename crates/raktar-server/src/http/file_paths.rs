//! Pure path rules shared by the file routes of spec 16 and spec 19.

use std::ffi::{OsStr, OsString};
#[cfg(windows)]
use std::path::Prefix;
use std::path::{Component, Path, PathBuf};

#[cfg(not(windows))]
const UNIX_DOUBLE_SLASH_ROOT: &str = "//";
#[cfg(not(windows))]
const UNIX_TRIPLE_SLASH_ROOT: &str = "///";
#[cfg(not(windows))]
const UNIX_SEPARATOR: char = '/';
#[cfg(windows)]
const HOST_SEPARATOR: char = '\\';
#[cfg(not(windows))]
const HOST_SEPARATOR: char = '/';
#[cfg(windows)]
const HOST_SEPARATOR_STR: &str = "\\";
#[cfg(not(windows))]
const HOST_SEPARATOR_STR: &str = "/";
#[cfg(windows)]
const WINDOWS_UNC_PREFIX: &str = r"\\";
#[cfg(windows)]
const VERBATIM_PREFIX_BACKSLASH: &str = r"\\?\";
const CUR_DIR_SEGMENT: &str = ".";
const PARENT_DIR_SEGMENT: &str = "..";
const QUESTION_SEGMENT: &str = "?";
const ROOT_COMPONENT_KEY: &str = "root";
const NETWORK_ROOT_KEY: &str = "network";
const PARENT_COMPONENT_KEY: &str = "..";
const NETWORK_PREFIX_KEY_COUNT: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum HostPathForm {
    LocalAbsolute(PathBuf),
    Relative(PathBuf),
    Network {
        server: String,
        share: String,
        rest: Vec<String>,
    },
    Invalid,
}

impl HostPathForm {
    pub(super) fn to_path_buf(&self) -> PathBuf {
        match self {
            Self::LocalAbsolute(path) | Self::Relative(path) => path.clone(),
            Self::Network {
                server,
                share,
                rest,
            } => build_network_path(server, share, rest),
            Self::Invalid => PathBuf::new(),
        }
    }
}

pub(super) enum RelativePath {
    Parts(Vec<String>),
    NamesFolder,
}

pub(super) fn classify_path(text: &str) -> HostPathForm {
    if text.is_empty() {
        return HostPathForm::Invalid;
    }
    #[cfg(not(windows))]
    {
        classify_unix_path(text)
    }
    #[cfg(windows)]
    {
        classify_windows_path(text)
    }
}

pub(super) fn classify_resolved_path(path: &Path) -> HostPathForm {
    #[cfg(windows)]
    {
        let Some(text) = path.to_str() else {
            return HostPathForm::Invalid;
        };
        if let Some(stripped) = strip_windows_verbatim_for_resolved(text) {
            return classify_path(&stripped);
        }
        classify_path(text)
    }
    #[cfg(not(windows))]
    {
        if let Some(text) = path.to_str() {
            return classify_path(text);
        }
        classify_non_utf8_unix_path(path)
    }
}

pub(super) fn normalize_lexical(path: &Path) -> PathBuf {
    #[cfg(not(windows))]
    if let Some((server, share, tail)) = path.to_str().and_then(parse_unix_network_prefix) {
        return normalize_unix_network_clamped(server, share, tail);
    }
    normalize_standard_lexical(path)
}

pub(super) fn is_valid_host_segment(segment: &str) -> bool {
    #[cfg(windows)]
    {
        !is_invalid_windows_segment(segment)
    }
    #[cfg(not(windows))]
    {
        let _ = segment;
        true
    }
}

pub(super) fn append_checked_parts(base: &Path, parts: &[&str]) -> PathBuf {
    let mut target = base.as_os_str().to_os_string();
    for part in parts {
        if !target.is_empty() && !ends_with_host_separator(&target) {
            target.push(HOST_SEPARATOR_STR);
        }
        target.push(part);
    }
    PathBuf::from(target)
}

pub(super) fn relative_parts(candidate: &Path) -> Option<RelativePath> {
    let mut parts: Vec<String> = Vec::new();
    for component in candidate.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                let _ = parts.pop()?;
            }
            Component::Normal(part) => {
                let text = part.to_string_lossy().into_owned();
                if !is_valid_host_segment(&text) {
                    return None;
                }
                parts.push(text);
            }
            Component::Prefix(_) | Component::RootDir => return None,
        }
    }
    if parts.is_empty() {
        Some(RelativePath::NamesFolder)
    } else {
        Some(RelativePath::Parts(parts))
    }
}

pub(super) fn relative_into_folder(folder: &Path, candidate: &Path) -> Option<(PathBuf, String)> {
    let RelativePath::Parts(parts) = relative_parts(candidate)? else {
        return None;
    };
    let refs: Vec<&str> = parts.iter().map(String::as_str).collect();
    let target = append_checked_parts(folder, &refs);
    Some((target, parts.join("/")))
}

pub(super) fn convert_windows_drive_form(text: &str) -> String {
    #[cfg(windows)]
    if let Some(converted) = windows_drive_form(text) {
        return converted;
    }
    text.to_string()
}

#[cfg(windows)]
pub(super) fn windows_drive_form(text: &str) -> Option<String> {
    let rest = text.strip_prefix('/')?;
    let mut chars = rest.chars();
    let letter = chars.next()?;
    if !letter.is_ascii_alphabetic() {
        return None;
    }
    let tail = chars.as_str();
    if tail.is_empty() {
        return Some(format!("{}:\\", letter.to_ascii_uppercase()));
    }
    let tail = tail.strip_prefix('/')?;
    Some(format!(
        "{}:\\{}",
        letter.to_ascii_uppercase(),
        tail.replace('/', "\\")
    ))
}

pub(super) fn is_absolute_host_path(path: &Path) -> bool {
    #[cfg(windows)]
    {
        path.has_root()
    }
    #[cfg(not(windows))]
    {
        path.is_absolute()
    }
}

pub(super) fn host_path_is_within(candidate: &HostPathForm, base: &HostPathForm) -> bool {
    let (Some(candidate_keys), Some(base_keys)) = (component_keys(candidate), component_keys(base))
    else {
        return false;
    };
    candidate_keys.starts_with(&base_keys)
}

pub(super) fn path_is_same(left: &Path, right: &Path) -> bool {
    let left_form = classify_resolved_path(left);
    let right_form = classify_resolved_path(right);
    let (Some(left_keys), Some(right_keys)) =
        (component_keys(&left_form), component_keys(&right_form))
    else {
        return false;
    };
    left_keys == right_keys
}

#[cfg(test)]
pub(super) fn path_is_within(candidate: &Path, base: &Path) -> bool {
    let candidate_form = classify_resolved_path(candidate);
    let base_form = classify_resolved_path(base);
    host_path_is_within(&candidate_form, &base_form)
}

pub(super) fn path_is_strictly_within(candidate: &Path, base: &Path) -> bool {
    let candidate_form = classify_resolved_path(candidate);
    let base_form = classify_resolved_path(base);
    let (Some(candidate_keys), Some(base_keys)) =
        (component_keys(&candidate_form), component_keys(&base_form))
    else {
        return false;
    };
    candidate_keys.len() > base_keys.len() && candidate_keys.starts_with(&base_keys)
}

pub(super) fn relative_path_from_root(root: &Path, target: &Path) -> Option<String> {
    let root_form = classify_resolved_path(root);
    let target_form = classify_resolved_path(target);
    let (Some(root_keys), Some(target_keys)) =
        (component_keys(&root_form), component_keys(&target_form))
    else {
        return None;
    };
    if target_keys.len() < root_keys.len() || !target_keys.starts_with(&root_keys) {
        return None;
    }
    match target_form {
        HostPathForm::Network { rest, .. } => {
            let start = root_keys.len().checked_sub(NETWORK_PREFIX_KEY_COUNT)?;
            Some(rest.get(start..)?.join("/"))
        }
        HostPathForm::LocalAbsolute(path) | HostPathForm::Relative(path) => {
            relative_local_names(&path, root_keys.len(), target_keys.len())
        }
        HostPathForm::Invalid => None,
    }
}

pub(super) fn normalized_key(text: &str) -> String {
    if cfg!(windows) {
        text.replace('/', "\\").to_ascii_lowercase()
    } else {
        text.to_string()
    }
}

fn starts_with_two_separators(text: &str) -> bool {
    let mut chars = text.chars();
    matches!(chars.next(), Some('/' | '\\')) && matches!(chars.next(), Some('/' | '\\'))
}

fn ends_with_host_separator(text: &OsStr) -> bool {
    let last = text.as_encoded_bytes().last();
    #[cfg(windows)]
    {
        matches!(last, Some(b'\\' | b'/'))
    }
    #[cfg(not(windows))]
    {
        matches!(last, Some(b'/'))
    }
}

fn is_valid_network_segment(segment: &str) -> bool {
    !segment.is_empty() && segment != CUR_DIR_SEGMENT && segment != PARENT_DIR_SEGMENT
}

fn is_valid_network_server(server: &str) -> bool {
    is_valid_network_segment(server) && server != QUESTION_SEGMENT
}

fn build_network_path(server: &str, share: &str, rest: &[String]) -> PathBuf {
    #[cfg(windows)]
    let mut text = format!("{WINDOWS_UNC_PREFIX}{server}\\{share}");
    #[cfg(not(windows))]
    let mut text = format!("{UNIX_DOUBLE_SLASH_ROOT}{server}/{share}");
    for part in rest {
        text.push(HOST_SEPARATOR);
        text.push_str(part);
    }
    PathBuf::from(text)
}

fn normalize_standard_lexical(path: &Path) -> PathBuf {
    let mut prefix: Option<&OsStr> = None;
    let mut has_root = false;
    let mut parts: Vec<&OsStr> = Vec::new();
    for component in path.components() {
        match component {
            Component::Prefix(value) => prefix = Some(value.as_os_str()),
            Component::RootDir => has_root = true,
            Component::CurDir => {}
            Component::ParentDir => {
                let _ = parts.pop();
            }
            Component::Normal(part) => parts.push(part),
        }
    }
    let mut target = OsString::new();
    if let Some(value) = prefix {
        target.push(value);
    }
    if has_root {
        target.push(HOST_SEPARATOR_STR);
    }
    for (index, part) in parts.iter().enumerate() {
        if index > 0 {
            target.push(HOST_SEPARATOR_STR);
        }
        target.push(part);
    }
    PathBuf::from(target)
}

#[cfg(not(windows))]
fn classify_unix_path(text: &str) -> HostPathForm {
    if text.starts_with(UNIX_TRIPLE_SLASH_ROOT) {
        return HostPathForm::LocalAbsolute(PathBuf::from(text));
    }
    if starts_with_two_separators(text) {
        return classify_unix_network(text);
    }
    if text.starts_with(UNIX_SEPARATOR) {
        return HostPathForm::LocalAbsolute(PathBuf::from(text));
    }
    HostPathForm::Relative(PathBuf::from(text))
}

#[cfg(not(windows))]
fn classify_unix_network(text: &str) -> HostPathForm {
    let Some((server, share, tail)) = parse_unix_network_prefix(text) else {
        return HostPathForm::Invalid;
    };
    let mut rest = Vec::new();
    for segment in tail.split(UNIX_SEPARATOR) {
        if segment.is_empty() || segment == CUR_DIR_SEGMENT {
            continue;
        }
        if segment == PARENT_DIR_SEGMENT {
            if rest.pop().is_none() {
                return HostPathForm::Invalid;
            }
            continue;
        }
        rest.push(segment.to_string());
    }
    HostPathForm::Network {
        server: server.to_string(),
        share: share.to_string(),
        rest,
    }
}

#[cfg(not(windows))]
fn parse_unix_network_prefix(text: &str) -> Option<(&str, &str, &str)> {
    let rest = text.strip_prefix(UNIX_DOUBLE_SLASH_ROOT)?;
    if rest.starts_with(UNIX_SEPARATOR) {
        return None;
    }
    let (server, after_server) = rest.split_once(UNIX_SEPARATOR)?;
    if !is_valid_network_server(server) {
        return None;
    }
    let (share, tail) = match after_server.split_once(UNIX_SEPARATOR) {
        Some((share, tail)) => (share, tail),
        None => (after_server, ""),
    };
    if !is_valid_network_segment(share) {
        return None;
    }
    Some((server, share, tail))
}

#[cfg(not(windows))]
fn normalize_unix_network_clamped(server: &str, share: &str, tail: &str) -> PathBuf {
    let mut rest = Vec::new();
    for segment in tail.split(UNIX_SEPARATOR) {
        if segment.is_empty() || segment == CUR_DIR_SEGMENT {
            continue;
        }
        if segment == PARENT_DIR_SEGMENT {
            let _ = rest.pop();
            continue;
        }
        rest.push(segment.to_string());
    }
    build_network_path(server, share, &rest)
}

#[cfg(not(windows))]
fn classify_non_utf8_unix_path(path: &Path) -> HostPathForm {
    let bytes = path.as_os_str().as_encoded_bytes();
    if bytes.is_empty() {
        return HostPathForm::Invalid;
    }
    if bytes.starts_with(UNIX_TRIPLE_SLASH_ROOT.as_bytes()) {
        return HostPathForm::LocalAbsolute(path.to_path_buf());
    }
    if matches!(
        (bytes.first(), bytes.get(1)),
        (Some(b'/' | b'\\'), Some(b'/' | b'\\'))
    ) {
        return HostPathForm::Invalid;
    }
    if bytes.starts_with(b"/") {
        HostPathForm::LocalAbsolute(path.to_path_buf())
    } else {
        HostPathForm::Relative(path.to_path_buf())
    }
}

#[cfg(windows)]
fn is_invalid_windows_segment(segment: &str) -> bool {
    segment.contains(':')
        || matches!(
            Path::new(segment).components().next(),
            Some(Component::Prefix(_))
        )
}

#[cfg(windows)]
fn has_invalid_windows_normal_parts(path: &Path) -> bool {
    for component in path.components() {
        if let Component::Normal(part) = component
            && part.to_str().is_none_or(is_invalid_windows_segment)
        {
            return true;
        }
    }
    false
}

#[cfg(windows)]
fn starts_with_windows_nt_prefix(text: &str) -> bool {
    let mut chars = text.chars();
    matches!(chars.next(), Some('\\' | '/'))
        && chars.next() == Some('?')
        && chars.next() == Some('?')
        && matches!(chars.next(), Some('\\' | '/') | None)
}

#[cfg(windows)]
fn classify_windows_path(text: &str) -> HostPathForm {
    if starts_with_two_separators(text) {
        return classify_windows_network(text);
    }
    if starts_with_windows_nt_prefix(text) {
        return HostPathForm::Invalid;
    }
    let converted = convert_windows_drive_form(text);
    let candidate = PathBuf::from(converted);
    if has_invalid_windows_normal_parts(&candidate) {
        return HostPathForm::Invalid;
    }
    if candidate.has_root() {
        HostPathForm::LocalAbsolute(candidate)
    } else if matches!(candidate.components().next(), Some(Component::Prefix(_))) {
        HostPathForm::Invalid
    } else {
        HostPathForm::Relative(candidate)
    }
}

#[cfg(windows)]
fn classify_windows_network(text: &str) -> HostPathForm {
    let mut components = Path::new(text).components();
    let Some(Component::Prefix(prefix)) = components.next() else {
        return HostPathForm::Invalid;
    };
    let Prefix::UNC(server_os, share_os) = prefix.kind() else {
        return HostPathForm::Invalid;
    };
    let (Some(server), Some(share)) = (server_os.to_str(), share_os.to_str()) else {
        return HostPathForm::Invalid;
    };
    if !is_valid_network_server(server)
        || is_invalid_windows_segment(server)
        || !is_valid_network_segment(share)
        || is_invalid_windows_segment(share)
    {
        return HostPathForm::Invalid;
    }
    let Some(rest) = collect_windows_network_rest(components) else {
        return HostPathForm::Invalid;
    };
    HostPathForm::Network {
        server: server.to_string(),
        share: share.to_string(),
        rest,
    }
}

#[cfg(windows)]
fn collect_windows_network_rest(components: std::path::Components<'_>) -> Option<Vec<String>> {
    let mut rest = Vec::new();
    for component in components {
        match component {
            Component::RootDir | Component::CurDir => {}
            Component::ParentDir => {
                rest.pop()?;
            }
            Component::Normal(part) => {
                let text = part.to_str()?;
                if is_invalid_windows_segment(text) {
                    return None;
                }
                rest.push(text.to_string());
            }
            Component::Prefix(_) => return None,
        }
    }
    Some(rest)
}

#[cfg(windows)]
fn strip_windows_verbatim_for_resolved(text: &str) -> Option<String> {
    let rest = text.strip_prefix(VERBATIM_PREFIX_BACKSLASH)?;
    if rest.contains('/') {
        return None;
    }
    if let Some(drive_path) = strip_verbatim_drive(rest) {
        return Some(drive_path);
    }
    strip_verbatim_unc(rest)
}

#[cfg(windows)]
fn strip_verbatim_drive(rest: &str) -> Option<String> {
    let mut chars = rest.chars();
    let letter = chars.next()?;
    if !letter.is_ascii_alphabetic() || chars.next() != Some(':') || chars.next() != Some('\\') {
        return None;
    }
    if !has_valid_verbatim_tail(chars.as_str()) {
        return None;
    }
    Some(rest.to_string())
}

#[cfg(windows)]
fn strip_verbatim_unc(rest: &str) -> Option<String> {
    let mut chars = rest.chars();
    let is_unc = matches!(chars.next(), Some('u' | 'U'))
        && matches!(chars.next(), Some('n' | 'N'))
        && matches!(chars.next(), Some('c' | 'C'));
    if !is_unc || chars.next() != Some('\\') {
        return None;
    }
    let after_unc = chars.as_str();
    let (server, after_server) = after_unc.split_once('\\')?;
    if !is_valid_network_server(server) || is_invalid_windows_segment(server) {
        return None;
    }
    let (share, tail) = match after_server.split_once('\\') {
        Some((share, tail)) => (share, tail),
        None => (after_server, ""),
    };
    if !is_valid_network_segment(share) || is_invalid_windows_segment(share) {
        return None;
    }
    if !has_valid_verbatim_tail(tail) {
        return None;
    }
    Some(format!("{WINDOWS_UNC_PREFIX}{after_unc}"))
}

#[cfg(windows)]
fn has_valid_verbatim_tail(tail: &str) -> bool {
    if tail.is_empty() {
        return true;
    }
    for segment in tail.split('\\') {
        if !is_valid_network_segment(segment) || is_invalid_windows_segment(segment) {
            return false;
        }
    }
    true
}

fn component_keys(form: &HostPathForm) -> Option<Vec<String>> {
    match form {
        HostPathForm::Invalid => None,
        HostPathForm::Network {
            server,
            share,
            rest,
        } => {
            let mut keys = Vec::with_capacity(rest.len() + NETWORK_PREFIX_KEY_COUNT);
            keys.push(NETWORK_ROOT_KEY.to_string());
            keys.push(format!("s:{}", normalized_key(server)));
            keys.push(format!("h:{}", normalized_key(share)));
            for part in rest {
                keys.push(format!("n:{}", normalized_key(part)));
            }
            Some(keys)
        }
        HostPathForm::LocalAbsolute(path) | HostPathForm::Relative(path) => {
            let keys = local_component_keys(path);
            if keys.is_empty() { None } else { Some(keys) }
        }
    }
}

fn local_component_keys(path: &Path) -> Vec<String> {
    let mut keys = Vec::new();
    for component in path.components() {
        match component {
            Component::Prefix(prefix) => keys.push(format!(
                "p:{}",
                normalized_key(prefix.as_os_str().to_string_lossy().as_ref())
            )),
            Component::RootDir => keys.push(ROOT_COMPONENT_KEY.to_string()),
            Component::Normal(name) => keys.push(format!(
                "n:{}",
                normalized_key(name.to_string_lossy().as_ref())
            )),
            Component::ParentDir => keys.push(PARENT_COMPONENT_KEY.to_string()),
            Component::CurDir => {}
        }
    }
    keys
}

fn relative_local_names(path: &Path, root_len: usize, target_len: usize) -> Option<String> {
    let mut names = Vec::new();
    let mut seen = 0_usize;
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::Normal(name) => {
                if seen >= root_len {
                    names.push(name.to_string_lossy().into_owned());
                }
                seen += 1;
            }
            Component::ParentDir => {
                if seen >= root_len {
                    return None;
                }
                seen += 1;
            }
            Component::Prefix(_) | Component::RootDir => {
                seen += 1;
            }
        }
    }
    if seen != target_len {
        return None;
    }
    Some(names.join("/"))
}
