use raktar_core::{
    ACTIVITY_ITEM_CHANGED_EVENT, Command, CoreError, CreateProject, CreateThread, DecisionState,
    DeleteThread, LOCAL_PROVIDER_ID, PERMISSION_MODE_ACCEPT_EDITS, PERMISSION_MODE_ASK_FIRST,
    PERMISSION_MODE_ROUTINE_ACTIONS, PERMISSION_MODE_UNRESTRICTED, PERMISSION_MODES,
    PROJECT_CREATED_EVENT, ProviderCheckResult, RecordProviderCheck, RenameThread, Reply,
    RetireThread, THREAD_CATALOG_RECORD_KIND, THREAD_CREATED_EVENT, THREAD_DELETED_EVENT,
    THREAD_EVENT_TYPES, THREAD_MODEL_MAX_CHARS, THREAD_RECORD_KIND, THREAD_RENAMED_EVENT,
    THREAD_RETIRED_EVENT, THREAD_STATUS_IDLE, THREAD_STREAM_PREFIX, THREAD_TITLE_MAX_CHARS,
    ThreadError, ThreadRecord, WORK_STYLE_NORMAL, WORK_STYLE_PLAN_ONLY, WORK_STYLES, apply, decide,
    read_thread_record, rebuild, record_provider_check, thread_stream,
};
use raktar_messages::{Event, FromValue, ProjectRecord, ThreadCatalogSummary, ToValue, to_text};

const TIME: &str = "2026-12-21T16:00:00Z";
const TIME_2: &str = "2026-12-21T17:00:00Z";
const TIME_3: &str = "2026-12-21T18:00:00Z";
const PROVIDER: &str = LOCAL_PROVIDER_ID;
const MODEL: &str = "default";
const PROJECT_ID: &str = "project-1";
const THREAD_ID: &str = "thread-1";
const MANY_THREADS: usize = 64;

mod create;
mod interface;
mod lifecycle;
mod permission_mode;
mod rebuild;
mod visits;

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
        open_items: Vec::new(),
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
        last_visited_at: None,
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

fn put_change(kind: &str, key: &str, record_text: String) -> raktar_messages::ReadModelChange {
    raktar_messages::ReadModelChange::Put {
        kind: kind.to_string(),
        key: key.to_string(),
        record_text,
        thread_id: None,
        place: None,
    }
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
