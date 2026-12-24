//! Texts and refusal words of the add project step of spec 07 B41 to B50.

use raktar_client::{ClientError, ClientErrorKind};
use raktar_wire::{ErrorReason, ErrorTag, Scope};

use crate::add_step_model::AddStepRefusal;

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

pub fn local_refusal_words(refusal: &AddStepRefusal) -> String {
    match refusal {
        AddStepRefusal::WindowsPath => {
            "a Windows path is not valid for this environment".to_string()
        }
        AddStepRefusal::TrailingSpace => "the folder name ends in white space".to_string(),
        AddStepRefusal::NotConnected => "the environment is not connected".to_string(),
        AddStepRefusal::NoScope => SCOPE_NOTE.to_string(),
        AddStepRefusal::DialogFailed => "the folder dialog could not open".to_string(),
        AddStepRefusal::Id(error) => error.message().to_string(),
    }
}

pub fn create_error_words(error: &ClientError) -> String {
    if let Some(refusal) = error.refusal() {
        if refusal.tag == ErrorTag::ScopeDenied
            && refusal.required_scope == Some(Scope::StateOperate)
        {
            return SCOPE_NOTE.to_string();
        }
        if let Some(reason) = refusal.reason.as_ref()
            && let Some(words) = refusal_reason_words(reason)
        {
            return words.to_string();
        }
        if let Some(words) = tag_words(refusal.tag) {
            return words.to_string();
        }
    } else if let Some(words) = kind_words(error.kind()) {
        return words.to_string();
    }
    let message = error.message().trim();
    if message.is_empty() {
        GENERIC_REFUSAL.to_string()
    } else {
        message.to_string()
    }
}

pub fn no_project_notice_text(words: &str) -> String {
    format!("{NO_PROJECT_ADDED_LEAD}: {words}")
}

fn refusal_reason_words(reason: &ErrorReason) -> Option<&'static str> {
    match reason {
        ErrorReason::ProjectWorkspaceRootTaken => Some("another active project uses this folder"),
        ErrorReason::ProjectExists => Some("a project with this id already exists"),
        ErrorReason::InvalidRequest => Some("the folder path or title is not valid"),
        ErrorReason::Conflict => Some("a project already uses this folder or id"),
        ErrorReason::Other(text) => match text.as_str() {
            "project-folder-missing" => Some("the folder does not exist"),
            "project-folder-not-directory" => Some("the path is not a folder"),
            "project-folder-create-failed" => Some("the folder could not be created"),
            "project-folder-unreadable" => Some("the folder could not be resolved"),
            "project-wsl-share" => Some("WSL network shares are not supported"),
            "project-worktree-metadata" => Some("this folder holds only worktree metadata"),
            _ => None,
        },
        ErrorReason::ThreadExists
        | ErrorReason::ProviderDisabled
        | ErrorReason::UnknownThread
        | ErrorReason::UnknownProject
        | ErrorReason::UnknownProvider
        | ErrorReason::UnknownRequest
        | ErrorReason::RequestEnded
        | ErrorReason::RequestUnavailable
        | ErrorReason::NotFound
        | ErrorReason::InvalidCursor
        | ErrorReason::InvalidLocalAgentSettings
        | ErrorReason::InvalidProviderId => None,
    }
}

fn tag_words(tag: ErrorTag) -> Option<&'static str> {
    match tag {
        ErrorTag::InvalidRequest => Some("the folder path or title is not valid"),
        ErrorTag::Conflict => Some("a project already uses this folder or id"),
        ErrorTag::Unauthenticated => Some("the session is not signed in"),
        ErrorTag::ScopeDenied => Some(SCOPE_NOTE),
        ErrorTag::Unavailable => Some("the server is not available"),
        ErrorTag::InternalError => Some("the server had an error"),
        ErrorTag::PayloadTooLarge => Some("the folder path is too long"),
        ErrorTag::VersionUnsupported => Some("the app and the server versions do not fit"),
        ErrorTag::NotFound => None,
    }
}

fn kind_words(kind: &ClientErrorKind) -> Option<&'static str> {
    match kind {
        ClientErrorKind::Transport => Some("the connection was lost"),
        ClientErrorKind::Runtime => Some("the connection client is not running"),
        ClientErrorKind::Protocol => Some("the server reply could not be read"),
        ClientErrorKind::Input => Some("the folder path or title is not valid"),
        ClientErrorKind::Server(_) => None,
    }
}
