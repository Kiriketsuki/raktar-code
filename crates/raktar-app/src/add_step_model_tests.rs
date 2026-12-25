use super::*;
use crate::catalog_data::{ProjectRow, ThreadRow};
use raktar_client::FailureReason;
use raktar_wire::{
    ErrorPayload, ErrorReason, ErrorTag, PAYLOAD_FIELD_REASON, PAYLOAD_FIELD_REQUIRED_SCOPE, Scope,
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
    let mut ids = source();
    let (busy, SubmitDecision::Start(first)) = step.submit_typed(&mut ids) else {
        panic!("expected start");
    };
    let (again, _) = busy.apply_create_result(&first.command_id, Err(transport_error()));
    let (busy_again, SubmitDecision::Start(second)) = again.submit_typed(&mut ids) else {
        panic!("expected retry start");
    };
    assert_eq!(first.command_id, second.command_id);
    assert_eq!(first.project_id, second.project_id);
    let conflict = server_refusal(ErrorTag::Conflict, None, None, "taken");
    let (retryable, _) = busy_again.apply_create_result(&second.command_id, Err(conflict));
    let (_busy_second, SubmitDecision::Start(third)) = retryable.submit_typed(&mut ids) else {
        panic!("expected new start");
    };
    assert_ne!(first.command_id, third.command_id);
}

#[test]
fn a2_transport_retry_with_another_folder_makes_new_ids() {
    let step = open_step(PathPlatform::Other).set_path("/home/person/one");
    let mut ids = source();
    let (busy, SubmitDecision::Start(first)) = step.submit_typed(&mut ids) else {
        panic!("expected start");
    };
    let (failed, _) = busy.apply_create_result(&first.command_id, Err(transport_error()));
    let (changed_busy, SubmitDecision::Start(second)) =
        failed.set_path("/home/person/two").submit_typed(&mut ids)
    else {
        panic!("expected start");
    };
    assert_ne!(first.command_id, second.command_id);
    assert_ne!(first.project_id, second.project_id);
    let (runtime_failed, _) = changed_busy.apply_create_result(
        &second.command_id,
        Err(ClientError::runtime("the client is gone")),
    );
    let (_again, SubmitDecision::Start(third)) = runtime_failed.submit_typed(&mut ids) else {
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
    let current = step.apply_check_result(revision, true);
    assert!(current.missing_folder_note_visible());
    assert_eq!(current.add_label(), ADD_PROJECT_CREATE_LABEL);
    assert!(current.notes().contains(&MISSING_FOLDER_NOTE));
    let late = changed.apply_check_result(revision, true);
    assert!(!late.missing_folder_note_visible());
}

fn harbor_project() -> ProjectRow {
    ProjectRow {
        project_id: "p1".to_string(),
        title: "Harbor".to_string(),
        workspace_root: "C:\\Work\\Harbor".to_string(),
        updated_at: None,
    }
}

fn harbor_thread(id: &str, created: &str, retired: bool) -> ThreadRow {
    ThreadRow {
        thread_id: id.to_string(),
        project_id: "p1".to_string(),
        title: id.to_string(),
        retired,
        created_at: created.parse().ok(),
        last_person_message_at: None,
        ..Default::default()
    }
}

fn assert_existing_project_actions(project: &ProjectRow) {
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
            harbor_thread("t1", "2027-01-01T00:00:00Z", false),
            harbor_thread("t2", "2027-01-02T00:00:00Z", false),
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
        projects: vec![project.clone()].into(),
        threads: vec![harbor_thread("t-retired", "2027-01-03T00:00:00Z", true)].into(),
    };
    assert_eq!(
        existing_project_action(&retired, "p1"),
        ExistingProjectAction::OpenDraft {
            project_id: "p1".to_string()
        }
    );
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
    assert_existing_project_actions(&harbor_project());
}

#[test]
fn b44_folder_dialog_disables_while_open_and_blocks_second_start() {
    let step = open_step(PathPlatform::Other);
    assert!(!step.is_dialog_open());
    assert!(step.folder_dialog_enabled());

    let (opened, started) = step.start_folder_dialog();
    assert!(started);
    assert!(opened.is_dialog_open());
    assert!(!opened.folder_dialog_enabled());

    let (still_open, second_started) = opened.start_folder_dialog();
    assert!(!second_started);
    assert!(still_open.is_dialog_open());
    assert!(!still_open.folder_dialog_enabled());

    let closed = still_open.close();
    assert!(!closed.is_open());
    assert!(closed.is_dialog_open());
    assert!(!closed.folder_dialog_enabled());

    let reopened = closed.open(env(PathPlatform::Other));
    assert!(reopened.is_open());
    assert!(reopened.is_dialog_open());
    assert!(!reopened.folder_dialog_enabled());
    assert!(!reopened.clone().start_folder_dialog().1);

    let finished = reopened.finish_folder_dialog();
    assert!(!finished.is_dialog_open());
    assert!(finished.folder_dialog_enabled());
}

#[test]
fn b44_folder_dialog_stays_disabled_while_create_busy() {
    let step = open_step(PathPlatform::Other).set_path("/home/person/work");
    let (busy, SubmitDecision::Start(request)) = step.submit_typed(source()) else {
        panic!("expected start");
    };
    assert!(busy.is_busy());
    assert!(!busy.folder_dialog_enabled());
    assert!(!busy.clone().start_folder_dialog().1);

    let (done, _) = busy.apply_create_result(&request.command_id, Err(transport_error()));
    assert!(!done.is_busy());
    assert!(done.folder_dialog_enabled());
}
