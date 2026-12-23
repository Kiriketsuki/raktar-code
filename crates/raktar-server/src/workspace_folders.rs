//! Allowed workspace folders and shared path link resolution.
//! Spec 07 B14, B15, B27, B29 and issue #104.

use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};

use raktar_core::{PROJECT_RECORD_KIND, read_project_record};

use crate::store_task::{StoreHandle, StoreTaskError};

pub const FOLDER_NOT_ALLOWED_REASON: &str = "folder-not-allowed";
pub const FOLDER_NOT_ALLOWED_MESSAGE: &str = "the folder is not an allowed workspace folder";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathResolveError {
    NotFound,
    Unreadable,
}

impl PathResolveError {
    pub fn tag(self) -> &'static str {
        match self {
            Self::NotFound => "path-resolve-not-found",
            Self::Unreadable => "path-resolve-unreadable",
        }
    }

    pub fn message(self) -> &'static str {
        match self {
            Self::NotFound => "the path could not be resolved",
            Self::Unreadable => "the path links could not be resolved",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkspaceFolderError {
    Store(StoreTaskError),
    Decode,
    Blocking,
    Resolve(PathResolveError),
    NotAllowed,
}

impl WorkspaceFolderError {
    pub fn reason(&self) -> &'static str {
        match self {
            Self::Store(error) => error.tag(),
            Self::Decode => "workspace-folder-decode-failed",
            Self::Blocking => "workspace-folder-task-failed",
            Self::Resolve(error) => error.tag(),
            Self::NotAllowed => FOLDER_NOT_ALLOWED_REASON,
        }
    }

    pub fn message(&self) -> &str {
        match self {
            Self::Store(error) => error.message(),
            Self::Decode => "stored project record could not be decoded",
            Self::Blocking => "the workspace folder task ended without a result",
            Self::Resolve(error) => error.message(),
            Self::NotAllowed => FOLDER_NOT_ALLOWED_MESSAGE,
        }
    }
}

impl From<PathResolveError> for WorkspaceFolderError {
    fn from(error: PathResolveError) -> Self {
        Self::Resolve(error)
    }
}

/// Resolve links in a path. A missing tail stays after its resolved existing part.
pub fn resolve_path_links(path: &Path) -> Result<PathBuf, PathResolveError> {
    let absolute = absolute_path(path)?;
    for ancestor in absolute.ancestors() {
        match std::fs::canonicalize(ancestor) {
            Ok(resolved) => {
                let remainder = absolute
                    .strip_prefix(ancestor)
                    .map_err(|_| PathResolveError::Unreadable)?;
                if remainder.as_os_str().is_empty() {
                    return Ok(resolved);
                }
                if !resolved.is_dir() {
                    return Err(PathResolveError::NotFound);
                }
                return Ok(resolved.join(remainder));
            }
            Err(error) if error.kind() == ErrorKind::NotFound => {
                match std::fs::symlink_metadata(ancestor) {
                    Ok(_) => return Err(PathResolveError::NotFound),
                    Err(meta_error) if meta_error.kind() == ErrorKind::NotFound => {}
                    Err(_) => return Err(PathResolveError::Unreadable),
                }
            }
            Err(_) => return Err(PathResolveError::Unreadable),
        }
    }
    Err(PathResolveError::NotFound)
}

/// Build the allowed workspace folders of the local desktop session.
pub fn allowed_workspace_folders(start_folder: &Path, project_roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut folders = Vec::new();
    if let Ok(resolved) = resolve_path_links(start_folder) {
        push_unique(&mut folders, resolved);
    }
    for root in project_roots {
        let Ok(resolved) = resolve_path_links(root) else {
            continue;
        };
        if is_root_folder(&resolved) {
            continue;
        }
        push_unique(&mut folders, resolved);
    }
    folders
}

fn allowed_project_roots(project_roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    for root in project_roots {
        let Ok(resolved) = resolve_path_links(root) else {
            continue;
        };
        if is_root_folder(&resolved) {
            continue;
        }
        push_unique(&mut roots, resolved);
    }
    roots
}

/// Check a folder against a folder set that the caller gives.
pub fn folder_in_folder_set(
    folder: &Path,
    folders: &[PathBuf],
) -> Result<bool, WorkspaceFolderError> {
    let Ok(resolved) = resolve_path_links(folder) else {
        return Ok(false);
    };
    Ok(folder_in_resolved_set(&resolved, folders))
}

fn folder_in_resolved_set(candidate: &Path, folders: &[PathBuf]) -> bool {
    for entry in folders {
        let Ok(resolved) = resolve_path_links(entry) else {
            continue;
        };
        if path_is_within(candidate, &resolved) {
            return true;
        }
    }
    false
}

/// Check a workspace write folder against the project workspace roots.
pub fn folder_in_project_roots(
    folder: &Path,
    project_roots: &[PathBuf],
) -> Result<bool, WorkspaceFolderError> {
    let Ok(resolved) = resolve_path_links(folder) else {
        return Ok(false);
    };
    let roots = allowed_project_roots(project_roots);
    Ok(roots.iter().any(|root| path_is_within(&resolved, root)))
}

/// Return the resolved folder or the folder-not-allowed error value.
pub fn require_allowed_folder(
    folder: &Path,
    folders: &[PathBuf],
) -> Result<PathBuf, WorkspaceFolderError> {
    let Ok(resolved) = resolve_path_links(folder) else {
        return Err(WorkspaceFolderError::NotAllowed);
    };
    if folder_in_resolved_set(&resolved, folders) {
        Ok(resolved)
    } else {
        Err(WorkspaceFolderError::NotAllowed)
    }
}

/// Return the resolved folder or refuse a workspace write outside project roots.
pub fn require_project_root_folder(
    folder: &Path,
    project_roots: &[PathBuf],
) -> Result<PathBuf, WorkspaceFolderError> {
    let Ok(resolved) = resolve_path_links(folder) else {
        return Err(WorkspaceFolderError::NotAllowed);
    };
    let roots = allowed_project_roots(project_roots);
    if roots.iter().any(|root| path_is_within(&resolved, root)) {
        Ok(resolved)
    } else {
        Err(WorkspaceFolderError::NotAllowed)
    }
}

/// The allowed workspace folders and project roots of one local session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AllowedWorkspaceFolders {
    folders: Vec<PathBuf>,
    project_roots: Vec<PathBuf>,
}

impl AllowedWorkspaceFolders {
    pub fn local_session(
        start_folder: &Path,
        project_roots: &[PathBuf],
    ) -> Result<Self, WorkspaceFolderError> {
        Ok(Self {
            folders: allowed_workspace_folders(start_folder, project_roots),
            project_roots: allowed_project_roots(project_roots),
        })
    }

    pub fn folders(&self) -> &[PathBuf] {
        &self.folders
    }

    pub fn project_roots(&self) -> &[PathBuf] {
        &self.project_roots
    }

    pub fn allows_folder(&self, folder: &Path) -> Result<bool, WorkspaceFolderError> {
        let Ok(resolved) = resolve_path_links(folder) else {
            return Ok(false);
        };
        Ok(folder_in_resolved_set(&resolved, &self.folders))
    }

    pub fn allows_workspace_write(&self, folder: &Path) -> Result<bool, WorkspaceFolderError> {
        let Ok(resolved) = resolve_path_links(folder) else {
            return Ok(false);
        };
        Ok(self
            .project_roots
            .iter()
            .any(|root| path_is_within(&resolved, root)))
    }

    pub fn require_folder(&self, folder: &Path) -> Result<PathBuf, WorkspaceFolderError> {
        require_allowed_folder(folder, &self.folders)
    }

    pub fn require_workspace_write(&self, folder: &Path) -> Result<PathBuf, WorkspaceFolderError> {
        let Ok(resolved) = resolve_path_links(folder) else {
            return Err(WorkspaceFolderError::NotAllowed);
        };
        if self
            .project_roots
            .iter()
            .any(|root| path_is_within(&resolved, root))
        {
            Ok(resolved)
        } else {
            Err(WorkspaceFolderError::NotAllowed)
        }
    }
}

/// Read the active project workspace roots from the project read model rows.
pub async fn load_project_roots(store: &StoreHandle) -> Result<Vec<PathBuf>, WorkspaceFolderError> {
    let rows = store
        .read_model_rows(PROJECT_RECORD_KIND)
        .await
        .map_err(WorkspaceFolderError::Store)?;
    let mut roots = Vec::with_capacity(rows.len());
    for row in rows {
        let record =
            read_project_record(&row.record_text).map_err(|_| WorkspaceFolderError::Decode)?;
        if record.deleted_at.is_none() {
            roots.push(PathBuf::from(record.workspace_root));
        }
    }
    Ok(roots)
}

/// Load the project roots and build the local desktop folder set.
pub async fn load_local_session_folders(
    store: &StoreHandle,
    start_folder: &Path,
) -> Result<AllowedWorkspaceFolders, WorkspaceFolderError> {
    let roots = load_project_roots(store).await?;
    let start = start_folder.to_path_buf();
    tokio::task::spawn_blocking(move || AllowedWorkspaceFolders::local_session(&start, &roots))
        .await
        .map_err(|_| WorkspaceFolderError::Blocking)?
}

fn absolute_path(path: &Path) -> Result<PathBuf, PathResolveError> {
    if path.is_absolute() {
        return Ok(path.to_path_buf());
    }
    let current = std::env::current_dir().map_err(|_| PathResolveError::Unreadable)?;
    Ok(current.join(path))
}

fn is_root_folder(path: &Path) -> bool {
    let mut only_prefix_and_root = true;
    for component in path.components() {
        match component {
            Component::CurDir | Component::Prefix(_) | Component::RootDir => {}
            Component::Normal(_) | Component::ParentDir => only_prefix_and_root = false,
        }
    }
    path.is_absolute() && (path.parent().is_none() || only_prefix_and_root)
}

fn push_unique(folders: &mut Vec<PathBuf>, folder: PathBuf) {
    if folders
        .iter()
        .any(|existing| path_is_same(existing, &folder))
    {
        return;
    }
    folders.push(folder);
}

fn path_is_same(left: &Path, right: &Path) -> bool {
    component_keys(left) == component_keys(right)
}

fn path_is_within(candidate: &Path, base: &Path) -> bool {
    let candidate_keys = component_keys(candidate);
    let base_keys = component_keys(base);
    candidate_keys.starts_with(&base_keys)
}

fn component_keys(path: &Path) -> Vec<String> {
    let mut keys = Vec::new();
    for component in path.components() {
        match component {
            Component::Prefix(prefix) => keys.push(format!(
                "p:{}",
                normalized_component(prefix.as_os_str().to_string_lossy().as_ref())
            )),
            Component::RootDir => keys.push("root".to_string()),
            Component::Normal(name) => keys.push(format!(
                "n:{}",
                normalized_component(name.to_string_lossy().as_ref())
            )),
            Component::ParentDir => keys.push("..".to_string()),
            Component::CurDir => {}
        }
    }
    keys
}

fn normalized_component(text: &str) -> String {
    if cfg!(windows) {
        text.replace('/', "\\").to_lowercase()
    } else {
        text.to_string()
    }
}
