use raktar_core::{
    Command, CoreError, CreateProject, CreateThread, DecisionState, DeleteThread,
    LOCAL_PROVIDER_ID, PERMISSION_MODE_ACCEPT_EDITS, PERMISSION_MODE_ASK_FIRST,
    PERMISSION_MODE_ROUTINE_ACTIONS, PERMISSION_MODE_UNRESTRICTED, PERMISSION_MODES,
    PROJECT_CREATED_EVENT, ProviderCheckResult, RecordProviderCheck, RenameThread, Reply,
    RetireThread, THREAD_CREATED_EVENT, THREAD_DELETED_EVENT, THREAD_EVENT_TYPES,
    THREAD_MODEL_MAX_CHARS, THREAD_RECORD_KIND, THREAD_RENAMED_EVENT, THREAD_RETIRED_EVENT,
    THREAD_STATUS_IDLE, THREAD_STREAM_PREFIX, THREAD_TITLE_MAX_CHARS, ThreadError, ThreadRecord,
    WORK_STYLE_NORMAL, WORK_STYLE_PLAN_ONLY, WORK_STYLES, apply, decide, read_thread_record,
    rebuild, record_provider_check, thread_stream,
};
use raktar_messages::{Event, FromValue, ProjectRecord, ToValue, to_text};

const TIME: &str = "2026-12-21T16:00:00Z";
const TIME_2: &str = "2026-12-21T17:00:00Z";
const TIME_3: &str = "2026-12-21T18:00:00Z";
const PROVIDER: &str = LOCAL_PROVIDER_ID;
const MODEL: &str = "default";
const PROJECT_ID: &str = "project-1";
const THREAD_ID: &str = "thread-1";
const MANY_THREADS: usize = 64;

fn project_record(project_id: &str, deleted_at: Option<&str>) -> ProjectRecord {
    ProjectRecord {
        project_id: project_id.to_string(),
        title: "Project".to_string(),
        workspace_root: "/work/project".to_string(),
        created_at: TIME.to_string(),
        updated_at: TIME.to_string(),
        deleted_at: deleted_at.map(str::to_string),
    }
}

fn base_state() -> DecisionState {
    let state = DecisionState::default();
    let command = Command::CreateProject(CreateProject {
        command_id: "cmd-project".to_string(),
        event_id: "evt-project".to_string(),
        stream: format!("project:{PROJECT_ID}"),
        occurred_at: TIME.to_string(),
        project_id: PROJECT_ID.to_string(),
        title: "Project".to_string(),
        workspace_root: "/work/project".to_string(),
    });
    let decision = decide(&state, &command).expect("create project");
    apply(state, &decision.events[0]).expect("apply project")
}

fn state_with_provider(result: ProviderCheckResult) -> DecisionState {
    let state = base_state();
    let input = RecordProviderCheck {
        command_id: "cmd-provider".to_string(),
        event_id: "evt-provider".to_string(),
        stream: "environment:env-1".to_string(),
        occurred_at: TIME.to_string(),
        provider_id: PROVIDER.to_string(),
        checked_at: TIME.to_string(),
        result,
    };
    let decision = record_provider_check(&state, &input).expect("record provider check");
    apply(state, &decision.event).expect("apply provider record")
}

fn ready_state() -> DecisionState {
    state_with_provider(ProviderCheckResult::CheckSuccess {
        agent_version: None,
        models: None,
    })
}

fn create_thread_command(
    command_id: &str,
    event_id: &str,
    thread_id: &str,
    project_id: &str,
    title: &str,
) -> Command {
    Command::CreateThread(CreateThread {
        command_id: command_id.to_string(),
        event_id: event_id.to_string(),
        occurred_at: TIME.to_string(),
        thread_id: thread_id.to_string(),
        project_id: project_id.to_string(),
        title: title.to_string(),
        provider: PROVIDER.to_string(),
        model: MODEL.to_string(),
        permission_mode: PERMISSION_MODE_UNRESTRICTED.to_string(),
        work_style: WORK_STYLE_NORMAL.to_string(),
    })
}

fn create_thread_fields(command_id: &str, title: &str) -> CreateThread {
    match create_thread_command(command_id, "evt", THREAD_ID, PROJECT_ID, title) {
        Command::CreateThread(fields) => fields,
        _ => unreachable!(),
    }
}

fn rename_thread_command(command_id: &str, event_id: &str, title: &str) -> Command {
    Command::RenameThread(RenameThread {
        command_id: command_id.to_string(),
        event_id: event_id.to_string(),
        occurred_at: TIME_2.to_string(),
        thread_id: THREAD_ID.to_string(),
        title: title.to_string(),
    })
}

fn retire_thread_command(command_id: &str, event_id: &str, occurred_at: &str) -> Command {
    Command::RetireThread(RetireThread {
        command_id: command_id.to_string(),
        event_id: event_id.to_string(),
        occurred_at: occurred_at.to_string(),
        thread_id: THREAD_ID.to_string(),
    })
}

fn delete_thread_command(command_id: &str, event_id: &str, thread_id: &str) -> Command {
    Command::DeleteThread(DeleteThread {
        command_id: command_id.to_string(),
        event_id: event_id.to_string(),
        occurred_at: TIME_2.to_string(),
        thread_id: thread_id.to_string(),
    })
}

fn expected_record(title: &str) -> ThreadRecord {
    ThreadRecord {
        thread_id: THREAD_ID.to_string(),
        project_id: PROJECT_ID.to_string(),
        title: title.to_string(),
        status: THREAD_STATUS_IDLE.to_string(),
        provider: PROVIDER.to_string(),
        model: MODEL.to_string(),
        permission_mode: PERMISSION_MODE_UNRESTRICTED.to_string(),
        work_style: WORK_STYLE_NORMAL.to_string(),
        retired: false,
        retired_at: None,
        created_at: TIME.to_string(),
        updated_at: TIME.to_string(),
        deleted_at: None,
    }
}

fn created_state(command_id: &str) -> (DecisionState, ThreadRecord) {
    let state = ready_state();
    let command = create_thread_command(command_id, "evt-create", THREAD_ID, PROJECT_ID, "First");
    let decision = decide(&state, &command).expect("create thread");
    let record = match &decision.reply {
        Reply::ThreadCreated { thread } => thread.clone(),
        other => panic!("expected thread reply, got {other:?}"),
    };
    let next = apply(state, &decision.events[0]).expect("apply thread");
    (next, record)
}

fn apply_decision(
    state: DecisionState,
    command: &Command,
    event_texts: &mut Vec<String>,
) -> DecisionState {
    let decision = decide(&state, command).expect("decide");
    let mut next = state;
    for event in &decision.events {
        next = apply(next, event).expect("apply");
        event_texts.push(to_text(event).expect("encode event"));
    }
    next
}

fn rebuild_base_state() -> (DecisionState, Vec<String>) {
    let mut state = DecisionState::default();
    let mut event_texts = Vec::new();
    let project = Command::CreateProject(CreateProject {
        command_id: "cmd-project".to_string(),
        event_id: "evt-project".to_string(),
        stream: format!("project:{PROJECT_ID}"),
        occurred_at: TIME.to_string(),
        project_id: PROJECT_ID.to_string(),
        title: "Project".to_string(),
        workspace_root: "/work/project".to_string(),
    });
    state = apply_decision(state, &project, &mut event_texts);
    let provider_input = RecordProviderCheck {
        command_id: "cmd-provider".to_string(),
        event_id: "evt-provider".to_string(),
        stream: "environment:env-1".to_string(),
        occurred_at: TIME.to_string(),
        provider_id: PROVIDER.to_string(),
        checked_at: TIME.to_string(),
        result: ProviderCheckResult::CheckSuccess {
            agent_version: None,
            models: None,
        },
    };
    let provider = record_provider_check(&state, &provider_input).expect("provider check");
    state = apply(state, &provider.event).expect("apply provider");
    event_texts.push(to_text(&provider.event).expect("encode provider event"));
    (state, event_texts)
}

#[test]
fn thread_event_types_and_stream_helpers_match_the_interface() {
    assert_eq!(THREAD_STREAM_PREFIX, "thread:");
    assert_eq!(thread_stream("abc"), "thread:abc");
    assert_eq!(THREAD_CREATED_EVENT, "thread.created");
    assert_eq!(THREAD_RENAMED_EVENT, "thread.renamed");
    assert_eq!(THREAD_RETIRED_EVENT, "thread.retired");
    assert_eq!(THREAD_DELETED_EVENT, "thread.deleted");
    assert!(THREAD_EVENT_TYPES.contains(&THREAD_CREATED_EVENT));
    assert!(THREAD_EVENT_TYPES.contains(&THREAD_RENAMED_EVENT));
    assert!(THREAD_EVENT_TYPES.contains(&THREAD_RETIRED_EVENT));
    assert!(THREAD_EVENT_TYPES.contains(&THREAD_DELETED_EVENT));
    assert_eq!(THREAD_TITLE_MAX_CHARS, 1_000);
    assert_eq!(THREAD_MODEL_MAX_CHARS, 128);
    assert_eq!(PERMISSION_MODES.len(), 4);
    assert!(PERMISSION_MODES.contains(&PERMISSION_MODE_ASK_FIRST));
    assert!(PERMISSION_MODES.contains(&PERMISSION_MODE_ACCEPT_EDITS));
    assert!(PERMISSION_MODES.contains(&PERMISSION_MODE_ROUTINE_ACTIONS));
    assert!(PERMISSION_MODES.contains(&PERMISSION_MODE_UNRESTRICTED));
    assert_eq!(WORK_STYLES, [WORK_STYLE_PLAN_ONLY, WORK_STYLE_NORMAL]);
}

#[test]
fn a1_create_thread_returns_idle_record_event_and_read_model() {
    let state = ready_state();
    let command =
        create_thread_command("cmd-1", "evt-1", THREAD_ID, PROJECT_ID, "  First thread  ");
    let decision = decide(&state, &command).expect("create thread");
    let record = expected_record("First thread");
    assert_eq!(
        decision.reply,
        Reply::ThreadCreated {
            thread: record.clone(),
        }
    );
    assert_eq!(decision.dropped_rule_count, 0);
    assert_eq!(decision.events.len(), 1);
    let event = &decision.events[0];
    assert_eq!(event.stream, "thread:thread-1");
    assert_eq!(event.stream_position, 1);
    assert_eq!(event.event_type, THREAD_CREATED_EVENT);
    assert_eq!(event.event_id, "evt-1");
    assert_eq!(event.command_id.as_deref(), Some("cmd-1"));
    assert_eq!(event.occurred_at, TIME);
    assert_eq!(event.run_id, None);
    assert_eq!(event.turn_step_id, None);
    assert_eq!(
        ThreadRecord::from_value(event.payload.clone()).expect("thread payload"),
        record
    );
    let record_text = to_text(&record).expect("encode record");
    assert_eq!(
        decision.read_model_changes,
        vec![raktar_messages::ReadModelChange::Put {
            kind: THREAD_RECORD_KIND.to_string(),
            key: THREAD_ID.to_string(),
            record_text: record_text.clone(),
        }]
    );
    let next = apply(state, event).expect("apply thread event");
    assert_eq!(next.thread(THREAD_ID), Some(&record));
    assert_eq!(next.threads().collect::<Vec<_>>(), vec![&record]);
    assert_eq!(
        read_thread_record(&record_text).expect("read record"),
        record
    );
    assert!(matches!(
        read_thread_record("not a thread"),
        Err(CoreError::Message(_))
    ));
}

#[test]
fn a1_e1_create_thread_rejects_unknown_and_deleted_project() {
    let state = ready_state();
    let error = decide(
        &state,
        &create_thread_command("cmd-1", "evt-1", THREAD_ID, "missing", "Title"),
    )
    .expect_err("unknown project");
    assert_eq!(error, CoreError::Thread(ThreadError::ProjectNotFound));
    let mut deleted = state;
    let record = project_record(PROJECT_ID, Some(TIME));
    let event = Event {
        event_sequence: 0,
        event_id: "evt-deleted-project".to_string(),
        command_id: None,
        stream: format!("project:{PROJECT_ID}"),
        stream_position: 2,
        event_type: PROJECT_CREATED_EVENT.to_string(),
        occurred_at: TIME.to_string(),
        run_id: None,
        turn_step_id: None,
        payload: record.to_value(),
    };
    deleted = apply(deleted, &event).expect("apply deleted project");
    let error = decide(
        &deleted,
        &create_thread_command("cmd-2", "evt-2", THREAD_ID, PROJECT_ID, "Title"),
    )
    .expect_err("deleted project");
    assert_eq!(error, CoreError::Thread(ThreadError::ProjectNotFound));
}

#[test]
fn a1_e2_create_thread_rejects_existing_thread_id() {
    let (state, _) = created_state("cmd-1");
    let error = decide(
        &state,
        &create_thread_command("cmd-2", "evt-2", THREAD_ID, PROJECT_ID, "Other"),
    )
    .expect_err("duplicate id");
    assert_eq!(error, CoreError::Thread(ThreadError::ThreadExists));
    assert_eq!(state.threads().count(), 1);
}

#[test]
fn a1_e3_create_thread_rejects_unknown_and_disabled_provider() {
    let state = base_state();
    let mut command = create_thread_command("cmd-1", "evt-1", THREAD_ID, PROJECT_ID, "Title");
    if let Command::CreateThread(fields) = &mut command {
        fields.provider = "unknown-provider".to_string();
    }
    let error = decide(&state, &command).expect_err("unknown provider");
    assert_eq!(error, CoreError::Thread(ThreadError::ProviderUnknown));
    let disabled = state_with_provider(ProviderCheckResult::Disabled);
    let error = decide(
        &disabled,
        &create_thread_command("cmd-2", "evt-2", THREAD_ID, PROJECT_ID, "Title"),
    )
    .expect_err("disabled provider");
    assert_eq!(error, CoreError::Thread(ThreadError::ProviderDisabled));
}

#[test]
fn a1_e4_create_thread_rejects_blank_title() {
    let state = ready_state();
    for (command_id, title) in [("cmd-1", ""), ("cmd-2", "   "), ("cmd-3", "\t\n")] {
        let error = decide(
            &state,
            &create_thread_command(command_id, "evt", THREAD_ID, PROJECT_ID, title),
        )
        .expect_err("blank title");
        assert_eq!(
            error,
            CoreError::Thread(ThreadError::InvalidTitle {
                units: 0,
                limit: THREAD_TITLE_MAX_CHARS,
            })
        );
    }
    assert_eq!(state.threads().count(), 0);
}

#[test]
fn create_thread_rejects_bad_provider_id_model_and_modes() {
    let state = ready_state();
    let base = match create_thread_command("cmd-1", "evt-1", THREAD_ID, PROJECT_ID, "Title") {
        Command::CreateThread(fields) => fields,
        _ => unreachable!(),
    };
    let mut fields = base.clone();
    fields.provider = "1bad".to_string();
    assert_eq!(
        decide(&state, &Command::CreateThread(fields)).expect_err("bad provider"),
        CoreError::Thread(ThreadError::InvalidProvider)
    );
    let mut fields = base.clone();
    fields.provider = "a".repeat(65);
    assert_eq!(
        decide(&state, &Command::CreateThread(fields)).expect_err("long provider"),
        CoreError::Thread(ThreadError::InvalidProvider)
    );
    let mut fields = base.clone();
    fields.model = "  ".to_string();
    assert_eq!(
        decide(&state, &Command::CreateThread(fields)).expect_err("blank model"),
        CoreError::Thread(ThreadError::InvalidModel {
            units: 0,
            limit: THREAD_MODEL_MAX_CHARS,
        })
    );
    let mut fields = base.clone();
    fields.permission_mode = "unknown".to_string();
    assert_eq!(
        decide(&state, &Command::CreateThread(fields)).expect_err("bad mode"),
        CoreError::Thread(ThreadError::InvalidPermissionMode)
    );
    let mut fields = base.clone();
    fields.work_style = "unknown".to_string();
    assert_eq!(
        decide(&state, &Command::CreateThread(fields)).expect_err("bad style"),
        CoreError::Thread(ThreadError::InvalidWorkStyle)
    );
    let mut fields = base;
    fields.permission_mode = PERMISSION_MODE_ASK_FIRST.to_string();
    fields.work_style = WORK_STYLE_PLAN_ONLY.to_string();
    assert!(decide(&state, &Command::CreateThread(fields)).is_ok());
}

#[test]
fn a29_create_thread_title_at_limit_passes() {
    let state = ready_state();
    let title_at_limit = "a".repeat(THREAD_TITLE_MAX_CHARS);
    assert!(
        decide(
            &state,
            &create_thread_command("cmd-ok", "evt-ok", THREAD_ID, PROJECT_ID, &title_at_limit),
        )
        .is_ok()
    );
    let spaced = format!("  {title_at_limit}  ");
    assert!(
        decide(
            &state,
            &create_thread_command("cmd-spaced", "evt-spaced", THREAD_ID, PROJECT_ID, &spaced),
        )
        .is_ok()
    );
    let wide_at_limit = "\u{1F600}".repeat(THREAD_TITLE_MAX_CHARS / 2);
    assert!(
        decide(
            &state,
            &create_thread_command(
                "cmd-wide",
                "evt-wide",
                THREAD_ID,
                PROJECT_ID,
                &wide_at_limit
            ),
        )
        .is_ok()
    );
}

#[test]
fn a29_create_thread_title_over_limit_fails() {
    let state = ready_state();
    let title_over = "a".repeat(THREAD_TITLE_MAX_CHARS + 1);
    let error = decide(
        &state,
        &create_thread_command("cmd-over", "evt-over", THREAD_ID, PROJECT_ID, &title_over),
    )
    .expect_err("title over limit");
    assert_eq!(
        error,
        CoreError::Thread(ThreadError::InvalidTitle {
            units: THREAD_TITLE_MAX_CHARS + 1,
            limit: THREAD_TITLE_MAX_CHARS,
        })
    );
    let wide_over = "\u{1F600}".repeat(THREAD_TITLE_MAX_CHARS / 2 + 1);
    let error = decide(
        &state,
        &create_thread_command(
            "cmd-wide-over",
            "evt-wide-over",
            THREAD_ID,
            PROJECT_ID,
            &wide_over,
        ),
    )
    .expect_err("wide title over limit");
    assert_eq!(
        error,
        CoreError::Thread(ThreadError::InvalidTitle {
            units: THREAD_TITLE_MAX_CHARS + 2,
            limit: THREAD_TITLE_MAX_CHARS,
        })
    );
}

#[test]
fn a29_create_thread_model_limits_use_shared_text_rules() {
    let state = ready_state();
    let model_at_limit = "m".repeat(THREAD_MODEL_MAX_CHARS);
    let mut fields = create_thread_fields("cmd-model", "T");
    fields.model = format!("  {model_at_limit}  ");
    assert!(decide(&state, &Command::CreateThread(fields)).is_ok());
    let mut fields = create_thread_fields("cmd-model-over", "T");
    fields.model = "m".repeat(THREAD_MODEL_MAX_CHARS + 1);
    let error = decide(&state, &Command::CreateThread(fields)).expect_err("model over limit");
    assert_eq!(
        error,
        CoreError::Thread(ThreadError::InvalidModel {
            units: THREAD_MODEL_MAX_CHARS + 1,
            limit: THREAD_MODEL_MAX_CHARS,
        })
    );
}

#[test]
fn create_thread_and_rename_check_id_limits() {
    let state = ready_state();
    for (command_id, thread_id, project_id) in [
        (
            "c".repeat(257),
            THREAD_ID.to_string(),
            PROJECT_ID.to_string(),
        ),
        ("cmd".to_string(), "t".repeat(257), PROJECT_ID.to_string()),
        ("cmd".to_string(), THREAD_ID.to_string(), "p".repeat(257)),
        ("cmd".to_string(), "   ".to_string(), PROJECT_ID.to_string()),
    ] {
        let command = create_thread_command(&command_id, "evt", &thread_id, &project_id, "Title");
        let error = decide(&state, &command).expect_err("bad id");
        assert_eq!(error, CoreError::Thread(ThreadError::InvalidId));
    }
    let (state, _) = created_state("cmd-1");
    let command = Command::RenameThread(RenameThread {
        command_id: "cmd-2".to_string(),
        event_id: "evt-2".to_string(),
        occurred_at: TIME_2.to_string(),
        thread_id: THREAD_ID.to_string(),
        title: "New title".to_string(),
    });
    let decision = decide(&state, &command).expect("rename thread");
    let record = match &decision.reply {
        Reply::ThreadRenamed => match &decision.read_model_changes[0] {
            raktar_messages::ReadModelChange::Put { record_text, .. } => {
                read_thread_record(record_text).expect("renamed record")
            }
            other => panic!("expected put, got {other:?}"),
        },
        other => panic!("expected rename reply, got {other:?}"),
    };
    assert_eq!(record.title, "New title");
}

#[test]
fn a8_e14_retire_sets_fields_and_repeat_retire_keeps_time() {
    let (state, record) = created_state("cmd-create");
    let command = retire_thread_command("cmd-retire", "evt-retire", TIME_2);
    let decision = decide(&state, &command).expect("retire thread");
    assert_eq!(decision.reply, Reply::ThreadRetired);
    assert_eq!(decision.events.len(), 1);
    let event = &decision.events[0];
    assert_eq!(event.event_type, THREAD_RETIRED_EVENT);
    assert_eq!(event.stream, "thread:thread-1");
    assert_eq!(event.stream_position, 2);
    let retired = ThreadRecord {
        retired: true,
        retired_at: Some(TIME_2.to_string()),
        updated_at: TIME_2.to_string(),
        ..record
    };
    assert_eq!(
        ThreadRecord::from_value(event.payload.clone()).expect("retired payload"),
        retired
    );
    assert_eq!(
        decision.read_model_changes,
        vec![raktar_messages::ReadModelChange::Put {
            kind: THREAD_RECORD_KIND.to_string(),
            key: THREAD_ID.to_string(),
            record_text: to_text(&retired).expect("encode record"),
        }]
    );
    let state = apply(state, event).expect("apply retired");
    assert_eq!(state.thread(THREAD_ID), Some(&retired));
    let repeat = retire_thread_command("cmd-retire-2", "evt-retire-2", TIME_3);
    let decision = decide(&state, &repeat).expect("repeat retire");
    assert_eq!(decision.reply, Reply::ThreadRetired);
    assert!(decision.events.is_empty());
    assert!(decision.read_model_changes.is_empty());
    assert_eq!(state.thread(THREAD_ID).expect("readable thread"), &retired);
    let rename = rename_thread_command("cmd-rename", "evt-rename", "Renamed");
    let decision = decide(&state, &rename).expect("rename retired");
    let event = &decision.events[0];
    assert_eq!(event.event_type, THREAD_RENAMED_EVENT);
    assert_eq!(event.stream_position, 3);
    let renamed = ThreadRecord {
        title: "Renamed".to_string(),
        updated_at: TIME_2.to_string(),
        ..retired
    };
    let state = apply(state, event).expect("apply rename");
    assert_eq!(state.thread(THREAD_ID), Some(&renamed));
}

#[test]
fn b26_delete_thread_sets_deleted_time_and_hides_commands() {
    let (state, record) = created_state("cmd-create");
    let command = delete_thread_command("cmd-delete", "evt-delete", THREAD_ID);
    let decision = decide(&state, &command).expect("delete thread");
    assert_eq!(decision.reply, Reply::ThreadDeleted);
    assert_eq!(decision.events.len(), 1);
    let event = &decision.events[0];
    assert_eq!(event.event_type, THREAD_DELETED_EVENT);
    assert_eq!(event.stream_position, 2);
    let deleted = ThreadRecord {
        deleted_at: Some(TIME_2.to_string()),
        updated_at: TIME_2.to_string(),
        ..record
    };
    assert_eq!(
        ThreadRecord::from_value(event.payload.clone()).expect("deleted payload"),
        deleted
    );
    let state = apply(state, event).expect("apply deleted");
    assert_eq!(state.thread(THREAD_ID), Some(&deleted));
    for command in [
        rename_thread_command("cmd-rename", "evt-rename", "Title"),
        retire_thread_command("cmd-retire", "evt-retire", TIME_3),
        delete_thread_command("cmd-delete-2", "evt-delete-2", THREAD_ID),
    ] {
        let error = decide(&state, &command).expect_err("deleted thread command");
        assert_eq!(error, CoreError::Thread(ThreadError::ThreadNotFound));
    }
}

#[test]
fn rename_thread_requires_known_thread_and_nonblank_title() {
    let state = ready_state();
    let command = rename_thread_command("cmd-rename", "evt-rename", "Title");
    let error = decide(&state, &command).expect_err("unknown thread");
    assert_eq!(error, CoreError::Thread(ThreadError::ThreadNotFound));
    let (state, _) = created_state("cmd-create");
    let command = rename_thread_command("cmd-rename", "evt-rename", "   ");
    let error = decide(&state, &command).expect_err("blank title");
    assert_eq!(
        error,
        CoreError::Thread(ThreadError::InvalidTitle {
            units: 0,
            limit: THREAD_TITLE_MAX_CHARS,
        })
    );
    let long_title = "a".repeat(THREAD_TITLE_MAX_CHARS + 1);
    let command = rename_thread_command("cmd-rename", "evt-rename", &long_title);
    let error = decide(&state, &command).expect_err("long title");
    assert_eq!(
        error,
        CoreError::Thread(ThreadError::InvalidTitle {
            units: THREAD_TITLE_MAX_CHARS + 1,
            limit: THREAD_TITLE_MAX_CHARS,
        })
    );
}

#[test]
fn rebuild_thread_events_equals_incremental_state() {
    let (mut incremental, mut event_texts) = rebuild_base_state();
    let command = create_thread_command("cmd-create-1", "evt-1", "thread-1", PROJECT_ID, "One");
    incremental = apply_decision(incremental, &command, &mut event_texts);
    let command = create_thread_command("cmd-create-2", "evt-2", "thread-2", PROJECT_ID, "Two");
    incremental = apply_decision(incremental, &command, &mut event_texts);
    let rename = Command::RenameThread(RenameThread {
        command_id: "cmd-rename".to_string(),
        event_id: "evt-rename".to_string(),
        occurred_at: TIME_2.to_string(),
        thread_id: "thread-1".to_string(),
        title: "Renamed".to_string(),
    });
    incremental = apply_decision(incremental, &rename, &mut event_texts);
    let retire = Command::RetireThread(RetireThread {
        command_id: "cmd-retire".to_string(),
        event_id: "evt-retire".to_string(),
        occurred_at: TIME_3.to_string(),
        thread_id: "thread-1".to_string(),
    });
    incremental = apply_decision(incremental, &retire, &mut event_texts);
    let delete = delete_thread_command("cmd-delete", "evt-delete", "thread-2");
    incremental = apply_decision(incremental, &delete, &mut event_texts);
    let rebuilt = rebuild(&event_texts).expect("rebuild state");
    assert_eq!(rebuilt, incremental);
    assert_eq!(rebuilt.threads().count(), 2);
    let retired = rebuilt.thread("thread-1").expect("retired thread");
    assert!(retired.retired);
    assert_eq!(retired.retired_at.as_deref(), Some(TIME_3));
    assert_eq!(retired.title, "Renamed");
    let deleted = rebuilt.thread("thread-2").expect("deleted thread");
    assert_eq!(deleted.deleted_at.as_deref(), Some(TIME_2));
}

fn create_many_threads(mut state: DecisionState, event_texts: &mut Vec<String>) -> DecisionState {
    for index in (0..MANY_THREADS).rev() {
        let command = create_thread_command(
            &format!("cmd-create-{index}"),
            &format!("evt-create-{index}"),
            &format!("thread-{index:03}"),
            PROJECT_ID,
            &format!("Title {index}"),
        );
        state = apply_decision(state, &command, event_texts);
    }
    state
}

fn rename_and_retire_half(
    mut state: DecisionState,
    event_texts: &mut Vec<String>,
) -> DecisionState {
    for index in 0..MANY_THREADS / 2 {
        let thread_id = format!("thread-{index:03}");
        let rename = Command::RenameThread(RenameThread {
            command_id: format!("cmd-rename-{index}"),
            event_id: format!("evt-rename-{index}"),
            occurred_at: TIME_2.to_string(),
            thread_id: thread_id.clone(),
            title: format!("Renamed {index}"),
        });
        state = apply_decision(state, &rename, event_texts);
        let retire = Command::RetireThread(RetireThread {
            command_id: format!("cmd-retire-{index}"),
            event_id: format!("evt-retire-{index}"),
            occurred_at: TIME_3.to_string(),
            thread_id,
        });
        state = apply_decision(state, &retire, event_texts);
    }
    state
}

#[test]
fn many_thread_events_keep_each_thread_in_the_map() {
    let (state, mut event_texts) = rebuild_base_state();
    let state = create_many_threads(state, &mut event_texts);
    let incremental = rename_and_retire_half(state, &mut event_texts);
    let returned_ids: Vec<&str> = incremental
        .threads()
        .map(|record| record.thread_id.as_str())
        .collect();
    let mut expected_ids: Vec<String> = (0..MANY_THREADS)
        .map(|index| format!("thread-{index:03}"))
        .collect();
    expected_ids.sort();
    let expected: Vec<&str> = expected_ids.iter().map(String::as_str).collect();
    assert_eq!(returned_ids, expected);
    let rebuilt = rebuild(&event_texts).expect("rebuild state");
    assert_eq!(rebuilt, incremental);
    assert_eq!(rebuilt.threads().count(), MANY_THREADS);
    let renamed = rebuilt.thread("thread-000").expect("renamed thread");
    assert_eq!(renamed.title, "Renamed 0");
    assert!(renamed.retired);
    let untouched = rebuilt.thread("thread-063").expect("untouched thread");
    assert_eq!(untouched.title, "Title 63");
    assert!(!untouched.retired);
}
