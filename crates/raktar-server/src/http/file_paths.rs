//! Pure path rules shared by the file routes of spec 16 and spec 19.

#[cfg(windows)]
use std::path::Prefix;
use std::path::{Component, Path, PathBuf};

#[cfg(not(windows))]
const UNIX_DOUBLE_SLASH_ROOT: &str = "//";
#[cfg(not(windows))]
const MIN_UNIX_NETWORK_PARTS: usize = 2;
const ROOT_COMPONENT_KEY: &str = "root";
const UNIX_NETWORK_ROOT_KEY: &str = "network-root";
const PARENT_COMPONENT_KEY: &str = "..";

pub(super) enum RelativePath {
    Parts(Vec<String>),
    NamesFolder,
}

pub(super) fn normalize_lexical(path: &Path) -> PathBuf {
    #[cfg(not(windows))]
    if has_unix_double_slash_root(path) {
        return normalize_unix_double_slash(path);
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
fn normalize_unix_double_slash(path: &Path) -> PathBuf {
    let mut parts = Vec::new();
    for component in path.components() {
        match component {
            Component::CurDir | Component::RootDir | Component::Prefix(_) => {}
            Component::ParentDir => {
                let _ = parts.pop();
            }
            Component::Normal(part) => parts.push(part),
        }
    }
    let mut normalized = PathBuf::from(UNIX_DOUBLE_SLASH_ROOT);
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
        has_unix_double_slash_root(path) && unix_normal_count(path) >= MIN_UNIX_NETWORK_PARTS
    }
}

#[cfg(not(windows))]
fn unix_normal_count(path: &Path) -> usize {
    path.components()
        .filter(|component| matches!(component, Component::Normal(_)))
        .count()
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
    let root_key = if has_unix_double_slash_root(path) {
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

fn has_unix_double_slash_root(path: &Path) -> bool {
    #[cfg(not(windows))]
    {
        path.as_os_str()
            .as_encoded_bytes()
            .starts_with(UNIX_DOUBLE_SLASH_ROOT.as_bytes())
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
