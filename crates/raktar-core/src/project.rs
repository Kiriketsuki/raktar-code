//! Pure rules for projects and their workspace roots.

use crate::text::{id_within_limit, trim_white_space, utf16_length};
use crate::{CoreError, Decision, DecisionState, Reply};
use raktar_messages::{
    Event, FromValue, MessageError, ProjectRecord, ReadModelChange, ToValue, from_text, to_text,
};

/// Spec 07 B1 and B10: the event type that creates an active project.
pub const PROJECT_CREATED_EVENT: &str = "project.created";
/// Spec 03 B15 and spec 07 B11: the read model row kind for project records.
pub const PROJECT_RECORD_KIND: &str = "project";
/// Spec 07 B33 and A16: the project title limit after the trim.
pub const PROJECT_TITLE_MAX_CHARS: usize = 1_000;
/// Spec 07 B33 and A16: the workspace root limit after the trim, before home expansion.
pub const WORKSPACE_ROOT_MAX_CHARS: usize = 4_096;
const FIRST_PROJECT_STREAM_POSITION: u64 = 1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreateProject {
    pub command_id: String,
    pub event_id: String,
    pub stream: String,
    pub occurred_at: String,
    pub project_id: String,
    pub title: String,
    pub workspace_root: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProjectError {
    InvalidId,
    InvalidTitle { units: usize, limit: usize },
    InvalidWorkspaceRoot,
    ProjectExists,
    WorkspaceRootTaken,
    MalformedEventPayload,
    Message(MessageError),
}

/// Check a project title against spec 07 B33 after the trim.
pub fn project_title_within_limit(raw_title: &str) -> bool {
    let units = utf16_length(trim_white_space(raw_title));
    (1..=PROJECT_TITLE_MAX_CHARS).contains(&units)
}

/// Check a workspace root as the client sends it against spec 07 B33.
/// Spec 07 B33 counts the root before the home marker expands.
pub fn workspace_root_within_limit(raw_root: &str) -> bool {
    let units = utf16_length(trim_white_space(raw_root));
    (1..=WORKSPACE_ROOT_MAX_CHARS).contains(&units)
}

/// Compare two workspace roots under spec 07 B9.
/// On Windows the compare ignores letter case and accepts either separator.
pub fn workspace_roots_equal(left: &str, right: &str) -> bool {
    workspace_roots_equal_on(left, right, cfg!(windows))
}

fn workspace_roots_equal_on(left: &str, right: &str, windows: bool) -> bool {
    if windows {
        windows_compare_key(left) == windows_compare_key(right)
    } else {
        left == right
    }
}

fn windows_compare_key(root: &str) -> String {
    root.replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase()
}

pub(crate) fn decide_create_project(
    state: &DecisionState,
    command: &CreateProject,
) -> Result<Decision, CoreError> {
    validate_project_ids(command)?;
    let title = validated_title(&command.title)?;
    validate_workspace_root(&command.workspace_root)?;
    if state.project(&command.project_id).is_some() {
        return Err(CoreError::Project(ProjectError::ProjectExists));
    }
    if state
        .active_project_at_root(&command.workspace_root)
        .is_some()
    {
        return Err(CoreError::Project(ProjectError::WorkspaceRootTaken));
    }
    let record = project_record(command, title);
    let event = project_created_event(command, &record);
    let read_model_change = project_read_model_change(&record)?;
    Ok(Decision {
        events: vec![event],
        read_model_changes: vec![read_model_change],
        queued_actions: Vec::new(),
        cancelled_action_ids: Vec::new(),
        reply: Reply::ProjectCreated { project: record },
        dropped_rule_count: 0,
    })
}

pub(crate) fn apply_project_created(
    state: DecisionState,
    event: &Event,
) -> Result<DecisionState, CoreError> {
    let record = ProjectRecord::from_value(event.payload.clone())
        .map_err(|error| CoreError::Project(ProjectError::Message(MessageError::Value(error))))?;
    Ok(state.replace_project(record))
}

/// Read one stored project record row text. Spec 03 B15.
pub fn read_project_record(record_text: &str) -> Result<ProjectRecord, CoreError> {
    from_text(record_text).map_err(CoreError::Message)
}

fn validate_project_ids(command: &CreateProject) -> Result<(), CoreError> {
    if !id_within_limit(&command.command_id) || !id_within_limit(&command.project_id) {
        return Err(CoreError::Project(ProjectError::InvalidId));
    }
    Ok(())
}

fn validated_title(raw_title: &str) -> Result<String, CoreError> {
    let trimmed = trim_white_space(raw_title);
    let units = utf16_length(trimmed);
    if !(1..=PROJECT_TITLE_MAX_CHARS).contains(&units) {
        return Err(CoreError::Project(ProjectError::InvalidTitle {
            units,
            limit: PROJECT_TITLE_MAX_CHARS,
        }));
    }
    Ok(trimmed.to_string())
}

fn validate_workspace_root(workspace_root: &str) -> Result<(), CoreError> {
    if trim_white_space(workspace_root).is_empty() {
        return Err(CoreError::Project(ProjectError::InvalidWorkspaceRoot));
    }
    Ok(())
}

fn project_record(command: &CreateProject, title: String) -> ProjectRecord {
    ProjectRecord {
        project_id: command.project_id.clone(),
        title,
        workspace_root: command.workspace_root.clone(),
        created_at: command.occurred_at.clone(),
        updated_at: command.occurred_at.clone(),
        deleted_at: None,
    }
}

fn project_created_event(command: &CreateProject, record: &ProjectRecord) -> Event {
    Event {
        event_sequence: 0,
        event_id: command.event_id.clone(),
        command_id: Some(command.command_id.clone()),
        stream: command.stream.clone(),
        stream_position: FIRST_PROJECT_STREAM_POSITION,
        event_type: PROJECT_CREATED_EVENT.to_string(),
        occurred_at: command.occurred_at.clone(),
        run_id: None,
        turn_step_id: None,
        payload: record.to_value(),
    }
}

fn project_read_model_change(record: &ProjectRecord) -> Result<ReadModelChange, CoreError> {
    let record_text = to_text(record)
        .map_err(|error| CoreError::Project(ProjectError::Message(MessageError::Write(error))))?;
    Ok(ReadModelChange::Put {
        kind: PROJECT_RECORD_KIND.to_string(),
        key: record.project_id.clone(),
        record_text,
        thread_id: None,
        place: None,
    })
}

#[cfg(test)]
mod tests {
    use super::workspace_roots_equal_on;

    #[test]
    fn b9_windows_compare_ignores_case_and_accepts_either_separator() {
        assert!(workspace_roots_equal_on(
            r"C:\Work\App",
            r"c:/work/app",
            true
        ));
        assert!(workspace_roots_equal_on(
            r"C:\Work\App\\",
            r"c:\work\app",
            true
        ));
        assert!(!workspace_roots_equal_on(
            r"C:\Work\App",
            r"C:\Work\Other",
            true
        ));
    }

    #[test]
    fn b9_other_platforms_compare_exactly() {
        assert!(workspace_roots_equal_on("/work/app", "/work/app", false));
        assert!(!workspace_roots_equal_on("/Work/App", "/work/app", false));
        assert!(!workspace_roots_equal_on("/work/app", r"\work\app", false));
    }
}
