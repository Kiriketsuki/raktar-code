//! Integration tests for spec rule 09-A3-02 on thread rename update times.

use raktar_core::{
    Command, CreateProject, CreateThread, Decision, DecisionState, LOCAL_PROVIDER_ID,
    PERMISSION_MODE_UNRESTRICTED, ProviderCheckResult, RecordProviderCheck, RenameThread, Reply,
    RetireThread, THREAD_RECORD_KIND, THREAD_RENAMED_EVENT, THREAD_RETIRED_EVENT, ThreadRecord,
    WORK_STYLE_NORMAL, apply, decide, read_thread_record, rebuild, record_provider_check,
    thread_stream,
};
use raktar_messages::{FromValue, ReadModelChange, to_text};

const TIME_1: &str = "2026-12-21T16:00:00Z";
const TIME_2: &str = "2026-12-21T17:00:00Z";
const TIME_3: &str = "2026-12-21T18:00:00Z";
const ENVIRONMENT_STREAM: &str = "environment:env-1";
const PROJECT_STREAM: &str = "project:project-1";
const PROJECT_ID: &str = "project-1";
const PROJECT_TITLE: &str = "Project";
const WORKSPACE_ROOT: &str = "/work/project";
const PROVIDER: &str = LOCAL_PROVIDER_ID;
const MODEL: &str = "default";
const THREAD_ID: &str = "thread-1";
const INITIAL_TITLE: &str = "Initial title";
const RAW_FIRST_RENAME_TITLE: &str = "  Renamed once  ";
const FIRST_RENAME_TITLE: &str = "Renamed once";
const RAW_SECOND_RENAME_TITLE: &str = "  Renamed twice  ";
const SECOND_RENAME_TITLE: &str = "Renamed twice";
const RAW_RETIRED_RENAME_TITLE: &str = "  Retired renamed  ";
const RETIRED_RENAME_TITLE: &str = "Retired renamed";
const CMD_PROJECT: &str = "cmd-project";
const EVT_PROJECT: &str = "evt-project";
const CMD_PROVIDER: &str = "cmd-provider";
const EVT_PROVIDER: &str = "evt-provider";
const CMD_CREATE: &str = "cmd-create";
const EVT_CREATE: &str = "evt-create";
const CMD_RENAME_1: &str = "cmd-rename-1";
const EVT_RENAME_1: &str = "evt-rename-1";
const CMD_RENAME_2: &str = "cmd-rename-2";
const EVT_RENAME_2: &str = "evt-rename-2";
const CMD_RETIRE: &str = "cmd-retire";
const EVT_RETIRE: &str = "evt-retire";
const SINGLE_EVENT_COUNT: usize = 1;
const STREAM_POS_SECOND: u64 = 2;
const STREAM_POS_THIRD: u64 = 3;

struct RenameStep<'a> {
    command_id: &'a str,
    event_id: &'a str,
    occurred_at: &'a str,
    raw_title: &'a str,
    stream_position: u64,
}

fn base_state_with_events() -> (DecisionState, Vec<String>) {
    let mut state = DecisionState::default();
    let mut event_texts = Vec::new();
    let project = Command::CreateProject(CreateProject {
        command_id: CMD_PROJECT.to_string(),
        event_id: EVT_PROJECT.to_string(),
        stream: PROJECT_STREAM.to_string(),
        occurred_at: TIME_1.to_string(),
        project_id: PROJECT_ID.to_string(),
        title: PROJECT_TITLE.to_string(),
        workspace_root: WORKSPACE_ROOT.to_string(),
    });
    let project_decision = decide(&state, &project).expect("create project");
    let project_event = &project_decision.events[0];
    state = apply(state, project_event).expect("apply project");
    event_texts.push(to_text(project_event).expect("encode project event"));
    let provider_input = RecordProviderCheck {
        command_id: CMD_PROVIDER.to_string(),
        event_id: EVT_PROVIDER.to_string(),
        stream: ENVIRONMENT_STREAM.to_string(),
        occurred_at: TIME_1.to_string(),
        provider_id: PROVIDER.to_string(),
        checked_at: TIME_1.to_string(),
        result: ProviderCheckResult::CheckSuccess {
            agent_version: None,
            models: None,
        },
    };
    let provider_decision =
        record_provider_check(&state, &provider_input).expect("record provider check");
    state = apply(state, &provider_decision.event).expect("apply provider event");
    event_texts.push(to_text(&provider_decision.event).expect("encode provider event"));
    (state, event_texts)
}

fn create_thread_at_time_1(
    state: DecisionState,
    event_texts: &mut Vec<String>,
) -> (DecisionState, ThreadRecord) {
    let command = Command::CreateThread(CreateThread {
        command_id: CMD_CREATE.to_string(),
        event_id: EVT_CREATE.to_string(),
        occurred_at: TIME_1.to_string(),
        thread_id: THREAD_ID.to_string(),
        project_id: PROJECT_ID.to_string(),
        title: INITIAL_TITLE.to_string(),
        provider: PROVIDER.to_string(),
        model: MODEL.to_string(),
        permission_mode: PERMISSION_MODE_UNRESTRICTED.to_string(),
        work_style: WORK_STYLE_NORMAL.to_string(),
    });
    let decision = decide(&state, &command).expect("create thread");
    let record = match &decision.reply {
        Reply::ThreadCreated { thread } => thread.clone(),
        other => panic!("expected thread created reply, got {other:?}"),
    };
    assert_eq!(record.created_at, TIME_1);
    assert_eq!(record.updated_at, TIME_1);
    assert_eq!(decision.events.len(), SINGLE_EVENT_COUNT);
    let event = &decision.events[0];
    let next = apply(state, event).expect("apply create thread");
    event_texts.push(to_text(event).expect("encode create thread event"));
    (next, record)
}

fn rename_command(step: &RenameStep<'_>) -> Command {
    Command::RenameThread(RenameThread {
        command_id: step.command_id.to_string(),
        event_id: step.event_id.to_string(),
        occurred_at: step.occurred_at.to_string(),
        thread_id: THREAD_ID.to_string(),
        title: step.raw_title.to_string(),
    })
}

fn retire_command() -> Command {
    Command::RetireThread(RetireThread {
        command_id: CMD_RETIRE.to_string(),
        event_id: EVT_RETIRE.to_string(),
        occurred_at: TIME_2.to_string(),
        thread_id: THREAD_ID.to_string(),
    })
}

fn assert_thread_put_change(decision: &Decision, expected: &ThreadRecord) {
    let encoded = to_text(expected).expect("encode expected thread");
    assert_eq!(decision.read_model_changes.len(), SINGLE_EVENT_COUNT);
    match &decision.read_model_changes[0] {
        ReadModelChange::Put {
            kind,
            key,
            record_text,
            thread_id,
            place,
        } => {
            assert_eq!(kind, THREAD_RECORD_KIND);
            assert_eq!(key, THREAD_ID);
            assert_eq!(thread_id, &None);
            assert_eq!(place, &None);
            assert_eq!(record_text, &encoded);
            let decoded = read_thread_record(record_text).expect("decode read model thread");
            assert_eq!(decoded, *expected);
            assert_eq!(decoded.updated_at, expected.updated_at);
            assert_eq!(decoded.created_at, expected.created_at);
        }
        other => panic!("expected put read model change, got {other:?}"),
    }
}

fn apply_rename_and_check(
    state: DecisionState,
    step: &RenameStep<'_>,
    expected: &ThreadRecord,
    event_texts: &mut Vec<String>,
) -> DecisionState {
    let decision = decide(&state, &rename_command(step)).expect("rename thread");
    assert_eq!(decision.reply, Reply::ThreadRenamed);
    assert_eq!(decision.events.len(), SINGLE_EVENT_COUNT);
    let event = &decision.events[0];
    assert_eq!(event.event_type, THREAD_RENAMED_EVENT);
    assert_eq!(event.stream, thread_stream(THREAD_ID));
    assert_eq!(event.stream_position, step.stream_position);
    let decoded = ThreadRecord::from_value(event.payload.clone()).expect("decode rename payload");
    assert_eq!(decoded, *expected);
    assert_thread_put_change(&decision, expected);
    let next = apply(state, event).expect("apply rename event");
    let stored = next.thread(THREAD_ID).expect("stored thread after rename");
    assert_eq!(stored, expected);
    event_texts.push(to_text(event).expect("encode rename event"));
    next
}

#[test]
fn active_thread_renames_move_updated_at_and_keep_created_at() {
    assert_ne!(TIME_2, TIME_1);
    assert_ne!(TIME_3, TIME_2);
    let (state, mut event_texts) = base_state_with_events();
    let (state, created) = create_thread_at_time_1(state, &mut event_texts);
    let first_expected = ThreadRecord {
        title: FIRST_RENAME_TITLE.to_string(),
        updated_at: TIME_2.to_string(),
        ..created
    };
    let first_step = RenameStep {
        command_id: CMD_RENAME_1,
        event_id: EVT_RENAME_1,
        occurred_at: TIME_2,
        raw_title: RAW_FIRST_RENAME_TITLE,
        stream_position: STREAM_POS_SECOND,
    };
    let state = apply_rename_and_check(state, &first_step, &first_expected, &mut event_texts);
    let second_expected = ThreadRecord {
        title: SECOND_RENAME_TITLE.to_string(),
        updated_at: TIME_3.to_string(),
        ..first_expected
    };
    let second_step = RenameStep {
        command_id: CMD_RENAME_2,
        event_id: EVT_RENAME_2,
        occurred_at: TIME_3,
        raw_title: RAW_SECOND_RENAME_TITLE,
        stream_position: STREAM_POS_THIRD,
    };
    let _state = apply_rename_and_check(state, &second_step, &second_expected, &mut event_texts);
    let rebuilt = rebuild(&event_texts).expect("rebuild thread state");
    let rebuilt_thread = rebuilt.thread(THREAD_ID).expect("rebuilt thread");
    assert_eq!(rebuilt_thread, &second_expected);
    assert_eq!(rebuilt_thread.created_at, TIME_1);
    assert_eq!(rebuilt_thread.updated_at, TIME_3);
}

#[test]
fn retired_thread_rename_moves_updated_at_and_keeps_retired_at() {
    assert_ne!(TIME_2, TIME_1);
    assert_ne!(TIME_3, TIME_2);
    let (state, mut event_texts) = base_state_with_events();
    let (state, created) = create_thread_at_time_1(state, &mut event_texts);
    let retire_decision = decide(&state, &retire_command()).expect("retire thread");
    assert_eq!(retire_decision.reply, Reply::ThreadRetired);
    assert_eq!(retire_decision.events.len(), SINGLE_EVENT_COUNT);
    let retire_event = &retire_decision.events[0];
    assert_eq!(retire_event.event_type, THREAD_RETIRED_EVENT);
    let retired = ThreadRecord {
        retired: true,
        retired_at: Some(TIME_2.to_string()),
        updated_at: TIME_2.to_string(),
        ..created
    };
    let state = apply(state, retire_event).expect("apply retire event");
    assert_eq!(state.thread(THREAD_ID), Some(&retired));
    event_texts.push(to_text(retire_event).expect("encode retire event"));
    let renamed = ThreadRecord {
        title: RETIRED_RENAME_TITLE.to_string(),
        updated_at: TIME_3.to_string(),
        ..retired
    };
    let step = RenameStep {
        command_id: CMD_RENAME_1,
        event_id: EVT_RENAME_1,
        occurred_at: TIME_3,
        raw_title: RAW_RETIRED_RENAME_TITLE,
        stream_position: STREAM_POS_THIRD,
    };
    let _state = apply_rename_and_check(state, &step, &renamed, &mut event_texts);
    let rebuilt = rebuild(&event_texts).expect("rebuild retired thread state");
    let rebuilt_thread = rebuilt.thread(THREAD_ID).expect("rebuilt retired thread");
    assert_eq!(rebuilt_thread, &renamed);
    assert_eq!(rebuilt_thread.created_at, TIME_1);
    assert_eq!(rebuilt_thread.retired_at.as_deref(), Some(TIME_2));
    assert_eq!(rebuilt_thread.updated_at, TIME_3);
}
