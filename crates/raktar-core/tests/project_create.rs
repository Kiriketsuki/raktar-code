use raktar_core::{
    Command, CoreError, CreateProject, DecisionState, ID_MAX_LENGTH, PROJECT_CREATED_EVENT,
    PROJECT_RECORD_KIND, PROJECT_TITLE_MAX_CHARS, ProjectError, ProjectRecord, Reply,
    WORKSPACE_ROOT_MAX_CHARS, apply, decide, id_within_limit, read_project_record, rebuild,
    utf16_length, workspace_root_within_limit, workspace_roots_equal,
};
use raktar_messages::{FromValue, ReadModelChange, ToValue, to_text};

const TIME: &str = "2026-12-21T16:00:00Z";
const ROOT: &str = "/work/folder";

fn put_change(kind: &str, key: &str, record_text: String) -> ReadModelChange {
    ReadModelChange::Put {
        kind: kind.to_string(),
        key: key.to_string(),
        record_text,
        thread_id: None,
        place: None,
    }
}

fn create_project_command(
    command_id: &str,
    event_id: &str,
    project_id: &str,
    title: &str,
    workspace_root: &str,
) -> Command {
    Command::CreateProject(CreateProject {
        command_id: command_id.to_string(),
        event_id: event_id.to_string(),
        stream: format!("project:{project_id}"),
        occurred_at: TIME.to_string(),
        project_id: project_id.to_string(),
        title: title.to_string(),
        workspace_root: workspace_root.to_string(),
    })
}

fn expected_record(project_id: &str, title: &str, workspace_root: &str) -> ProjectRecord {
    ProjectRecord {
        project_id: project_id.to_string(),
        title: title.to_string(),
        workspace_root: workspace_root.to_string(),
        created_at: TIME.to_string(),
        updated_at: TIME.to_string(),
        deleted_at: None,
    }
}

#[test]
fn a1_project_create_returns_active_record_event_and_read_model() {
    let state = DecisionState::default();
    let command = create_project_command("cmd-1", "evt-1", "project-1", "  Work  ", ROOT);
    let decision = decide(&state, &command).expect("create project");
    let record = expected_record("project-1", "Work", ROOT);
    assert_eq!(
        decision.reply,
        Reply::ProjectCreated {
            project: record.clone(),
        }
    );
    assert_eq!(decision.dropped_rule_count, 0);
    assert_eq!(decision.events.len(), 1);
    let event = &decision.events[0];
    assert_eq!(event.event_sequence, 0);
    assert_eq!(event.event_id, "evt-1");
    assert_eq!(event.command_id.as_deref(), Some("cmd-1"));
    assert_eq!(event.stream, "project:project-1");
    assert_eq!(event.stream_position, 1);
    assert_eq!(event.event_type, PROJECT_CREATED_EVENT);
    assert_eq!(event.occurred_at, TIME);
    assert_eq!(event.run_id, None);
    assert_eq!(event.turn_step_id, None);
    assert_eq!(
        ProjectRecord::from_value(event.payload.clone()).expect("project payload"),
        record
    );
    let record_text = to_text(&record).expect("encode record");
    assert_eq!(
        decision.read_model_changes,
        vec![put_change(
            PROJECT_RECORD_KIND,
            "project-1",
            record_text.clone()
        )]
    );
    let next = apply(state, event).expect("apply project event");
    assert_eq!(next.project("project-1"), Some(&record));
    assert_eq!(next.projects(), std::slice::from_ref(&record));
    assert_eq!(next.environment_stream_position(), 0);
    assert_eq!(
        read_project_record(&record_text).expect("read project record"),
        record
    );
    assert!(matches!(
        read_project_record("not a project"),
        Err(CoreError::Message(_))
    ));
}

#[test]
fn b9_e8_duplicate_active_workspace_root_is_refused() {
    let state = DecisionState::default();
    let first = decide(
        &state,
        &create_project_command("cmd-1", "evt-1", "project-1", "One", ROOT),
    )
    .expect("first project");
    let state = apply(state, &first.events[0]).expect("apply first project");
    let error = decide(
        &state,
        &create_project_command("cmd-2", "evt-2", "project-2", "Two", ROOT),
    )
    .expect_err("duplicate root");
    assert_eq!(error, CoreError::Project(ProjectError::WorkspaceRootTaken));
    assert_eq!(state.projects().len(), 1);
}

#[test]
fn e17_a23_create_project_with_active_or_deleted_id_is_refused() {
    let state = DecisionState::default();
    let first = decide(
        &state,
        &create_project_command("cmd-1", "evt-1", "project-1", "One", "/work/one"),
    )
    .expect("first project");
    let state = apply(state, &first.events[0]).expect("apply first project");
    let error = decide(
        &state,
        &create_project_command("cmd-2", "evt-2", "project-1", "Two", "/work/two"),
    )
    .expect_err("duplicate active id");
    assert_eq!(error, CoreError::Project(ProjectError::ProjectExists));
    assert_eq!(state.projects().len(), 1);
    assert_eq!(
        state
            .project("project-1")
            .map(|project| project.title.as_str()),
        Some("One")
    );

    let deleted_record = ProjectRecord {
        deleted_at: Some("2026-12-21T17:00:00Z".to_string()),
        ..expected_record("project-1", "One", "/work/one")
    };
    let deleted_event = raktar_messages::Event {
        event_sequence: 0,
        event_id: "evt-deleted".to_string(),
        command_id: None,
        stream: "project:project-1".to_string(),
        stream_position: 2,
        event_type: PROJECT_CREATED_EVENT.to_string(),
        occurred_at: TIME.to_string(),
        run_id: None,
        turn_step_id: None,
        payload: deleted_record.to_value(),
    };
    let deleted = apply(state, &deleted_event).expect("apply deleted project");
    let error = decide(
        &deleted,
        &create_project_command("cmd-3", "evt-3", "project-1", "Three", "/work/three"),
    )
    .expect_err("duplicate deleted id");
    assert_eq!(error, CoreError::Project(ProjectError::ProjectExists));
    assert_eq!(deleted.projects().len(), 1);
    assert_eq!(
        deleted
            .project("project-1")
            .and_then(|project| project.deleted_at.as_deref()),
        Some("2026-12-21T17:00:00Z")
    );
}

#[test]
fn a6_workspace_root_compare_matches_current_platform() {
    assert!(workspace_roots_equal(ROOT, ROOT));
    assert!(!workspace_roots_equal(ROOT, "/work/other"));
    #[cfg(windows)]
    {
        assert!(workspace_roots_equal(r"C:\Work\App", r"c:/work/app"));
        assert!(workspace_roots_equal(r"C:\Work\App", r"c:\work\app\"));
        assert!(!workspace_roots_equal(r"C:\Work\App", r"c:\work\other"));
    }
}

#[test]
fn a16_project_title_root_and_id_limits_use_shared_text_rules() {
    assert_eq!(PROJECT_TITLE_MAX_CHARS, 1_000);
    assert_eq!(WORKSPACE_ROOT_MAX_CHARS, 4_096);
    let state = DecisionState::default();
    let title_at_limit = "a".repeat(PROJECT_TITLE_MAX_CHARS);
    let decision = decide(
        &state,
        &create_project_command("cmd-at", "evt-at", "project-at", &title_at_limit, ROOT),
    )
    .expect("title at limit");
    assert_eq!(
        decision.reply,
        Reply::ProjectCreated {
            project: expected_record("project-at", &title_at_limit, ROOT),
        }
    );
    let widened = "\u{1F600}".repeat(PROJECT_TITLE_MAX_CHARS / 2);
    assert_eq!(utf16_length(&widened), PROJECT_TITLE_MAX_CHARS);
    assert!(
        decide(
            &state,
            &create_project_command("cmd-wide", "evt-wide", "project-wide", &widened, ROOT),
        )
        .is_ok()
    );
    for (title, units) in [
        (
            "a".repeat(PROJECT_TITLE_MAX_CHARS + 1),
            PROJECT_TITLE_MAX_CHARS + 1,
        ),
        (
            "\u{1F600}".repeat(PROJECT_TITLE_MAX_CHARS / 2 + 1),
            PROJECT_TITLE_MAX_CHARS + 2,
        ),
        ("   ".to_string(), 0),
    ] {
        let error = decide(
            &state,
            &create_project_command("cmd-over", "evt-over", "project-over", &title, ROOT),
        )
        .expect_err("title outside limit");
        assert_eq!(
            error,
            CoreError::Project(ProjectError::InvalidTitle {
                units,
                limit: PROJECT_TITLE_MAX_CHARS,
            })
        );
    }
    let root_at_limit = format!("/{}", "a".repeat(WORKSPACE_ROOT_MAX_CHARS - 1));
    assert_eq!(utf16_length(&root_at_limit), WORKSPACE_ROOT_MAX_CHARS);
    assert!(workspace_root_within_limit(&root_at_limit));
    let root_over_limit = format!("{}a", root_at_limit);
    assert!(!workspace_root_within_limit(&root_over_limit));
    assert!(workspace_root_within_limit(&format!("  {root_at_limit}  ")));
    assert!(!workspace_root_within_limit("   "));
    let error = decide(
        &state,
        &create_project_command("cmd-root-empty", "evt-root-empty", "p-root", "Root", "   "),
    )
    .expect_err("empty root");
    assert_eq!(
        error,
        CoreError::Project(ProjectError::InvalidWorkspaceRoot)
    );
    let id_at_limit = "i".repeat(ID_MAX_LENGTH);
    assert!(id_within_limit(&id_at_limit));
    assert!(id_within_limit(&format!(" {id_at_limit} ")));
    assert!(!id_within_limit(&format!("{id_at_limit}i")));
    assert!(!id_within_limit("   "));
    let error = decide(
        &state,
        &create_project_command(&"c".repeat(ID_MAX_LENGTH + 1), "evt-id", "p-id", "Id", ROOT),
    )
    .expect_err("command id over limit");
    assert_eq!(error, CoreError::Project(ProjectError::InvalidId));
    let error = decide(
        &state,
        &create_project_command(
            "cmd-id",
            "evt-id",
            &"p".repeat(ID_MAX_LENGTH + 1),
            "Id",
            ROOT,
        ),
    )
    .expect_err("project id over limit");
    assert_eq!(error, CoreError::Project(ProjectError::InvalidId));
}

#[test]
fn rebuild_project_events_equals_incremental_state() {
    let mut incremental = DecisionState::default();
    let mut event_texts = Vec::new();
    for (command_id, event_id, project_id, title, root) in [
        ("cmd-1", "evt-1", "project-1", "One", "/work/one"),
        ("cmd-2", "evt-2", "project-2", "Two", "/work/two"),
        ("cmd-3", "evt-3", "project-3", "Three", "/work/three"),
    ] {
        let command = create_project_command(command_id, event_id, project_id, title, root);
        let decision = decide(&incremental, &command).expect("create project");
        incremental = apply(incremental, &decision.events[0]).expect("apply project event");
        event_texts.push(to_text(&decision.events[0]).expect("encode project event"));
    }
    let rebuilt = rebuild(&event_texts).expect("rebuild state");
    assert_eq!(rebuilt, incremental);
    assert_eq!(rebuilt.projects().len(), 3);
    assert_eq!(
        rebuilt.project("project-2"),
        Some(&expected_record("project-2", "Two", "/work/two"))
    );
    assert_eq!(rebuilt.environment_stream_position(), 0);
}
