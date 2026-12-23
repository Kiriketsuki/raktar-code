mod common;
mod provider_worker_support;
mod turn_support;

use common::TempHome;
use provider_worker_support::{
    agent_settings, args, fake_agent_path, fast_config, log_lines,
};
use raktar_core::{
    Command, CreateProject, CreateThread, DecisionState, DeliveryChoice, LOCAL_PROVIDER_ID,
    PERMISSION_MODE_UNRESTRICTED, PROCESS_ENDED_REASON, ProviderCheckResult, RecordProviderCheck,
    SaveLocalAgentSettings, SendMessage, THREAD_STATUS_FAILED, WORK_STYLE_NORMAL, apply, decide,
    decide_save_local_agent_settings, decide_send_message, record_provider_check, thread_stream,
};
use raktar_messages::{
    Event, ReadModelChange as MessageChange, ToValue, VALUE_VERSION, to_text, write,
};
use raktar_server::command_task::CommandSystem;
use raktar_server::identity::load_or_create_environment_identity;
use raktar_server::state_home;
use raktar_store::{
    ActionRecord, ActionStatus, CommandStatus, CommitRequest, EventFilter, NewEvent,
    ReadModelChange, Store, TargetKind,
};

const PROJECT_ID: &str = "project-1";
const THREAD_ID: &str = "thread-1";
const RUN_ID: &str = "run-1";
const ATTEMPT_ID: &str = "attempt-1";
const MESSAGE_ID: &str = "message-1";
const TIME: &str = "2027-01-01T00:00:00Z";
const NOW_MS: i64 = 1_800_000_000_000;

fn new_event(event: &Event) -> NewEvent {
    NewEvent {
        event_id: event.event_id.clone(),
        stream: event.stream.clone(),
        stream_position: i64::try_from(event.stream_position).expect("position"),
        event_type: event.event_type.clone(),
        occurred_at: 1,
        run_id: event.run_id.clone(),
        turn_step_id: event.turn_step_id.clone(),
        payload: to_text(event).expect("encode event"),
        schema_version: 1,
    }
}

fn convert_change(change: &MessageChange) -> ReadModelChange {
    match change {
        MessageChange::Put {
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
        MessageChange::Delete { kind, key } => ReadModelChange::Delete {
            kind: kind.clone(),
            key: key.clone(),
        },
    }
}

fn action_record(
    request: &raktar_messages::ActionRequest,
) -> ActionRecord {
    ActionRecord {
        action_id: request.action_id.clone(),
        command_id: request.command_id.clone(),
        thread_id: request.thread_id.clone(),
        kind: request.kind.clone(),
        request_body: write(&request.request_body, VALUE_VERSION).expect("encode action"),
        status: ActionStatus::Pending,
        attempt_count: 0,
        available_at: NOW_MS,
        owner: None,
        created_at: NOW_MS,
        updated_at: NOW_MS,
        completed_at: None,
        last_error: None,
    }
}

fn commit_events(
    store: &mut Store,
    command_id: &str,
    command_name: &str,
    target_kind: TargetKind,
    target: &str,
    target_stream: &str,
    events: &[Event],
    changes: &[MessageChange],
    actions: Vec<ActionRecord>,
) {
    let request = CommitRequest {
        command_id: command_id.to_string(),
        target_kind,
        target: target.to_string(),
        target_stream: target_stream.to_string(),
        command_name: command_name.to_string(),
        accepted_at: 1,
        status: CommandStatus::Accepted,
        error: None,
        reply_text: None,
        events: events.iter().map(new_event).collect(),
        read_model_changes: changes.iter().map(convert_change).collect(),
        queued_actions: actions,
    };
    store.commit(request).expect("commit seed");
}

fn apply_events(state: DecisionState, events: &[Event]) -> DecisionState {
    let mut next = state;
    for event in events {
        next = apply(next, event).expect("apply seed event");
    }
    next
}

fn seed_begun_start(store: &mut Store, identity: &str, run_counter: &str) -> ActionRecord {
    let mut state = DecisionState::default();
    let project = decide(
        &state,
        &Command::CreateProject(CreateProject {
            command_id: "cmd-project".to_string(),
            event_id: "evt-project".to_string(),
            stream: format!("project:{PROJECT_ID}"),
            occurred_at: TIME.to_string(),
            project_id: PROJECT_ID.to_string(),
            title: "Project".to_string(),
            workspace_root: "/work/project".to_string(),
        }),
    )
    .expect("create project");
    commit_events(
        store,
        "cmd-project",
        "project-create",
        TargetKind::Project,
        PROJECT_ID,
        &format!("project:{PROJECT_ID}"),
        &project.events,
        &project.read_model_changes,
        Vec::new(),
    );
    state = apply_events(state, &project.events);

    let provider = record_provider_check(
        &state,
        &RecordProviderCheck {
            command_id: "cmd-provider".to_string(),
            event_id: "evt-provider".to_string(),
            stream: format!("environment:{identity}"),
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
    commit_events(
        store,
        "cmd-provider",
        "provider-record-check",
        TargetKind::Project,
        identity,
        &format!("environment:{identity}"),
        std::slice::from_ref(&provider.event),
        std::slice::from_ref(&provider.read_model_change),
        Vec::new(),
    );
    state = apply_events(state, std::slice::from_ref(&provider.event));

    let settings = decide_save_local_agent_settings(
        &state,
        &SaveLocalAgentSettings {
            command_id: "cmd-settings".to_string(),
            event_id: "evt-settings".to_string(),
            stream: format!("environment:{identity}"),
            occurred_at: TIME.to_string(),
            provider_id: LOCAL_PROVIDER_ID.to_string(),
            settings: agent_settings(
                &fake_agent_path(),
                &args(&[
                    "--turn-script",
                    "end-turn",
                    "--run-counter",
                    run_counter,
                ]),
            ),
        },
    )
    .expect("save settings");
    commit_events(
        store,
        "cmd-settings",
        "local-agent-settings-update",
        TargetKind::Project,
        identity,
        &format!("environment:{identity}"),
        std::slice::from_ref(&settings.event),
        std::slice::from_ref(&settings.read_model_change),
        Vec::new(),
    );
    state = apply_events(state, std::slice::from_ref(&settings.event));

    let thread = decide(
        &state,
        &Command::CreateThread(CreateThread {
            command_id: "cmd-thread".to_string(),
            event_id: "evt-thread".to_string(),
            occurred_at: TIME.to_string(),
            thread_id: THREAD_ID.to_string(),
            project_id: PROJECT_ID.to_string(),
            title: "Thread".to_string(),
            provider: LOCAL_PROVIDER_ID.to_string(),
            model: "default".to_string(),
            permission_mode: PERMISSION_MODE_UNRESTRICTED.to_string(),
            work_style: WORK_STYLE_NORMAL.to_string(),
        }),
    )
    .expect("create thread");
    commit_events(
        store,
        "cmd-thread",
        "create-thread",
        TargetKind::Thread,
        THREAD_ID,
        &thread_stream(THREAD_ID),
        &thread.events,
        &thread.read_model_changes,
        Vec::new(),
    );
    state = apply_events(state, &thread.events);

    let sent = decide_send_message(
        &state,
        &SendMessage {
            command_id: "cmd-send".to_string(),
            event_id: "evt-send".to_string(),
            occurred_at: TIME.to_string(),
            thread_id: THREAD_ID.to_string(),
            message_id: MESSAGE_ID.to_string(),
            text: "Hello".to_string(),
            delivery: DeliveryChoice::Automatic,
            run_id: RUN_ID.to_string(),
            attempt_id: ATTEMPT_ID.to_string(),
        },
    )
    .expect("send message");
    let mut begun = action_record(&sent.queued_actions[0]);
    begun.status = ActionStatus::Running;
    begun.owner = Some("old-worker".to_string());
    begun.attempt_count = 1;
    commit_events(
        store,
        "cmd-send",
        "send-message",
        TargetKind::Thread,
        THREAD_ID,
        &thread_stream(THREAD_ID),
        &sent.events,
        &sent.read_model_changes,
        vec![begun.clone()],
    );
    begun
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a13_b30_b105_begun_start_action_at_startup_is_not_sent_again_and_ends_clearly() {
    let home = TempHome::new("turn-recovery");
    let identity = load_or_create_environment_identity(&home.path).expect("identity");
    let path = state_home::database_path(&home.path);
    let run_counter = home.path.join("runs-recovery.txt");
    let run_counter_text = run_counter.to_string_lossy().into_owned();
    let begun = {
        let mut store = Store::open(&path).expect("open seed store");
        let begun = seed_begun_start(&mut store, &identity, &run_counter_text);
        drop(store);
        begun
    };
    let store = Store::open(&path).expect("reopen store");
    let mut system = CommandSystem::start_with_provider(store, identity, fast_config())
        .expect("start system");
    let handle = system.handle();
    let state = handle.decision_state().await.expect("decision state");
    let run = state.run(RUN_ID).expect("run");
    assert_eq!(run.status, THREAD_STATUS_FAILED);
    let attempt = state.attempt(ATTEMPT_ID).expect("attempt");
    assert_eq!(attempt.status, THREAD_STATUS_FAILED);
    assert_eq!(
        state.thread(THREAD_ID).expect("thread").status,
        THREAD_STATUS_FAILED
    );
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    let store = Store::open(&path).expect("read store");
    let actions = store.actions().expect("actions");
    let action = actions
        .iter()
        .find(|action| action.action_id == begun.action_id)
        .expect("start action");
    assert_eq!(action.status, ActionStatus::Cancelled);
    assert_eq!(action.attempt_count, 1);
    assert_eq!(
        action.last_error.as_deref(),
        Some(PROCESS_ENDED_REASON)
    );
    let events = store
        .read_events(&EventFilter::default())
        .expect("events");
    let count = events.len();
    drop(store);
    let counter = log_lines(std::path::Path::new(&run_counter_text)).len();
    assert_eq!(counter, 0);
    let state = handle.decision_state().await.expect("decision state");
    assert_eq!(state.run(RUN_ID).expect("run").status, THREAD_STATUS_FAILED);
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    let store = Store::open(&path).expect("read store again");
    assert_eq!(
        store
            .read_events(&EventFilter::default())
            .expect("events")
            .len(),
        count
    );
    assert_eq!(
        store
            .action(&begun.action_id)
            .expect("read action")
            .expect("action")
            .status,
        ActionStatus::Cancelled
    );
    drop(state);
    system.shutdown().await;
}
