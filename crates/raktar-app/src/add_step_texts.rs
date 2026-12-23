//! Texts and refusal words of the add project step of spec 07 B41 to B50.

pub const ADD_STEP_HEADING: &str = "Add a project";
pub const ADD_STEP_FIELD_LABEL: &str = "Project folder";
pub const ADD_STEP_FOLDER_LABEL: &str = "Choose folder";
pub const ADD_STEP_BACK_LABEL: &str = "Back";
pub const ADD_PROJECT_LABEL: &str = "Add project";
pub const ADD_PROJECT_CREATE_LABEL: &str = "Add project and create folder";
pub const ADD_PROJECT_BUSY_LABEL: &str = "Adding project";
pub const RELATIVE_PATH_NOTE: &str = "A relative path needs an open project.";
pub const SCOPE_NOTE: &str = "This connection cannot add projects.";
pub const NOT_CONNECTED_NOTE: &str = "The environment is not connected.";
pub const MISSING_FOLDER_NOTE: &str = "The app creates this folder.";
pub const NO_PROJECT_ADDED_LEAD: &str = "No project was added";
pub const GENERIC_REFUSAL: &str = "the project could not be added";

pub const APP_TAG_WINDOWS_PATH: &str = "app-windows-path";
pub const APP_TAG_TRAILING_SPACE: &str = "app-trailing-space";
pub const APP_TAG_NOT_CONNECTED: &str = "app-not-connected";
pub const APP_TAG_NO_SCOPE: &str = "app-no-scope";
pub const APP_TAG_DIALOG_FAILED: &str = "app-dialog-failed";
pub const APP_TAG_NOT_CONNECTED_YET: &str = "app-create-not-connected";
pub const APP_TAG_WORKER_FAILED: &str = "app-worker-failed";

pub const CREATE_TAG_CREATED: &str = "created";
pub const CREATE_TAG_TRANSPORT: &str = "transport";

pub fn refusal_words(
    tag: &str,
    reason: Option<&str>,
    _scope: Option<&str>,
    server_message: &str,
) -> String {
    if let Some(reason) = reason
        && let Some(words) = reason_words(reason)
    {
        return words.to_string();
    }
    if let Some(words) = tag_words(tag) {
        return words.to_string();
    }
    let message = server_message.trim();
    if message.is_empty() {
        GENERIC_REFUSAL.to_string()
    } else {
        message.to_string()
    }
}

pub fn no_project_notice_text(
    tag: &str,
    reason: Option<&str>,
    scope: Option<&str>,
    server_message: &str,
) -> String {
    format!(
        "{NO_PROJECT_ADDED_LEAD}: {}",
        refusal_words(tag, reason, scope, server_message)
    )
}

fn reason_words(reason: &str) -> Option<&'static str> {
    match reason {
        "project-workspace-root-taken" => Some("another active project uses this folder"),
        "project-exists" => Some("a project with this id already exists"),
        "project-folder-missing" => Some("the folder does not exist"),
        "project-folder-not-directory" => Some("the path is not a folder"),
        "project-folder-create-failed" => Some("the folder could not be created"),
        "project-folder-unreadable" => Some("the folder could not be resolved"),
        "project-wsl-share" => Some("WSL network shares are not supported"),
        "project-worktree-metadata" => Some("this folder holds only worktree metadata"),
        "invalid-request" => Some("the folder path or title is not valid"),
        "conflict" => Some("a project already uses this folder or id"),
        _ => None,
    }
}

fn tag_words(tag: &str) -> Option<&'static str> {
    match tag {
        APP_TAG_WINDOWS_PATH => Some("a Windows path is not valid for this environment"),
        APP_TAG_TRAILING_SPACE => Some("the folder name ends in white space"),
        APP_TAG_NOT_CONNECTED => Some("the environment is not connected"),
        APP_TAG_NO_SCOPE => Some(SCOPE_NOTE),
        APP_TAG_DIALOG_FAILED => Some("the folder dialog could not open"),
        APP_TAG_NOT_CONNECTED_YET => Some("project creation is not connected yet"),
        APP_TAG_WORKER_FAILED => Some("the app could not start its worker"),
        "invalid-request" => Some("the folder path or title is not valid"),
        "scope-denied" => Some(SCOPE_NOTE),
        "conflict" => Some("a project already uses this folder or id"),
        "unauthenticated" => Some("the session is not signed in"),
        "unavailable" => Some("the server is not available"),
        "internal-error" => Some("the server had an error"),
        "payload-too-large" => Some("the folder path is too long"),
        "version-unsupported" => Some("the app and the server versions do not fit"),
        CREATE_TAG_TRANSPORT => Some("the connection was lost"),
        _ => None,
    }
}
