//! Resolve workspace paths before the pure approval rule.
//!
//! Rules: spec 05 B34, B156, B188 to B199 and spec 12 B3.

use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use raktar_core::{ChangedPaths, MAX_CHANGED_PATHS, path_has_git_part};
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
    if raw_paths.is_empty()
        || raw_paths.len() > MAX_CHANGED_PATHS
        || raw_paths.iter().any(|path| path_has_git_part(path))
    {
        return ChangedPaths::Unknown;
    }
    let Some(resolved) = resolve_path_list(raw_paths, folder) else {
        return ChangedPaths::Unknown;
    };
    let guards = match against_paths {
        ChangedPaths::Unknown => return ChangedPaths::Unknown,
        ChangedPaths::Known(raw_against) if raw_against.is_empty() => Vec::new(),
        ChangedPaths::Known(raw_against) => {
            if raw_against.len() > MAX_CHANGED_PATHS
                || raw_against.iter().any(|path| path_has_git_part(path))
            {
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
        .any(|path| !is_below_folder(Path::new(path), folder) || path_has_git_part(path))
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
    #[cfg(windows)]
    if has_alternate_colon(raw) {
        return None;
    }
    if raw.trim().is_empty() || raw.contains('\0') || has_parent_dir(raw_path) {
        return None;
    }
    if cfg!(windows) && has_windows_trailing_dot_or_space(raw) {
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
    #[cfg(windows)]
    if has_different_prefix(&candidate, folder) {
        return None;
    }
    resolve_existing_or_new(&candidate)
}

fn has_windows_trailing_dot_or_space(path: &str) -> bool {
    path.split(['/', '\\'])
        .any(|part| part != "." && part != ".." && (part.ends_with('.') || part.ends_with(' ')))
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

#[cfg(windows)]
fn has_alternate_colon(path: &str) -> bool {
    let bytes = path.as_bytes();
    let drive_colon = if bytes.len() >= 2
        && bytes.first().is_some_and(u8::is_ascii_alphabetic)
        && bytes.get(1) == Some(&b':')
    {
        Some(1)
    } else if bytes.len() >= 6
        && (bytes.starts_with(b"\\\\?\\") || bytes.starts_with(b"\\\\.\\"))
        && bytes.get(4).is_some_and(u8::is_ascii_alphabetic)
        && bytes.get(5) == Some(&b':')
    {
        Some(5)
    } else {
        None
    };
    bytes
        .iter()
        .enumerate()
        .any(|(index, &byte)| byte == b':' && Some(index) != drive_colon)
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

#[cfg(windows)]
fn prefix_kind(path: &Path) -> Option<std::path::Prefix<'_>> {
    match path.components().next()? {
        Component::Prefix(prefix) => Some(prefix.kind()),
        _ => None,
    }
}

#[cfg(windows)]
fn is_network_or_device_prefix(prefix: &std::path::Prefix<'_>) -> bool {
    matches!(
        prefix,
        std::path::Prefix::UNC(_, _)
            | std::path::Prefix::VerbatimUNC(_, _)
            | std::path::Prefix::DeviceNS(_)
            | std::path::Prefix::Verbatim(_)
    )
}

#[cfg(windows)]
fn same_windows_prefix(left: &std::path::Prefix<'_>, right: &std::path::Prefix<'_>) -> bool {
    use std::path::Prefix;
    match (left, right) {
        (Prefix::UNC(a, b), Prefix::UNC(c, d))
        | (Prefix::UNC(a, b), Prefix::VerbatimUNC(c, d))
        | (Prefix::VerbatimUNC(a, b), Prefix::UNC(c, d))
        | (Prefix::VerbatimUNC(a, b), Prefix::VerbatimUNC(c, d)) => {
            same_os_text(a, c) && same_os_text(b, d)
        }
        (Prefix::DeviceNS(a), Prefix::DeviceNS(b)) | (Prefix::Verbatim(a), Prefix::Verbatim(b)) => {
            same_os_text(a, b)
        }
        (Prefix::Disk(a), Prefix::Disk(b))
        | (Prefix::Disk(a), Prefix::VerbatimDisk(b))
        | (Prefix::VerbatimDisk(a), Prefix::Disk(b))
        | (Prefix::VerbatimDisk(a), Prefix::VerbatimDisk(b)) => a.eq_ignore_ascii_case(b),
        _ => false,
    }
}

#[cfg(windows)]
fn same_os_text(left: &std::ffi::OsStr, right: &std::ffi::OsStr) -> bool {
    left.to_string_lossy()
        .eq_ignore_ascii_case(&right.to_string_lossy())
}

#[cfg(windows)]
fn has_different_prefix(path: &Path, folder: &Path) -> bool {
    let Some(path_prefix) = prefix_kind(path) else {
        return false;
    };
    let Some(folder_prefix) = prefix_kind(folder) else {
        return false;
    };
    if !is_network_or_device_prefix(&path_prefix) {
        return false;
    }
    !same_windows_prefix(&path_prefix, &folder_prefix)
}

fn resolve_existing_or_new(candidate: &Path) -> Option<PathBuf> {
    #[cfg(test)]
    probe::note();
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

#[cfg(test)]
mod probe {
    use std::cell::Cell;

    thread_local! {
        static RESOLVE_CALLS: Cell<usize> = const { Cell::new(0) };
    }

    pub(super) fn reset() {
        RESOLVE_CALLS.with(|count| count.set(0));
    }

    pub(super) fn count() -> usize {
        RESOLVE_CALLS.with(Cell::get)
    }

    pub(super) fn note() {
        RESOLVE_CALLS.with(|count| count.set(count.get().saturating_add(1)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use raktar_core::ApprovalOutcome;
    use raktar_messages::PermissionMode;
    use raktar_provider_acp::{ApprovalToolKind, ChangedPaths as DriverChangedPaths};

    #[test]
    // Spec 05 B34 and B189: resolve only for Accept edits file changes without policy denial.
    fn resolves_paths_only_for_accept_edits_file_change_without_policy_denial() {
        let folder = std::env::temp_dir().to_string_lossy().into_owned();
        let inside = std::env::temp_dir()
            .join("raktar-agent-file.txt")
            .to_string_lossy()
            .into_owned();
        let changed = DriverChangedPaths::Known(vec![inside]);
        let against = DriverChangedPaths::Known(Vec::new());
        let no_resolve = [
            (
                PermissionMode::AskFirst,
                ApprovalToolKind::Edit,
                false,
                ApprovalOutcome::Request,
            ),
            (
                PermissionMode::AcceptEdits,
                ApprovalToolKind::Edit,
                true,
                ApprovalOutcome::DeclineByPolicy,
            ),
            (
                PermissionMode::AcceptEdits,
                ApprovalToolKind::Execute,
                false,
                ApprovalOutcome::Request,
            ),
            (
                PermissionMode::AcceptEdits,
                ApprovalToolKind::Read,
                false,
                ApprovalOutcome::ApproveWithoutPerson,
            ),
            (
                PermissionMode::RoutineActions,
                ApprovalToolKind::Edit,
                false,
                ApprovalOutcome::Request,
            ),
        ];
        for (mode, kind, denied, expected) in no_resolve {
            probe::reset();
            let outcome = crate::provider_worker::policy::outcome_for(
                mode, kind, &changed, &against, &folder, denied,
            );
            assert_eq!(outcome, expected);
            assert_eq!(probe::count(), 0, "{mode:?} {kind:?} {denied}");
        }
        probe::reset();
        let allowed = crate::provider_worker::policy::outcome_for(
            PermissionMode::AcceptEdits,
            ApprovalToolKind::Edit,
            &changed,
            &against,
            &folder,
            false,
        );
        assert_eq!(allowed, ApprovalOutcome::ApproveWithoutPerson);
        assert!(probe::count() > 0);
    }

    #[cfg(windows)]
    #[test]
    // Spec 05 B192: a different network or device prefix counts as outside without access.
    fn windows_different_prefix_counts_as_outside_without_access() {
        probe::reset();
        let folder = Path::new(r"C:\work\project");
        let external = r"\\?\GLOBALROOT\Device\Null\file.txt";
        assert!(resolve_changed_path(external, folder).is_none());
        assert_eq!(probe::count(), 0);
    }

    #[test]
    fn probe_counter_is_per_thread() {
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
        let worker_barrier = std::sync::Arc::clone(&barrier);
        let handle = std::thread::spawn(move || {
            probe::reset();
            for _ in 0..7 {
                probe::note();
            }
            worker_barrier.wait();
            worker_barrier.wait();
            probe::count()
        });
        probe::reset();
        barrier.wait();
        probe::reset();
        barrier.wait();
        assert_eq!(handle.join().expect("join probe thread"), 7);
    }
}
