//! Pure path rules shared by the file routes of spec 16 and spec 19.

#[cfg(windows)]
use std::path::Prefix;
use std::path::{Component, Path, PathBuf};

#[cfg(not(windows))]
const UNIX_DOUBLE_SLASH_ROOT: &str = "//";
#[cfg(not(windows))]
const UNIX_SEPARATOR: char = '/';
#[cfg(not(windows))]
const CUR_DIR_SEGMENT: &str = ".";
#[cfg(not(windows))]
const PARENT_DIR_SEGMENT: &str = "..";
#[cfg(not(windows))]
const QUESTION_SEGMENT: &str = "?";
const ROOT_COMPONENT_KEY: &str = "root";
const UNIX_NETWORK_ROOT_KEY: &str = "network-root";
const PARENT_COMPONENT_KEY: &str = "..";

#[cfg(not(windows))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct UnixNetworkPrefix<'a> {
    server: &'a str,
    share: &'a str,
    tail: &'a str,
}

pub(super) enum RelativePath {
    Parts(Vec<String>),
    NamesFolder,
}

#[cfg(not(windows))]
fn parse_unix_network_prefix(text: &str) -> Option<UnixNetworkPrefix<'_>> {
    let rest = text.strip_prefix(UNIX_DOUBLE_SLASH_ROOT)?;
    if rest.starts_with(UNIX_SEPARATOR) {
        return None;
    }
    let (server, after_server) = rest.split_once(UNIX_SEPARATOR)?;
    if !is_valid_unix_network_segment(server) || server == QUESTION_SEGMENT {
        return None;
    }
    let (share, tail) = match after_server.split_once(UNIX_SEPARATOR) {
        Some((share, tail)) => (share, tail),
        None => (after_server, ""),
    };
    if !is_valid_unix_network_segment(share) {
        return None;
    }
    Some(UnixNetworkPrefix {
        server,
        share,
        tail,
    })
}

#[cfg(not(windows))]
fn is_valid_unix_network_segment(segment: &str) -> bool {
    !segment.is_empty() && segment != CUR_DIR_SEGMENT && segment != PARENT_DIR_SEGMENT
}

pub(super) fn normalize_lexical(path: &Path) -> PathBuf {
    #[cfg(not(windows))]
    if let Some(prefix) = path.to_str().and_then(parse_unix_network_prefix) {
        return normalize_unix_network_clamped(prefix);
    }
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                let _ = normalized.pop();
            }
            _ => normalized.push(component.as_os_str()),
        }
    }
    normalized
}

#[cfg(not(windows))]
fn normalize_unix_network_clamped(prefix: UnixNetworkPrefix<'_>) -> PathBuf {
    let mut parts = Vec::new();
    for segment in prefix.tail.split(UNIX_SEPARATOR) {
        if segment.is_empty() || segment == CUR_DIR_SEGMENT {
            continue;
        }
        if segment == PARENT_DIR_SEGMENT {
            let _ = parts.pop();
            continue;
        }
        parts.push(segment);
    }
    build_unix_network_path(prefix.server, prefix.share, &parts)
}

#[cfg(not(windows))]
fn normalize_unix_network_path(path: &Path) -> Option<PathBuf> {
    let prefix = path.to_str().and_then(parse_unix_network_prefix)?;
    let mut parts = Vec::new();
    for segment in prefix.tail.split(UNIX_SEPARATOR) {
        if segment.is_empty() || segment == CUR_DIR_SEGMENT {
            continue;
        }
        if segment == PARENT_DIR_SEGMENT {
            parts.pop()?;
            continue;
        }
        parts.push(segment);
    }
    Some(build_unix_network_path(prefix.server, prefix.share, &parts))
}

#[cfg(not(windows))]
fn build_unix_network_path(server: &str, share: &str, parts: &[&str]) -> PathBuf {
    let mut normalized = PathBuf::from(format!("{UNIX_DOUBLE_SLASH_ROOT}{server}/{share}"));
    for part in parts {
        normalized.push(part);
    }
    normalized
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
                parts.push(part.to_string_lossy().into_owned());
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
    let mut target = folder.to_path_buf();
    for part in &parts {
        target.push(part);
    }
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

pub(super) fn path_is_same(left: &Path, right: &Path) -> bool {
    component_keys(left) == component_keys(right)
}

pub(super) fn path_is_within(candidate: &Path, base: &Path) -> bool {
    let base_keys = component_keys(base);
    !base_keys.is_empty() && component_keys(candidate).starts_with(&base_keys)
}

pub(super) fn path_is_strictly_within(candidate: &Path, base: &Path) -> bool {
    let candidate_keys = component_keys(candidate);
    let base_keys = component_keys(base);
    !base_keys.is_empty()
        && candidate_keys.len() > base_keys.len()
        && candidate_keys.starts_with(&base_keys)
}

pub(super) fn is_host_network_path(path: &Path) -> bool {
    #[cfg(windows)]
    {
        matches!(
            path.components().next(),
            Some(Component::Prefix(prefix))
                if match prefix.kind() {
                    Prefix::UNC(server, share) | Prefix::VerbatimUNC(server, share) => {
                        !server.is_empty() && !share.is_empty()
                    }
                    _ => false,
                }
        )
    }
    #[cfg(not(windows))]
    {
        path.to_str().and_then(parse_unix_network_prefix).is_some()
    }
}

pub(super) fn normalize_host_network_path(path: &Path) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        if !is_host_network_path(path) {
            return None;
        }
        let normalized = normalize_lexical(path);
        if !is_host_network_path(&normalized) {
            return None;
        }
        Some(normalized)
    }
    #[cfg(not(windows))]
    {
        normalize_unix_network_path(path)
    }
}

pub(super) fn relative_path_from_root(root: &Path, target: &Path) -> Option<String> {
    let root_keys = component_keys(root);
    let target_keys = component_keys(target);
    if target_keys.len() < root_keys.len() || !target_keys.starts_with(&root_keys) {
        return None;
    }
    let root_len = root_keys.len();
    let mut names = Vec::new();
    let mut seen = 0_usize;
    for component in target.components() {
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
    if seen != target_keys.len() {
        return None;
    }
    Some(names.join("/"))
}

fn component_keys(path: &Path) -> Vec<String> {
    let root_key = if has_unix_network_root(path) {
        UNIX_NETWORK_ROOT_KEY
    } else {
        ROOT_COMPONENT_KEY
    };
    let mut keys = Vec::new();
    for component in path.components() {
        match component {
            Component::Prefix(prefix) => keys.push(format!(
                "p:{}",
                normalized_key(prefix.as_os_str().to_string_lossy().as_ref())
            )),
            Component::RootDir => keys.push(root_key.to_string()),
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

fn has_unix_network_root(path: &Path) -> bool {
    #[cfg(not(windows))]
    {
        is_host_network_path(path)
    }
    #[cfg(windows)]
    {
        let _ = path;
        false
    }
}

pub(super) fn normalized_key(text: &str) -> String {
    if cfg!(windows) {
        text.replace('/', "\\").to_ascii_lowercase()
    } else {
        text.to_string()
    }
}
