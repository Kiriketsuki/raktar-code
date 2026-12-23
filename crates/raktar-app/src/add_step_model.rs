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
    Notice::timed(
        ADD_STEP_ERROR_NOTICE_ID,
        NoticeKind::Error,
        no_project_notice_text(&local_refusal_words(refusal)),
    )
}

pub fn create_error_notice(error: &ClientError) -> Notice {
    Notice::timed(
        ADD_STEP_ERROR_NOTICE_ID,
        NoticeKind::Error,
        no_project_notice_text(&create_error_words(error)),
    )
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
mod tests {
    use super::*;
    use crate::catalog_data::{ProjectRow, ThreadRow};
    use raktar_client::FailureReason;
    use raktar_wire::{
        ErrorPayload, ErrorReason, ErrorTag, PAYLOAD_FIELD_REASON, PAYLOAD_FIELD_REQUIRED_SCOPE,
        Scope,
    };
    use serde_json::{Map, Value};
    use std::sync::Arc;

    fn server_refusal(
        tag: ErrorTag,
        reason: Option<ErrorReason>,
        scope: Option<Scope>,
        message: &str,
    ) -> ClientError {
        let mut details = Map::new();
        if let Some(reason) = reason {
            details.insert(
                PAYLOAD_FIELD_REASON.to_string(),
                Value::String(reason.as_str().to_string()),
            );
        }
        if let Some(scope) = scope {
            details.insert(
                PAYLOAD_FIELD_REQUIRED_SCOPE.to_string(),
                Value::String(scope.as_str().to_string()),
            );
        }
        let payload = if details.is_empty() {
            ErrorPayload::new(tag, message)
        } else {
            ErrorPayload::new(tag, message).with_details(details)
        };
        ClientError::server(payload)
    }

    fn transport_error() -> ClientError {
        ClientError::transport(FailureReason::ConnectionBreak, "lost")
    }

    fn env(platform: PathPlatform) -> AddStepEnvironment {
        AddStepEnvironment {
            platform,
            home_folder: Some("/home/person".to_string()),
            connected: true,
            can_operate: true,
            open_project_root: None,
            projects: Vec::new(),
        }
    }

    fn source() -> impl FnMut() -> Result<String, IdError> {
        let mut next = 0_u8;
        move || {
            next = next.wrapping_add(1);
            Ok(format!("{next:032x}"))
        }
    }

    fn open_step(platform: PathPlatform) -> AddStepModel {
        AddStepModel::new(env(platform)).open(env(platform))
    }

    #[test]
    fn b41_b42_b43_e1_a19_path_starts_at_home_marker_and_empty_is_no_path() {
        let step = open_step(PathPlatform::Other);
        assert_eq!(step.path(), "~");
        assert!(step.add_visible());
        let empty = step.clone().set_path("   ");
        assert!(!empty.add_visible());
        assert_eq!(empty.submit_typed(source()).1, SubmitDecision::None);
    }

    #[test]
    fn b47_e3_relative_path_notes_and_disables_without_open_project() {
        let step = open_step(PathPlatform::Other).set_path("./child");
        assert!(step.add_visible() && !step.add_enabled());
        assert!(step.notes().contains(&RELATIVE_PATH_NOTE));
        let dotdot = open_step(PathPlatform::Other).set_path("..");
        assert!(!dotdot.add_visible());
        assert!(dotdot.notes().contains(&RELATIVE_PATH_NOTE));
        assert_eq!(dotdot.submit_typed(source()).1, SubmitDecision::None);
        let mut with_project = env(PathPlatform::Other);
        with_project.open_project_root = Some("/home/person/work".to_string());
        let ready = open_step(PathPlatform::Other)
            .set_environment(with_project)
            .set_path("./child");
        assert!(ready.add_enabled());
        let (busy, decision) = ready.submit_typed(source());
        assert!(busy.is_busy());
        let SubmitDecision::Start(request) = decision else {
            panic!("expected start");
        };
        assert_eq!(request.folder, "/home/person/work/child");
        assert_eq!(request.title, "child");
        assert!(request.create_missing);
    }

    #[test]
    fn b47_a19_disconnected_or_no_scope_disables_and_keeps_reason() {
        let mut disconnected = env(PathPlatform::Other);
        disconnected.connected = false;
        let step = open_step(PathPlatform::Other)
            .set_environment(disconnected)
            .set_path("/home/person/work");
        assert!(step.add_visible() && !step.add_enabled());
        assert_eq!(step.submit_typed(source()).1, SubmitDecision::None);
        let mut no_scope = env(PathPlatform::Other);
        no_scope.can_operate = false;
        let step = open_step(PathPlatform::Other)
            .set_environment(no_scope)
            .set_path("/home/person/work");
        assert!(!step.add_enabled());
        assert!(step.notes().contains(&SCOPE_NOTE));
        assert_eq!(
            step.submit_folder_chosen("/tmp/new", source()).1,
            refused(AddStepRefusal::NoScope)
        );
    }

    #[test]
    fn b46_e2_e4_e16_folder_choice_refusals_keep_step_open_and_path() {
        let other = open_step(PathPlatform::Other);
        let (step, decision) = other.submit_folder_chosen("C:\\work\\folder", source());
        assert_eq!(decision, refused(AddStepRefusal::WindowsPath));
        assert!(step.is_open() && step.path() == "C:\\work\\folder");
        let (step, decision) =
            open_step(PathPlatform::Other).submit_folder_chosen("/home/name ", source());
        assert_eq!(decision, refused(AddStepRefusal::TrailingSpace));
        assert!(step.is_open() && step.path() == "/home/name ");
        let mut disconnected = env(PathPlatform::Other);
        disconnected.connected = false;
        let (step, decision) = open_step(PathPlatform::Other)
            .set_environment(disconnected)
            .submit_folder_chosen("/home/person/new", source());
        assert_eq!(decision, refused(AddStepRefusal::NotConnected));
        assert!(step.is_open());
    }

    #[test]
    fn b43_b46_a18_busy_send_once_and_result_keeps_notice_after_close() {
        let step = open_step(PathPlatform::Other).set_path("/home/person/work");
        let (busy, first) = step.submit_typed(source());
        assert!(busy.is_busy());
        assert_eq!(busy.add_label(), ADD_PROJECT_BUSY_LABEL);
        assert_eq!(busy.clone().submit_typed(source()).1, SubmitDecision::None);
        let SubmitDecision::Start(request) = first else {
            panic!("expected start");
        };
        let closed = busy.close();
        assert!(!closed.is_open() && closed.is_busy());
        let refused_result = server_refusal(
            ErrorTag::Conflict,
            Some(ErrorReason::ProjectWorkspaceRootTaken),
            None,
            "",
        );
        let (done, events) = closed.apply_create_result(&request.command_id, Err(refused_result));
        assert!(!done.is_open() && !done.is_busy());
        let AddStepEvent::Notice(notice) = events.first().cloned().expect("notice") else {
            panic!("expected notice");
        };
        assert!(
            notice
                .text
                .contains("another active project uses this folder")
        );
        assert_eq!(request.command_id.len(), "command-".len() + 32);
    }

    #[test]
    fn a2_b46_command_id_repeats_on_same_folder_and_frees_after_refusal() {
        let step = open_step(PathPlatform::Other).set_path("/home/person/work");
        let (busy, SubmitDecision::Start(first)) = step.submit_typed(source()) else {
            panic!("expected start");
        };
        let (again, _) = busy.apply_create_result(&first.command_id, Err(transport_error()));
        let (busy_again, SubmitDecision::Start(second)) = again.submit_typed(source()) else {
            panic!("expected retry start");
        };
        assert_eq!(first.command_id, second.command_id);
        assert_eq!(first.project_id, second.project_id);
        let conflict = server_refusal(ErrorTag::Conflict, None, None, "taken");
        let (retryable, _) = busy_again.apply_create_result(&second.command_id, Err(conflict));
        let (_busy_second, SubmitDecision::Start(third)) = retryable.submit_typed(source()) else {
            panic!("expected new start");
        };
        assert_ne!(first.command_id, third.command_id);
    }

    #[test]
    fn a2_transport_retry_with_another_folder_makes_new_ids() {
        let step = open_step(PathPlatform::Other).set_path("/home/person/one");
        let (busy, SubmitDecision::Start(first)) = step.submit_typed(source()) else {
            panic!("expected start");
        };
        let (failed, _) = busy.apply_create_result(&first.command_id, Err(transport_error()));
        let (changed_busy, SubmitDecision::Start(second)) =
            failed.set_path("/home/person/two").submit_typed(source())
        else {
            panic!("expected start");
        };
        assert_ne!(first.command_id, second.command_id);
        assert_ne!(first.project_id, second.project_id);
        let (runtime_failed, _) = changed_busy.apply_create_result(
            &second.command_id,
            Err(ClientError::runtime("the client is gone")),
        );
        let (_again, SubmitDecision::Start(third)) = runtime_failed.submit_typed(source()) else {
            panic!("expected retry start");
        };
        assert_eq!(second.command_id, third.command_id);
        assert_eq!(second.project_id, third.project_id);
    }

    #[test]
    fn b43_b46_unknown_tag_shows_server_message_without_project_lead() {
        let unknown = server_refusal(ErrorTag::NotFound, None, None, "the server gave a reason");
        let notice = create_error_notice(&unknown);
        assert_eq!(
            notice.text,
            "No project was added: the server gave a reason"
        );
        let known = server_refusal(ErrorTag::InvalidRequest, None, None, "server text");
        let known = create_error_notice(&known);
        assert!(known.text.contains("the folder path or title is not valid"));
        let folder = server_refusal(
            ErrorTag::Conflict,
            Some(ErrorReason::Other(
                "project-folder-not-directory".to_string(),
            )),
            None,
            "",
        );
        assert!(
            create_error_notice(&folder)
                .text
                .contains("the path is not a folder")
        );
        let scope = server_refusal(ErrorTag::ScopeDenied, None, Some(Scope::StateOperate), "");
        assert!(create_error_notice(&scope).text.contains(SCOPE_NOTE));
        let transport = create_error_notice(&transport_error());
        assert!(transport.text.contains("the connection was lost"));
    }

    #[test]
    fn b2_a4_submit_titles_resolve_home_and_drive_root() {
        let (_, decision) = open_step(PathPlatform::Other)
            .set_path("~")
            .submit_typed(source());
        let SubmitDecision::Start(request) = decision else {
            panic!("expected home start");
        };
        assert_eq!(request.title, "person");
        let (_, decision) = open_step(PathPlatform::Windows)
            .set_path("C:\\")
            .submit_typed(source());
        let SubmitDecision::Start(request) = decision else {
            panic!("expected drive start");
        };
        assert_eq!(request.title, "C:\\");
    }

    #[test]
    fn b49_late_folder_check_answer_for_old_text_never_shows() {
        let step = open_step(PathPlatform::Other).set_path("/home/person/missing");
        let revision = step.revision();
        assert_eq!(
            step.check_target(revision),
            Some("/home/person/missing".to_string())
        );
        let changed = step.clone().set_path("/home/person/other");
        assert!(changed.revision() > revision);
        let stale = step.clone().apply_check_result(revision, true);
        assert!(!stale.missing_folder_note_visible());
        let current = step.apply_check_result(revision, true);
        assert!(current.missing_folder_note_visible());
        assert_eq!(current.add_label(), ADD_PROJECT_CREATE_LABEL);
        assert!(current.notes().contains(&MISSING_FOLDER_NOTE));
        let late = changed.apply_check_result(revision, true);
        assert!(!late.missing_folder_note_visible());
    }

    #[test]
    fn b8_b9_b45_existing_project_match_and_newest_thread_or_draft() {
        let mut with_projects = env(PathPlatform::Windows);
        with_projects.home_folder = Some("C:\\home\\person".to_string());
        with_projects.projects = vec![ProjectWorkspace {
            project_id: "p1".to_string(),
            workspace_root: "C:\\Work\\Harbor".to_string(),
        }];
        let step = AddStepModel::new(with_projects.clone())
            .open(with_projects)
            .set_path("c:/work/harbor/");
        let (closed, decision) = step.submit_typed(source());
        assert!(!closed.is_open());
        assert_eq!(
            decision,
            SubmitDecision::ExistingProject {
                project_id: "p1".to_string()
            }
        );
        let project = ProjectRow {
            project_id: "p1".to_string(),
            title: "Harbor".to_string(),
            workspace_root: "C:\\Work\\Harbor".to_string(),
            updated_at: None,
        };
        let thread = |id: &str, created: &str, retired: bool| ThreadRow {
            thread_id: id.to_string(),
            project_id: "p1".to_string(),
            title: id.to_string(),
            retired,
            created_at: created.parse().ok(),
            last_person_message_at: None,
        };
        let empty = CatalogData {
            phase: raktar_client::CatalogPhase::Live,
            projects: vec![project.clone()].into(),
            threads: Arc::new(Vec::new()),
        };
        assert_eq!(
            existing_project_action(&empty, "p1"),
            ExistingProjectAction::OpenDraft {
                project_id: "p1".to_string()
            }
        );
        let with_threads = CatalogData {
            phase: raktar_client::CatalogPhase::Live,
            projects: vec![project.clone()].into(),
            threads: vec![
                thread("t1", "2027-01-01T00:00:00Z", false),
                thread("t2", "2027-01-02T00:00:00Z", false),
            ]
            .into(),
        };
        assert_eq!(
            existing_project_action(&with_threads, "p1"),
            ExistingProjectAction::OpenThread {
                thread_id: "t2".to_string()
            }
        );
        let retired = CatalogData {
            phase: raktar_client::CatalogPhase::Live,
            projects: vec![project].into(),
            threads: vec![thread("t-retired", "2027-01-03T00:00:00Z", true)].into(),
        };
        assert_eq!(
            existing_project_action(&retired, "p1"),
            ExistingProjectAction::OpenDraft {
                project_id: "p1".to_string()
            }
        );
    }
}
