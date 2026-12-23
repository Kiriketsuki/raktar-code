//! Workspace root normalization and folder checks for project create.
//! Spec 07 B3, B4, B7 and E5 to E10.

use std::fs;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};

#[cfg(not(windows))]
const UNIX_HOME_ENV: &str = "HOME";
#[cfg(windows)]
const WINDOWS_HOME_ENV: &str = "USERPROFILE";
#[cfg(windows)]
const WINDOWS_DRIVE_ENV: &str = "HOMEDRIVE";
#[cfg(windows)]
const WINDOWS_PATH_ENV: &str = "HOMEPATH";
const HOME_MARKER: &str = "~";
const HOME_MARKER_PREFIXES: [&str; 2] = ["~/", "~\\"];
const WSL_SHARE_PREFIXES: [&str; 2] = ["\\\\wsl$\\", "\\\\wsl.localhost\\"];
const LONG_UNC_PREFIX: &str = r"\\?\unc\";
const GIT_ENTRY_NAME: &str = ".git";
const WORKTREE_METADATA_FILES: [&str; 3] = ["HEAD", "commondir", "gitdir"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ProjectFolderError {
    HomeUnavailable,
    WorkingFolderUnavailable,
    InvalidText,
    WslShare,
    Missing,
    NotDirectory,
    CreateFailed,
    Unreadable,
    WorktreeMetadata,
}

/// Normalize a client workspace root under spec 07 B3 and B4.
pub(crate) fn normalize_workspace_root(raw: &str) -> Result<PathBuf, ProjectFolderError> {
    let expanded = expand_home_marker(raw)?;
    let absolute = if expanded.is_absolute() {
        expanded
    } else {
        working_folder()?.join(expanded)
    };
    let normalized = normalize_lexical(&absolute);
    if is_wsl_share(&normalized) {
        return Err(ProjectFolderError::WslShare);
    }
    Ok(normalized)
}

/// Check an existing folder or create a missing one under spec 07 B7 and E5 to E10.
pub(crate) fn prepare_workspace_folder(
    path: &Path,
    create_folder: bool,
) -> Result<(), ProjectFolderError> {
    match fs::metadata(path) {
        Ok(metadata) => check_existing_folder(path, &metadata),
        Err(error) if is_missing_folder_error(error.kind()) => {
            create_missing_folder(path, create_folder)
        }
        Err(_) => Err(ProjectFolderError::Unreadable),
    }
}

fn is_missing_folder_error(kind: ErrorKind) -> bool {
    matches!(kind, ErrorKind::NotFound | ErrorKind::NotADirectory)
}

pub(crate) fn path_to_text(path: &Path) -> Result<String, ProjectFolderError> {
    path.to_str()
        .map(str::to_string)
        .ok_or(ProjectFolderError::InvalidText)
}

fn check_existing_folder(path: &Path, metadata: &fs::Metadata) -> Result<(), ProjectFolderError> {
    if !metadata.is_dir() {
        return Err(ProjectFolderError::NotDirectory);
    }
    if is_worktree_metadata_folder(path) {
        return Err(ProjectFolderError::WorktreeMetadata);
    }
    Ok(())
}

fn create_missing_folder(path: &Path, create_folder: bool) -> Result<(), ProjectFolderError> {
    if !create_folder {
        return Err(ProjectFolderError::Missing);
    }
    fs::create_dir_all(path).map_err(|_| ProjectFolderError::CreateFailed)
}

fn expand_home_marker(raw: &str) -> Result<PathBuf, ProjectFolderError> {
    if raw == HOME_MARKER {
        return home_folder();
    }
    for prefix in HOME_MARKER_PREFIXES {
        if let Some(rest) = raw.strip_prefix(prefix) {
            let home = home_folder()?;
            if rest.is_empty() {
                return Ok(home);
            }
            return Ok(home.join(rest));
        }
    }
    Ok(PathBuf::from(raw))
}

fn working_folder() -> Result<PathBuf, ProjectFolderError> {
    std::env::current_dir().map_err(|_| ProjectFolderError::WorkingFolderUnavailable)
}

#[cfg(windows)]
fn home_folder() -> Result<PathBuf, ProjectFolderError> {
    if let Some(value) = std::env::var_os(WINDOWS_HOME_ENV)
        && !value.is_empty()
    {
        return Ok(PathBuf::from(value));
    }
    match (
        std::env::var_os(WINDOWS_DRIVE_ENV),
        std::env::var_os(WINDOWS_PATH_ENV),
    ) {
        (Some(drive), Some(path)) if !drive.is_empty() && !path.is_empty() => {
            let mut home = drive;
            home.push(path);
            Ok(PathBuf::from(home))
        }
        _ => Err(ProjectFolderError::HomeUnavailable),
    }
}

#[cfg(not(windows))]
fn home_folder() -> Result<PathBuf, ProjectFolderError> {
    std::env::var_os(UNIX_HOME_ENV)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .ok_or(ProjectFolderError::HomeUnavailable)
}

fn normalize_lexical(path: &Path) -> PathBuf {
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Prefix(prefix) => normalized.push(prefix.as_os_str()),
            Component::RootDir => normalized.push(component.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                let _ = normalized.pop();
            }
            Component::Normal(part) => normalized.push(part),
        }
    }
    normalized
}

fn is_wsl_share(path: &Path) -> bool {
    cfg!(windows) && has_wsl_share_prefix(&path.to_string_lossy())
}

fn has_wsl_share_prefix(text: &str) -> bool {
    let normalized = normalized_unc_path(text);
    WSL_SHARE_PREFIXES
        .iter()
        .any(|prefix| normalized.starts_with(prefix))
}

fn normalized_unc_path(text: &str) -> String {
    let normalized = text.replace('/', "\\").to_ascii_lowercase();
    match normalized.strip_prefix(LONG_UNC_PREFIX) {
        Some(rest) => format!("\\\\{rest}"),
        None => normalized,
    }
}

fn is_worktree_metadata_folder(path: &Path) -> bool {
    if path.join(GIT_ENTRY_NAME).exists() {
        return false;
    }
    WORKTREE_METADATA_FILES
        .iter()
        .all(|name| path.join(name).is_file())
}

#[cfg(test)]
mod tests {
    use super::{has_wsl_share_prefix, normalize_lexical};
    use std::path::Path;

    #[test]
    fn e9_wsl_share_prefix_matches_both_windows_share_names() {
        assert!(has_wsl_share_prefix(r"\\wsl$\Ubuntu\home\person"));
        assert!(has_wsl_share_prefix(r"\\WSL.LOCALHOST\Ubuntu\home"));
        assert!(!has_wsl_share_prefix(r"C:\Users\person\work"));
    }

    #[test]
    fn e9_wsl_share_prefix_matches_forward_slashes_and_long_unc_forms() {
        assert!(has_wsl_share_prefix("//wsl.localhost/Ubuntu/home"));
        assert!(has_wsl_share_prefix(r"//wsl.localhost\Ubuntu\home"));
        assert!(has_wsl_share_prefix(r"\\?\UNC\wsl.localhost\Ubuntu\home"));
        assert!(has_wsl_share_prefix(r"\\?\UNC\wsl$\Ubuntu\home"));
        assert!(has_wsl_share_prefix("//?/UNC/wsl.localhost/Ubuntu/home"));
        assert!(has_wsl_share_prefix(r"\\?\unc\WSL$\Ubuntu\home"));
        assert!(!has_wsl_share_prefix(r"\\server\share"));
        assert!(!has_wsl_share_prefix(r"C:\work\wsl.localhost"));
    }

    #[test]
    fn b4_lexical_normalize_removes_trailing_separators_and_dot_segments() {
        let path = Path::new("/work/folder/./child/..");
        assert_eq!(normalize_lexical(path), Path::new("/work/folder"));
    }
}
