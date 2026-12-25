//! Pure view model of the add project step of spec 07 B2, B5, B8, B41 to B50 and E1 to E10.

use crate::add_step_texts::{
    ADD_PROJECT_BUSY_LABEL, ADD_PROJECT_CREATE_LABEL, ADD_PROJECT_LABEL, MISSING_FOLDER_NOTE,
    NOT_CONNECTED_NOTE, RELATIVE_PATH_NOTE, SCOPE_NOTE, create_error_words, local_refusal_words,
    no_project_notice_text,
};
use crate::catalog_data::CatalogData;
use crate::client_ids::{IdError, new_command_id, new_project_id};
use crate::notices::{Notice, NoticeKind};
use crate::project_path::{
    HOME_MARKER, PathPlatform, folder_part, is_path, is_relative_path, is_windows_style_path,
    last_name_ends_with_whitespace, normalize_for_compare, project_title_for_path, submit_folder,
    target_for_probe, trim_path,
};
use raktar_client::ClientError;

pub const ADD_STEP_ERROR_NOTICE_ID: &str = "add-step-error";

pub type ProjectCreateOutcome = Result<String, ClientError>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectWorkspace {
    pub project_id: String,
    pub workspace_root: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddStepEnvironment {
    pub platform: PathPlatform,
    pub home_folder: Option<String>,
    pub connected: bool,
    pub can_operate: bool,
    pub open_project_root: Option<String>,
    pub projects: Vec<ProjectWorkspace>,
}

impl AddStepEnvironment {
    pub fn new(platform: PathPlatform) -> Self {
        Self {
            platform,
            home_folder: None,
            connected: false,
            can_operate: true,
            open_project_root: None,
            projects: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectCreateRequest {
    pub command_id: String,
    pub project_id: String,
    pub title: String,
    pub folder: String,
    pub create_missing: bool,
}

pub trait ProjectCreateCall: Send + Sync + 'static {
    fn start_project_create(&self, request: ProjectCreateRequest);
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AddStepRefusal {
    WindowsPath,
    TrailingSpace,
    NotConnected,
    NoScope,
    DialogFailed,
    Id(IdError),
}

pub trait FolderProbe: Send + Sync + 'static {
    fn folder_exists(&self, path: &str) -> bool;
}

pub struct LocalFolderProbe;

impl FolderProbe for LocalFolderProbe {
    fn folder_exists(&self, path: &str) -> bool {
        std::path::Path::new(path).exists()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AddStepEvent {
    ExistingProject { project_id: String },
    Created { project_id: String },
    CreateProject(ProjectCreateRequest),
    Notice(Notice),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SubmitDecision {
    None,
    Start(ProjectCreateRequest),
    ExistingProject { project_id: String },
    Refused(AddStepRefusal),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExistingProjectAction {
    OpenThread { thread_id: String },
    OpenDraft { project_id: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PendingCreate {
    command_id: String,
    project_id: String,
    folder: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddStepModel {
    open: bool,
    path: String,
    env: AddStepEnvironment,
    missing_folder: bool,
    revision: u64,
    busy: bool,
    dialog_open: bool,
    pending: Option<PendingCreate>,
}

impl AddStepModel {
    pub fn new(env: AddStepEnvironment) -> Self {
        Self {
            open: false,
            path: HOME_MARKER.to_string(),
            env,
            missing_folder: false,
            revision: 0,
            busy: false,
            dialog_open: false,
            pending: None,
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn environment(&self) -> &AddStepEnvironment {
        &self.env
    }

    pub fn is_busy(&self) -> bool {
        self.busy
    }

    pub fn is_dialog_open(&self) -> bool {
        self.dialog_open
    }

    pub fn folder_dialog_enabled(&self) -> bool {
        self.open && !self.busy && !self.dialog_open
    }

    pub fn start_folder_dialog(mut self) -> (Self, bool) {
        if !self.folder_dialog_enabled() {
            return (self, false);
        }
        self.dialog_open = true;
        (self, true)
    }

    pub fn finish_folder_dialog(mut self) -> Self {
        self.dialog_open = false;
        self
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn open(mut self, env: AddStepEnvironment) -> Self {
        self.open = true;
        self.path = HOME_MARKER.to_string();
        self.env = env;
        self.missing_folder = false;
        self.revision = self.revision.wrapping_add(1);
        if !self.busy {
            self.pending = None;
        }
        self
    }

    pub fn close(mut self) -> Self {
        self.open = false;
        self.missing_folder = false;
        self.revision = self.revision.wrapping_add(1);
        if !self.busy {
            self.pending = None;
        }
        self
    }

    pub fn set_path(mut self, text: &str) -> Self {
        self.path = text.to_string();
        self.missing_folder = false;
        self.revision = self.revision.wrapping_add(1);
        self
    }

    pub fn set_environment(mut self, env: AddStepEnvironment) -> Self {
        let target_changed = self.env.platform != env.platform
            || self.env.home_folder != env.home_folder
            || self.env.open_project_root != env.open_project_root;
        self.env = env;
        if target_changed {
            self.missing_folder = false;
            self.revision = self.revision.wrapping_add(1);
        }
        self
    }

    pub fn is_path(&self) -> bool {
        is_path(&self.path, self.env.platform)
    }

    pub fn is_relative(&self) -> bool {
        is_relative_path(&self.path)
    }

    pub fn relative_without_project(&self) -> bool {
        self.is_relative() && self.env.open_project_root.is_none()
    }

    pub fn add_visible(&self) -> bool {
        self.open && self.is_path()
    }

    pub fn add_enabled(&self) -> bool {
        self.add_visible()
            && !self.busy
            && self.env.connected
            && self.env.can_operate
            && !self.relative_without_project()
    }

    pub fn missing_folder_note_visible(&self) -> bool {
        self.add_enabled() && self.missing_folder
    }

    pub fn add_label(&self) -> &'static str {
        if self.busy {
            ADD_PROJECT_BUSY_LABEL
        } else if self.missing_folder_note_visible() {
            ADD_PROJECT_CREATE_LABEL
        } else {
            ADD_PROJECT_LABEL
        }
    }

    pub fn disabled_reason(&self) -> Option<&'static str> {
        if !self.open || !self.is_path() {
            return None;
        }
        if self.busy {
            Some(ADD_PROJECT_BUSY_LABEL)
        } else if !self.env.can_operate {
            Some(SCOPE_NOTE)
        } else if self.relative_without_project() {
            Some(RELATIVE_PATH_NOTE)
        } else if !self.env.connected {
            Some(NOT_CONNECTED_NOTE)
        } else {
            None
        }
    }

    pub fn notes(&self) -> Vec<&'static str> {
        let mut notes = Vec::new();
        if self.relative_without_project() {
            notes.push(RELATIVE_PATH_NOTE);
        }
        if !self.env.can_operate && self.is_path() {
            notes.push(SCOPE_NOTE);
        }
        if self.missing_folder_note_visible() {
            notes.push(MISSING_FOLDER_NOTE);
        }
        notes
    }

    pub fn folder_dialog_start(&self) -> String {
        folder_part(&self.path, self.env.platform).to_string()
    }

    pub fn check_target(&self, revision: u64) -> Option<String> {
        if revision != self.revision || !self.open || self.busy || !self.is_path() {
            return None;
        }
        target_for_probe(
            &self.path,
            self.env.platform,
            self.env.home_folder.as_deref(),
            self.env.open_project_root.as_deref(),
        )
    }

    pub fn apply_check_result(mut self, revision: u64, missing: bool) -> Self {
        if revision == self.revision {
            self.missing_folder = missing;
        }
        self
    }

    pub fn submit_typed(
        self,
        source: impl FnMut() -> Result<String, IdError>,
    ) -> (Self, SubmitDecision) {
        if !self.add_enabled() {
            return (self, SubmitDecision::None);
        }
        if let Some(project_id) = self.matching_project() {
            let mut closed = self;
            closed.open = false;
            closed.missing_folder = false;
            closed.pending = None;
            return (closed, SubmitDecision::ExistingProject { project_id });
        }
        self.submit_start(source)
    }

    pub fn submit_folder_chosen(
        self,
        chosen: &str,
        source: impl FnMut() -> Result<String, IdError>,
    ) -> (Self, SubmitDecision) {
        if self.busy || trim_path(chosen).is_empty() {
            return (self, SubmitDecision::None);
        }
        let platform = self.env.platform;
        let mut next = self.clone().set_path(chosen);
        if platform != PathPlatform::Windows && is_windows_style_path(trim_path(chosen)) {
            return (next, refused(AddStepRefusal::WindowsPath));
        }
        if platform != PathPlatform::Windows && last_name_ends_with_whitespace(chosen, platform) {
            return (next, refused(AddStepRefusal::TrailingSpace));
        }
        if !next.is_path() {
            return (next, SubmitDecision::None);
        }
        if !next.env.connected {
            return (next, refused(AddStepRefusal::NotConnected));
        }
        if let Some(project_id) = next.matching_project() {
            next.open = false;
            next.missing_folder = false;
            next.pending = None;
            return (next, SubmitDecision::ExistingProject { project_id });
        }
        if !next.env.can_operate {
            return (next, refused(AddStepRefusal::NoScope));
        }
        next.submit_start(source)
    }

    pub fn apply_create_result(
        mut self,
        command_id: &str,
        result: ProjectCreateOutcome,
    ) -> (Self, Vec<AddStepEvent>) {
        let Some(pending) = self.pending.clone() else {
            return (self, Vec::new());
        };
        if !self.busy || pending.command_id != command_id {
            return (self, Vec::new());
        }
        self.busy = false;
        match result {
            Ok(project_id) => {
                self.pending = None;
                self.open = false;
                self.missing_folder = false;
                (self, vec![AddStepEvent::Created { project_id }])
            }
            Err(error) => {
                if error.refusal().is_some() {
                    self.pending = None;
                }
                let notice = create_error_notice(&error);
                (self, vec![AddStepEvent::Notice(notice)])
            }
        }
    }

    fn matching_project(&self) -> Option<String> {
        let target = normalize_for_compare(
            &self.path,
            self.env.platform,
            self.env.home_folder.as_deref(),
            self.env.open_project_root.as_deref(),
        )?;
        self.env.projects.iter().find_map(|project| {
            let root =
                normalize_for_compare(&project.workspace_root, self.env.platform, None, None)?;
            if root == target {
                Some(project.project_id.clone())
            } else {
                None
            }
        })
    }

    fn submit_start(
        mut self,
        mut source: impl FnMut() -> Result<String, IdError>,
    ) -> (Self, SubmitDecision) {
        let Some(folder) = submit_folder(
            &self.path,
            self.env.platform,
            self.env.open_project_root.as_deref(),
        ) else {
            return (self, SubmitDecision::None);
        };
        let pending = match self.pending.clone() {
            Some(pending) if pending.folder == folder => pending,
            _ => {
                let command_id = match new_command_id(&mut source) {
                    Ok(id) => id,
                    Err(error) => return (self, id_refused(error)),
                };
                let project_id = match new_project_id(&mut source) {
                    Ok(id) => id,
                    Err(error) => return (self, id_refused(error)),
                };
                PendingCreate {
                    command_id,
                    project_id,
                    folder: folder.clone(),
                }
            }
        };
        let request = ProjectCreateRequest {
            command_id: pending.command_id.clone(),
            project_id: pending.project_id.clone(),
            title: project_title_for_path(
                &self.path,
                self.env.platform,
                self.env.home_folder.as_deref(),
                self.env.open_project_root.as_deref(),
            ),
            folder,
            create_missing: true,
        };
        self.busy = true;
        self.pending = Some(pending);
        (self, SubmitDecision::Start(request))
    }
}

pub fn local_refusal_notice(refusal: &AddStepRefusal) -> Notice {
    let words = local_refusal_words(refusal);
    Notice::timed(
        ADD_STEP_ERROR_NOTICE_ID,
        NoticeKind::Error,
        no_project_notice_text(&words),
    )
    .with_reason(words)
}

pub fn create_error_notice(error: &ClientError) -> Notice {
    let words = create_error_words(error);
    Notice::timed(
        ADD_STEP_ERROR_NOTICE_ID,
        NoticeKind::Error,
        no_project_notice_text(&words),
    )
    .with_reason(words)
}

pub fn project_workspaces(catalog: &CatalogData) -> Vec<ProjectWorkspace> {
    catalog
        .projects
        .iter()
        .map(|project| ProjectWorkspace {
            project_id: project.project_id.clone(),
            workspace_root: project.workspace_root.clone(),
        })
        .collect()
}

pub fn existing_project_action(catalog: &CatalogData, project_id: &str) -> ExistingProjectAction {
    let newest = catalog
        .threads
        .iter()
        .filter(|thread| thread.project_id == project_id)
        .max_by(|left, right| {
            left.activity_time()
                .cmp(&right.activity_time())
                .then_with(|| left.thread_id.cmp(&right.thread_id))
        });
    match newest {
        Some(thread) if !thread.retired => ExistingProjectAction::OpenThread {
            thread_id: thread.thread_id.clone(),
        },
        _ => ExistingProjectAction::OpenDraft {
            project_id: project_id.to_string(),
        },
    }
}

fn refused(refusal: AddStepRefusal) -> SubmitDecision {
    SubmitDecision::Refused(refusal)
}

fn id_refused(error: IdError) -> SubmitDecision {
    SubmitDecision::Refused(AddStepRefusal::Id(error))
}

#[cfg(test)]
#[path = "add_step_model_tests.rs"]
mod tests;
