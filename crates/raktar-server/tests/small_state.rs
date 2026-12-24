mod common;

use common::{TempHome, WAIT_TIMEOUT};
use raktar_core::{
    ACTIVITY_ITEM_CHANGED_EVENT, ACTIVITY_ITEM_RECORD_KIND, ACTIVITY_ITEM_STATUS_COMPLETED,
    ACTIVITY_ITEM_TYPE_MESSAGE, Command, CreateProject, CreateThreadWithFirstMessage,
    DecisionState, LOCAL_PROVIDER_ID, PERMISSION_MODE_ASK_FIRST, PERMISSION_MODE_UNRESTRICTED,
    ProviderCheckResult, QueuedAction, RUN_ORDINAL_STRIDE, RUN_UPDATED_EVENT, RecordProviderCheck,
    RunDecision, START_TURN_ACTION_KIND, THREAD_RENAMED_EVENT, THREAD_STATUS_QUEUED,
    WORK_STYLE_NORMAL, WorkspaceReady, apply, decide, decide_create_thread_with_first_message,
    decide_workspace_ready, record_provider_check, thread_stream,
};
use raktar_messages::{
    ActionRequest, ActionStatus, ActivityItemChanged, ActivityItemRecord, Event, FromValue,
    ReadModelChange as MessageReadModelChange, RunRecord, ToValue, Value, to_text,
};
use raktar_server::command_task::{CommandOutcome, CommandSystem};
use raktar_server::state_home;
use raktar_server::turn_start::resolve_turn_start;
use raktar_store::{
    CommandStatus, CommitRequest, EventFilter, NewEvent, ReadModelChange, Store, TargetKind,
};

const RUN_ID: &str = "run-1";
const THREAD_ID: &str = "thread-1";
const PROJECT_ID: &str = "project-1";
const MODEL: &str = "default";
const MESSAGE_ID: &str = "message-1";
const ATTEMPT_ID: &str = "attempt-1";
const TIME: &str = "2026-12-21T16:00:00Z";
const FIRST_RUN_ORDINAL: u64 = 1;
const ITEM_COUNT: u64 = 3;
const LAST_ITEM_POSITION: u64 = 101;
const FIRST_ITEM_EVENT_POSITION: i64 = 100;

fn item_record(number: u64) -> ActivityItemRecord {
    ActivityItemRecord {
        item_id: format!("item-{number}"),
        thread_id: THREAD_ID.to_string(),
        run_id: Some(RUN_ID.to_string()),
        attempt_id: None,
        ordinal: FIRST_RUN_ORDINAL * RUN_ORDINAL_STRIDE + number,
        item_type: ACTIVITY_ITEM_TYPE_MESSAGE.to_string(),
        status: ACTIVITY_ITEM_STATUS_COMPLETED.to_string(),
        body: Value::Record(vec![(
            "text".to_string(),
            Value::Text(format!("item text {number}")),
        )]),
        updated_at: TIME.to_string(),
    }
}

fn seed_item_log(path: &std::path::Path) {
    let seeded = build_turn_events();
    let mut events: Vec<NewEvent> = seeded.events.iter().map(new_event).collect();
    let mut changes: Vec<ReadModelChange> = seeded.changes.iter().map(convert_change).collect();
    for number in 1..=ITEM_COUNT {
        let item = item_record(number);
        let ordinal = item.ordinal;
        let place = i64::try_from(ordinal).expect("place");
        changes.push(ReadModelChange::Put {
            kind: ACTIVITY_ITEM_RECORD_KIND.to_string(),
            key: item.item_id.clone(),
            record_text: to_text(&item).expect("encode item"),
            thread_id: Some(THREAD_ID.to_string()),
            place: Some(place),
        });
        events.push(NewEvent {
            event_id: format!("evt-item-{number}"),
            stream: format!("thread:{THREAD_ID}"),
            stream_position: FIRST_ITEM_EVENT_POSITION + i64::try_from(number).expect("position"),
            event_type: ACTIVITY_ITEM_CHANGED_EVENT.to_string(),
            occurred_at: 1,
            run_id: Some(RUN_ID.to_string()),
            turn_step_id: None,
            payload: "not a core event".to_string(),
            schema_version: 1,
        });
    }
    let mut store = Store::open(path).expect("open store");
    store
        .commit(CommitRequest {
            command_id: "cmd-item-events".to_string(),
            target_kind: TargetKind::Thread,
            target: THREAD_ID.to_string(),
            target_stream: format!("thread:{THREAD_ID}"),
            command_name: "seed".to_string(),
            accepted_at: 1,
            status: CommandStatus::Accepted,
            error: None,
            reply_text: None,
            events,
            read_model_changes: changes,
            queued_actions: Vec::new(),
        })
        .expect("commit item log");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a3_start_skips_item_events_and_takes_item_numbers_from_rows() {
    let home = TempHome::new("small-state-startup");
    let path = state_home::database_path(&home.path);
    seed_item_log(&path);
    let identity = raktar_server::identity::load_or_create_environment_identity(&home.path)
        .expect("load identity");
    let store = Store::open(&path).expect("reopen store");
    let mut system = CommandSystem::start(store, identity).expect("start command system");
    let state = tokio::time::timeout(WAIT_TIMEOUT, system.handle().decision_state())
        .await
        .expect("state timeout")
        .expect("decision state");
    assert_eq!(state.highest_item_number(RUN_ID), Some(ITEM_COUNT));
    assert_eq!(
        state.next_item_number(RUN_ID).expect("next item number"),
        ITEM_COUNT + 1
    );
    assert!(!format!("{state:?}").contains("item text"));
    system.shutdown().await;
}

fn convert_change(change: &MessageReadModelChange) -> ReadModelChange {
    match change {
        MessageReadModelChange::Put {
            kind,
            key,
            record_text,
            thread_id,
            place,
        } => ReadModelChange::Put {
            kind: kind.clone(),
            key: key.clone(),
            record_text: record_text.clone(),
            thread_id: thread_id.clone(),
            place: place.map(|value| i64::try_from(value).expect("place")),
        },
        MessageReadModelChange::Delete { kind, key } => ReadModelChange::Delete {
            kind: kind.clone(),
            key: key.clone(),
        },
    }
}

fn new_event(event: &Event) -> NewEvent {
    NewEvent {
        event_id: event.event_id.clone(),
        stream: event.stream.clone(),
        stream_position: i64::try_from(event.stream_position).expect("stream position"),
        event_type: event.event_type.clone(),
        occurred_at: 1,
        run_id: event.run_id.clone(),
        turn_step_id: event.turn_step_id.clone(),
        payload: to_text(event).expect("encode event"),
        schema_version: 1,
    }
}

fn apply_decision(state: DecisionState, decision: &RunDecision) -> DecisionState {
    let mut next = state;
    for event in &decision.events {
        next = apply(next, event).expect("apply run event");
    }
    next
}

struct SeededTurn {
    events: Vec<Event>,
    changes: Vec<MessageReadModelChange>,
    action: ActionRequest,
    thread: raktar_messages::ThreadRecord,
}

fn build_turn_events() -> SeededTurn {
    let mut state = DecisionState::default();
    let mut events = Vec::new();
    let mut changes = Vec::new();
    let project = Command::CreateProject(CreateProject {
        command_id: "cmd-project".to_string(),
        event_id: "evt-project".to_string(),
        stream: format!("project:{PROJECT_ID}"),
        occurred_at: TIME.to_string(),
        project_id: PROJECT_ID.to_string(),
        title: "Project".to_string(),
        workspace_root: "/work/project".to_string(),
    });
    let decision = decide(&state, &project).expect("create project");
    for event in &decision.events {
        state = apply(state, event).expect("apply project");
        events.push(event.clone());
    }
    changes.extend(decision.read_model_changes);
    let provider = record_provider_check(
        &state,
        &RecordProviderCheck {
            command_id: "cmd-provider".to_string(),
            event_id: "evt-provider".to_string(),
            stream: "environment:env-1".to_string(),
            occurred_at: TIME.to_string(),
            provider_id: LOCAL_PROVIDER_ID.to_string(),
            checked_at: TIME.to_string(),
            result: ProviderCheckResult::CheckSuccess {
                agent_version: None,
                models: None,
            },
        },
    )
    .expect("record provider");
    state = apply(state, &provider.event).expect("apply provider");
    events.push(provider.event);
    changes.push(provider.read_model_change);
    let create = decide_create_thread_with_first_message(
        &state,
        &CreateThreadWithFirstMessage {
            command_id: "cmd-first".to_string(),
            event_id: "evt-first".to_string(),
            occurred_at: TIME.to_string(),
            thread_id: THREAD_ID.to_string(),
            project_id: PROJECT_ID.to_string(),
            title: "Thread".to_string(),
            provider: LOCAL_PROVIDER_ID.to_string(),
            model: MODEL.to_string(),
            permission_mode: PERMISSION_MODE_UNRESTRICTED.to_string(),
            work_style: WORK_STYLE_NORMAL.to_string(),
            message_id: MESSAGE_ID.to_string(),
            message_text: "Hello world".to_string(),
            run_id: RUN_ID.to_string(),
            attempt_id: ATTEMPT_ID.to_string(),
            message_id_exists: false,
        },
    )
    .expect("create thread");
    for event in &create.events {
        events.push(event.clone());
    }
    state = apply_decision(state, &create);
    changes.extend(create.read_model_changes);
    let ready = decide_workspace_ready(
        &state,
        &WorkspaceReady {
            command_id: "cmd-ready".to_string(),
            event_id: "evt-ready".to_string(),
            occurred_at: TIME.to_string(),
            run_id: RUN_ID.to_string(),
        },
    )
    .expect("workspace ready");
    for event in &ready.events {
        events.push(event.clone());
    }
    state = apply_decision(state, &ready);
    changes.extend(ready.read_model_changes);
    let thread = state.thread(THREAD_ID).expect("thread").clone();
    let changed = raktar_messages::ThreadRecord {
        permission_mode: PERMISSION_MODE_ASK_FIRST.to_string(),
        updated_at: TIME.to_string(),
        ..thread.clone()
    };
    events.push(Event {
        event_sequence: 0,
        event_id: "evt-mode".to_string(),
        command_id: None,
        stream: thread_stream(THREAD_ID),
        stream_position: 100,
        event_type: THREAD_RENAMED_EVENT.to_string(),
        occurred_at: TIME.to_string(),
        run_id: None,
        turn_step_id: None,
        payload: changed.to_value(),
    });
    SeededTurn {
        events,
        changes,
        action: ready.queued_actions[0].clone(),
        thread,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b125_resolve_start_reads_message_row_and_new_thread_mode() {
    let home = TempHome::new("small-state-resolve");
    let path = state_home::database_path(&home.path);
    let seeded = build_turn_events();
    assert_eq!(seeded.thread.permission_mode, PERMISSION_MODE_UNRESTRICTED);
    assert_eq!(seeded.action.kind, START_TURN_ACTION_KIND);
    let mut store = Store::open(&path).expect("open store");
    store
        .commit(CommitRequest {
            command_id: "cmd-seed-turn".to_string(),
            target_kind: TargetKind::Thread,
            target: THREAD_ID.to_string(),
            target_stream: thread_stream(THREAD_ID),
            command_name: "seed".to_string(),
            accepted_at: 1,
            status: CommandStatus::Accepted,
            error: None,
            reply_text: None,
            events: seeded.events.iter().map(new_event).collect(),
            read_model_changes: seeded.changes.iter().map(convert_change).collect(),
            queued_actions: Vec::new(),
        })
        .expect("commit turn seed");
    let identity = raktar_server::identity::load_or_create_environment_identity(&home.path)
        .expect("load identity");
    let mut system = CommandSystem::start(store, identity).expect("start command system");
    let state = tokio::time::timeout(WAIT_TIMEOUT, system.handle().decision_state())
        .await
        .expect("state timeout")
        .expect("decision state");
    let queued = QueuedAction {
        action_id: seeded.action.action_id.clone(),
        command_id: seeded.action.command_id.clone(),
        thread_id: seeded.action.thread_id.clone(),
        kind: seeded.action.kind.clone(),
        request_body: seeded.action.request_body.clone(),
        status: ActionStatus::Pending,
        attempt_count: 0,
        available_at_ms: 0,
        owner: None,
        created_at_ms: 0,
        updated_at_ms: 0,
        completed_at_ms: None,
        last_error: None,
    };
    let request = resolve_turn_start(&system.store_handle(), &state, &queued)
        .await
        .expect("resolve turn start");
    assert_eq!(
        request.permission_mode,
        raktar_messages::PermissionMode::AskFirst
    );
    assert_eq!(request.user_message, "Hello world");
    assert_eq!(request.folder, "/work/project");
    assert_eq!(request.configured_provider, LOCAL_PROVIDER_ID);
    assert_eq!(request.model, MODEL);
    assert_eq!(request.work_style, raktar_messages::WorkStyle::Normal);
    assert_eq!(request.thread_id, THREAD_ID);
    assert_eq!(request.run_id, RUN_ID);
    assert_eq!(request.attempt_id, ATTEMPT_ID);
    assert_eq!(
        state.thread(THREAD_ID).expect("thread").permission_mode,
        PERMISSION_MODE_ASK_FIRST
    );
    system.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b116_start_reads_no_item_text_and_keeps_next_item_number() {
    let home = TempHome::new("small-state-bad-item-text");
    let path = state_home::database_path(&home.path);
    let mut seeded = build_turn_events();
    for number in 1..=ITEM_COUNT {
        let item = item_record(number);
        seeded.changes.push(MessageReadModelChange::Put {
            kind: ACTIVITY_ITEM_RECORD_KIND.to_string(),
            key: item.item_id.clone(),
            record_text: "not a readable item record".to_string(),
            thread_id: Some(THREAD_ID.to_string()),
            place: Some(item.ordinal),
        });
    }
    let mut store = Store::open(&path).expect("open store");
    store
        .commit(CommitRequest {
            command_id: "cmd-seed-turn".to_string(),
            target_kind: TargetKind::Thread,
            target: THREAD_ID.to_string(),
            target_stream: thread_stream(THREAD_ID),
            command_name: "seed".to_string(),
            accepted_at: 1,
            status: CommandStatus::Accepted,
            error: None,
            reply_text: None,
            events: seeded.events.iter().map(new_event).collect(),
            read_model_changes: seeded.changes.iter().map(convert_change).collect(),
            queued_actions: Vec::new(),
        })
        .expect("commit turn seed");
    let identity = raktar_server::identity::load_or_create_environment_identity(&home.path)
        .expect("load identity");
    let mut system = CommandSystem::start(store, identity).expect("start command system");
    let state = tokio::time::timeout(WAIT_TIMEOUT, system.handle().decision_state())
        .await
        .expect("state timeout")
        .expect("decision state");
    assert_eq!(state.highest_item_number(RUN_ID), Some(ITEM_COUNT));
    assert_eq!(
        state.next_item_number(RUN_ID).expect("next item number"),
        ITEM_COUNT + 1
    );
    system.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b116_next_thread_event_uses_position_after_last_item_event() {
    let home = TempHome::new("small-state-item-position");
    let path = state_home::database_path(&home.path);
    let mut seeded = build_turn_events();
    let item = item_record(ITEM_COUNT + 1);
    seeded.events.push(Event {
        event_sequence: 0,
        event_id: "evt-item-last".to_string(),
        command_id: Some("cmd-item-last".to_string()),
        stream: thread_stream(THREAD_ID),
        stream_position: LAST_ITEM_POSITION,
        event_type: ACTIVITY_ITEM_CHANGED_EVENT.to_string(),
        occurred_at: TIME.to_string(),
        run_id: Some(RUN_ID.to_string()),
        turn_step_id: None,
        payload: ActivityItemChanged {
            item,
            continues_from: None,
        }
        .to_value(),
    });
    let mut store = Store::open(&path).expect("open store");
    store
        .commit(CommitRequest {
            command_id: "cmd-seed-turn".to_string(),
            target_kind: TargetKind::Thread,
            target: THREAD_ID.to_string(),
            target_stream: thread_stream(THREAD_ID),
            command_name: "seed".to_string(),
            accepted_at: 1,
            status: CommandStatus::Accepted,
            error: None,
            reply_text: None,
            events: seeded.events.iter().map(new_event).collect(),
            read_model_changes: seeded.changes.iter().map(convert_change).collect(),
            queued_actions: Vec::new(),
        })
        .expect("commit turn seed");
    let identity = raktar_server::identity::load_or_create_environment_identity(&home.path)
        .expect("load identity");
    let mut system = CommandSystem::start(store, identity).expect("start command system");
    let handle = system.handle();
    let reply = tokio::time::timeout(
        WAIT_TIMEOUT,
        handle.rename_thread("cmd-rename", THREAD_ID, "Renamed"),
    )
    .await
    .expect("rename timeout")
    .expect("rename reply");
    assert!(matches!(reply.outcome, CommandOutcome::Accepted { .. }));
    let stored = tokio::time::timeout(WAIT_TIMEOUT, handle.read_events(EventFilter::default()))
        .await
        .expect("events timeout")
        .expect("stored events");
    let recovery_position = i64::try_from(LAST_ITEM_POSITION + 1).expect("position");
    let recovery_event = stored
        .iter()
        .find(|event| {
            event.stream == thread_stream(THREAD_ID) && event.stream_position == recovery_position
        })
        .expect("recovery event");
    let decoded: Event =
        raktar_messages::from_text(&recovery_event.payload).expect("decode recovery event");
    assert_eq!(decoded.event_type, RUN_UPDATED_EVENT);
    let run = RunRecord::from_value(decoded.payload).expect("run record");
    assert_eq!(run.run_id, RUN_ID);
    assert_eq!(run.status, THREAD_STATUS_QUEUED);
    assert!(run.on_hold);
    assert_eq!(
        run.queued_message.expect("queued message").message_id,
        MESSAGE_ID
    );
    // Spec 04 B34 and B35 add one run.updated event for the held starting run.
    let last = stored.last().expect("last event");
    assert_eq!(last.event_type, THREAD_RENAMED_EVENT);
    assert_eq!(
        last.stream_position,
        i64::try_from(LAST_ITEM_POSITION + 2).expect("position")
    );
    system.shutdown().await;
}
