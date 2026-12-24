//! Texts and refusal words of the add project step of spec 07 B41 to B50.

use raktar_client::ClientError;

use crate::add_step_model::AddStepRefusal;
use crate::refusal_words::{RefusalArea, error_words};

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
    if let Some(words) = error_words(error, RefusalArea::Project) {
        return words;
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
