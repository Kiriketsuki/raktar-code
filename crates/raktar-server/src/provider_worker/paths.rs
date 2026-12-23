//! Resolve workspace paths before the pure approval rule.
//!
//! Rules: spec 05 B34, B156 and the Accept edits path rules of issue 370.

use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use raktar_core::{ChangedPaths, MAX_CHANGED_PATHS};
use raktar_provider_acp::ChangedPaths as DriverChangedPaths;

use super::policy::map_changed_paths;

pub(super) fn resolved_inputs(
    changed_paths: &DriverChangedPaths,
    against_paths: &DriverChangedPaths,
    folder: &str,
) -> (String, ChangedPaths) {
    let Some(folder_path) = resolve_folder(folder) else {
        return (String::new(), ChangedPaths::Unknown);
    };
    let Some(folder_text) = folder_path.to_str() else {
        return (String::new(), ChangedPaths::Unknown);
    };
    let core_paths = resolve_for_rule(
        &map_changed_paths(changed_paths),
        &map_changed_paths(against_paths),
        &folder_path,
    );
    (folder_text.to_owned(), core_paths)
}

fn resolve_folder(folder: &str) -> Option<PathBuf> {
    let path = Path::new(folder);
    if folder.trim().is_empty() || !path.is_absolute() || has_parent_dir(path) {
        return None;
    }
    fs::canonicalize(path).ok()
}

fn resolve_for_rule(
    changed_paths: &ChangedPaths,
    against_paths: &ChangedPaths,
    folder: &Path,
) -> ChangedPaths {
    let ChangedPaths::Known(raw_paths) = changed_paths else {
        return ChangedPaths::Unknown;
    };
    if raw_paths.is_empty() || raw_paths.len() > MAX_CHANGED_PATHS {
        return ChangedPaths::Unknown;
    }
    let Some(resolved) = resolve_path_list(raw_paths, folder) else {
        return ChangedPaths::Unknown;
    };
    let guards = match against_paths {
        ChangedPaths::Unknown => return ChangedPaths::Unknown,
        ChangedPaths::Known(raw_against) if raw_against.is_empty() => Vec::new(),
        ChangedPaths::Known(raw_against) => {
            if raw_against.len() > MAX_CHANGED_PATHS {
                return ChangedPaths::Unknown;
            }
            let Some(paths) = resolve_path_list(raw_against, folder) else {
                return ChangedPaths::Unknown;
            };
            paths
        }
    };
    if guards
        .iter()
        .any(|path| !is_below_folder(Path::new(path), folder))
    {
        return ChangedPaths::Unknown;
    }
    ChangedPaths::Known(resolved)
}

fn resolve_path_list(raw_paths: &[String], folder: &Path) -> Option<Vec<String>> {
    let mut resolved = Vec::with_capacity(raw_paths.len());
    for raw_path in raw_paths {
        let path = resolve_changed_path(raw_path, folder)?;
        let text = path.to_str()?;
        resolved.push(text.to_owned());
    }
    Some(resolved)
}

fn is_below_folder(path: &Path, folder: &Path) -> bool {
    path.starts_with(folder) && path.components().count() > folder.components().count()
}

fn resolve_changed_path(raw: &str, folder: &Path) -> Option<PathBuf> {
    let raw_path = Path::new(raw);
    if raw.trim().is_empty() || raw.contains('\0') || has_parent_dir(raw_path) {
        return None;
    }
    let candidate = if raw_path.is_absolute() {
        raw_path.to_path_buf()
    } else {
        if !is_plain_relative(raw, raw_path) {
            return None;
        }
        folder.join(raw_path)
    };
    resolve_existing_or_new(&candidate)
}

fn is_plain_relative(raw: &str, path: &Path) -> bool {
    if path.has_root() {
        return false;
    }
    if raw.starts_with('~') || has_drive_letter(raw) || has_address_scheme(raw) {
        return false;
    }
    !(cfg!(not(windows)) && raw.contains('\\'))
}

fn has_parent_dir(path: &Path) -> bool {
    path.components()
        .any(|component| matches!(component, Component::ParentDir))
}

fn has_drive_letter(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    let Some(&first) = bytes.first() else {
        return false;
    };
    first.is_ascii_alphabetic() && bytes.get(1) == Some(&b':')
}

fn has_address_scheme(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    let Some(&first) = bytes.first() else {
        return false;
    };
    if !first.is_ascii_alphabetic() {
        return false;
    }
    for &byte in bytes.iter().skip(1) {
        if byte == b':' {
            return true;
        }
        if !(byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.')) {
            return false;
        }
    }
    false
}

fn resolve_existing_or_new(candidate: &Path) -> Option<PathBuf> {
    for ancestor in candidate.ancestors() {
        match fs::canonicalize(ancestor) {
            Ok(resolved) => {
                let remainder = candidate.strip_prefix(ancestor).ok()?;
                if remainder.as_os_str().is_empty() {
                    return Some(resolved);
                }
                if !resolved.is_dir() {
                    return None;
                }
                return Some(resolved.join(remainder));
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                match fs::symlink_metadata(ancestor) {
                    Ok(_) => return None,
                    Err(meta_error) if meta_error.kind() == io::ErrorKind::NotFound => {}
                    Err(_) => return None,
                }
            }
            Err(_) => return None,
        }
    }
    None
}
