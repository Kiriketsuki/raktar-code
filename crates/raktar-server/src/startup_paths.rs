//! Startup report record and startup project and thread rules.
//! Spec 07 B17, B18, B28 and Data.

use std::path::Path;

use raktar_core::{
    DEFAULT_MODEL_ID, LOCAL_PROVIDER_ID, PERMISSION_MODE_UNRESTRICTED, StartupReportRecord,
    WORK_STYLE_NORMAL,
};

use crate::command_task::{
    CommandError, CommandHandle, CommandOutcome, CreateThreadInput, ThreadCreateOutcome,
};
use crate::logging::COMPONENT;

pub const STARTUP_THREAD_TITLE: &str = "New thread";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartupPathsError {
    InvalidStartFolder,
    Command(CommandError),
}

impl StartupPathsError {
    pub fn tag(&self) -> &'static str {
        match self {
            Self::InvalidStartFolder => "start-folder-invalid",
            Self::Command(error) => error.tag(),
        }
    }

    pub fn message(&self) -> &str {
        match self {
            Self::InvalidStartFolder => "the server start folder is not valid text",
            Self::Command(error) => error.message(),
        }
    }
}

impl From<CommandError> for StartupPathsError {
    fn from(error: CommandError) -> Self {
        Self::Command(error)
    }
}

/// Record the startup report and make the startup paths when allowed.
pub async fn record_startup_paths(
    commands: &CommandHandle,
    start_folder: &Path,
    command_line: bool,
) -> Result<StartupReportRecord, StartupPathsError> {
    let start_text = start_folder
        .to_str()
        .ok_or(StartupPathsError::InvalidStartFolder)?
        .to_string();
    let folder_name = start_folder_name(start_folder, &start_text);
    let mut report = StartupReportRecord {
        start_folder: start_text.clone(),
        start_folder_name: folder_name,
        startup_project: None,
        startup_project_created: None,
        startup_thread: None,
        startup_thread_created: None,
    };
    if command_line {
        fill_startup_paths(commands, &start_text, &mut report).await?;
    }
    commands
        .record_startup_report(report)
        .await
        .map_err(StartupPathsError::Command)
}

fn start_folder_name(start_folder: &Path, start_text: &str) -> String {
    start_folder
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| start_text.to_string())
}

async fn fill_startup_paths(
    commands: &CommandHandle,
    start_text: &str,
    report: &mut StartupReportRecord,
) -> Result<(), StartupPathsError> {
    let state = commands.decision_state().await?;
    if let Some(existing) = state.active_project_at_root(start_text) {
        report.startup_project = Some(existing.project_id.clone());
        report.startup_project_created = Some(false);
        return Ok(());
    }
    let Some(project_id) =
        create_startup_project(commands, start_text, &report.start_folder_name).await?
    else {
        return Ok(());
    };
    report.startup_project = Some(project_id.clone());
    report.startup_project_created = Some(true);
    if let Some(thread_id) = create_startup_thread(commands, &project_id).await? {
        report.startup_thread = Some(thread_id);
        report.startup_thread_created = Some(true);
    }
    Ok(())
}

async fn create_startup_project(
    commands: &CommandHandle,
    start_text: &str,
    title: &str,
) -> Result<Option<String>, StartupPathsError> {
    let project_id = new_id();
    let command_id = new_id();
    let reply = commands
        .create_project(&command_id, &project_id, title, start_text, false)
        .await?;
    match reply.outcome {
        CommandOutcome::Accepted { .. } => Ok(Some(project_id)),
        CommandOutcome::Rejected { rejection, .. } => {
            log_skipped("project", rejection.tag.as_str());
            Ok(None)
        }
    }
}

async fn create_startup_thread(
    commands: &CommandHandle,
    project_id: &str,
) -> Result<Option<String>, StartupPathsError> {
    let thread_id = new_id();
    let command_id = new_id();
    let input = CreateThreadInput {
        command_id: &command_id,
        thread_id: Some(thread_id.as_str()),
        project_id,
        title: STARTUP_THREAD_TITLE,
        provider: LOCAL_PROVIDER_ID,
        model: DEFAULT_MODEL_ID,
        permission_mode: PERMISSION_MODE_UNRESTRICTED,
        work_style: WORK_STYLE_NORMAL,
    };
    let reply = commands.create_thread(input).await?;
    match reply.outcome {
        ThreadCreateOutcome::Accepted { thread_id, .. } => Ok(Some(thread_id)),
        ThreadCreateOutcome::Rejected { rejection, .. } => {
            log_skipped("thread", rejection.tag.as_str());
            Ok(None)
        }
    }
}

fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

fn log_skipped(kind: &'static str, rejection_tag: &str) {
    tracing::warn!(
        component = COMPONENT,
        event = "startup_path_skipped",
        startup_kind = kind,
        error_tag = rejection_tag,
        message = "the startup path was not created"
    );
}
