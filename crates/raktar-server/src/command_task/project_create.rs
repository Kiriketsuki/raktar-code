//! Server boundary for the project create command. Spec 07 B1 to B11 and E5 to E10.

use raktar_core::{
    Command as CoreCommand, CreateProject, DecisionState, ProjectError, id_within_limit,
    project_title_within_limit, trim_white_space, workspace_root_within_limit,
};

use super::super::project_folder::{
    ProjectFolderError, normalize_workspace_root, path_to_text, prepare_workspace_folder,
};
use super::types::{CommandRequest, Rejection};
use super::{CORE_REJECTION_TAG, DEFAULT_REJECTION_MESSAGE, PROJECT_STREAM_PREFIX};

const INVALID_REQUEST_TAG: &str = "invalid-request";
const INVALID_REQUEST_MESSAGE: &str = "project input is outside its limit";
const PROJECT_EXISTS_TAG: &str = "project-exists";
const PROJECT_EXISTS_MESSAGE: &str = "the project id already exists";
const WORKSPACE_ROOT_TAKEN_TAG: &str = "project-workspace-root-taken";
const WORKSPACE_ROOT_TAKEN_MESSAGE: &str = "another active project uses this workspace root";
const FOLDER_MISSING_TAG: &str = "project-folder-missing";
const FOLDER_MISSING_MESSAGE: &str = "the project folder does not exist";
const FOLDER_NOT_DIRECTORY_TAG: &str = "project-folder-not-directory";
const FOLDER_NOT_DIRECTORY_MESSAGE: &str = "the project path is not a directory";
const FOLDER_CREATE_FAILED_TAG: &str = "project-folder-create-failed";
const FOLDER_CREATE_FAILED_MESSAGE: &str = "the project folder could not be created";
const FOLDER_UNREADABLE_TAG: &str = "project-folder-unreadable";
const FOLDER_UNREADABLE_MESSAGE: &str = "the project folder could not be resolved";
const WSL_SHARE_TAG: &str = "project-wsl-share";
const WSL_SHARE_MESSAGE: &str =
    "WSL network shares are not supported. Open a WSL environment instead.";
const WORKTREE_METADATA_TAG: &str = "project-worktree-metadata";
const WORKTREE_METADATA_MESSAGE: &str =
    "this folder holds only worktree metadata. Add a worktree folder instead.";

pub(super) fn build_create_project_command(
    state: &DecisionState,
    request: &CommandRequest,
    title: &str,
    workspace_root: &str,
    create_folder: bool,
    event_id: String,
    occurred_at: String,
) -> Result<CoreCommand, Rejection> {
    validate_create_inputs(request, title, workspace_root)?;
    let normalized =
        normalize_workspace_root(trim_white_space(workspace_root)).map_err(folder_rejection)?;
    let root_text = path_to_text(&normalized).map_err(folder_rejection)?;
    if state.active_project_at_root(&root_text).is_some() {
        return Err(workspace_root_taken());
    }
    prepare_workspace_folder(&normalized, create_folder).map_err(folder_rejection)?;
    Ok(CoreCommand::CreateProject(CreateProject {
        command_id: request.command_id.clone(),
        event_id,
        stream: format!("{PROJECT_STREAM_PREFIX}{}", request.target),
        occurred_at,
        project_id: request.target.clone(),
        title: title.to_string(),
        workspace_root: root_text,
    }))
}

fn validate_create_inputs(
    request: &CommandRequest,
    title: &str,
    workspace_root: &str,
) -> Result<(), Rejection> {
    if !id_within_limit(&request.command_id) || !id_within_limit(&request.target) {
        return Err(invalid_request());
    }
    if !project_title_within_limit(title) {
        return Err(invalid_request());
    }
    if !workspace_root_within_limit(workspace_root) {
        return Err(invalid_request());
    }
    Ok(())
}

pub(super) fn rejection_for_project_error(error: &ProjectError) -> Rejection {
    match error {
        ProjectError::InvalidId
        | ProjectError::InvalidTitle { .. }
        | ProjectError::InvalidWorkspaceRoot => invalid_request(),
        ProjectError::ProjectExists => project_exists(),
        ProjectError::WorkspaceRootTaken => workspace_root_taken(),
        ProjectError::MalformedEventPayload | ProjectError::Message(_) => {
            Rejection::new(CORE_REJECTION_TAG, DEFAULT_REJECTION_MESSAGE)
        }
    }
}

pub(super) fn rejection_from_tag(tag: &str) -> Option<Rejection> {
    match tag {
        INVALID_REQUEST_TAG => Some(invalid_request()),
        PROJECT_EXISTS_TAG => Some(project_exists()),
        WORKSPACE_ROOT_TAKEN_TAG => Some(workspace_root_taken()),
        FOLDER_MISSING_TAG => Some(Rejection::new(FOLDER_MISSING_TAG, FOLDER_MISSING_MESSAGE)),
        FOLDER_NOT_DIRECTORY_TAG => Some(Rejection::new(
            FOLDER_NOT_DIRECTORY_TAG,
            FOLDER_NOT_DIRECTORY_MESSAGE,
        )),
        FOLDER_CREATE_FAILED_TAG => Some(Rejection::new(
            FOLDER_CREATE_FAILED_TAG,
            FOLDER_CREATE_FAILED_MESSAGE,
        )),
        FOLDER_UNREADABLE_TAG => Some(Rejection::new(
            FOLDER_UNREADABLE_TAG,
            FOLDER_UNREADABLE_MESSAGE,
        )),
        WSL_SHARE_TAG => Some(Rejection::new(WSL_SHARE_TAG, WSL_SHARE_MESSAGE)),
        WORKTREE_METADATA_TAG => Some(Rejection::new(
            WORKTREE_METADATA_TAG,
            WORKTREE_METADATA_MESSAGE,
        )),
        _ => None,
    }
}

fn invalid_request() -> Rejection {
    Rejection::new(INVALID_REQUEST_TAG, INVALID_REQUEST_MESSAGE)
}

fn project_exists() -> Rejection {
    Rejection::new(PROJECT_EXISTS_TAG, PROJECT_EXISTS_MESSAGE)
}

fn workspace_root_taken() -> Rejection {
    Rejection::new(WORKSPACE_ROOT_TAKEN_TAG, WORKSPACE_ROOT_TAKEN_MESSAGE)
}

fn folder_rejection(error: ProjectFolderError) -> Rejection {
    let (tag, message) = match error {
        ProjectFolderError::HomeUnavailable
        | ProjectFolderError::WorkingFolderUnavailable
        | ProjectFolderError::InvalidText
        | ProjectFolderError::Unreadable => (FOLDER_UNREADABLE_TAG, FOLDER_UNREADABLE_MESSAGE),
        ProjectFolderError::WslShare => (WSL_SHARE_TAG, WSL_SHARE_MESSAGE),
        ProjectFolderError::Missing => (FOLDER_MISSING_TAG, FOLDER_MISSING_MESSAGE),
        ProjectFolderError::NotDirectory => {
            (FOLDER_NOT_DIRECTORY_TAG, FOLDER_NOT_DIRECTORY_MESSAGE)
        }
        ProjectFolderError::CreateFailed => {
            (FOLDER_CREATE_FAILED_TAG, FOLDER_CREATE_FAILED_MESSAGE)
        }
        ProjectFolderError::WorktreeMetadata => (WORKTREE_METADATA_TAG, WORKTREE_METADATA_MESSAGE),
    };
    Rejection::new(tag, message)
}
