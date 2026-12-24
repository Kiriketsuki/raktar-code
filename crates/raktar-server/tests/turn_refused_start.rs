mod common;
mod provider_worker_support;
mod turn_support;

use std::fs;
use std::path::Path;

use common::TempHome;
use provider_worker_support::{
    WorkerRig, agent_settings, args, fake_agent_path, fast_config, next_event, stop_rig,
    turn_request,
};
use raktar_core::{
    Command, CreateProject, CreateThread, DecisionState, DeliveryChoice, LOCAL_PROVIDER_ID,
    PERMISSION_MODE_UNRESTRICTED, ProviderCheckResult, RecordProviderCheck, SaveLocalAgentSettings,
    SendMessage, StopThread, THREAD_STATUS_INTERRUPTED, WORK_STYLE_NORMAL, apply, decide,
    decide_save_local_agent_settings, decide_send_message, decide_stop_thread,
    record_provider_check, thread_stream,
};
use raktar_messages::{
    Event, LocalAgentSettings, PermissionMode, ReadModelChange as MessageChange, TurnStartReply,
    WorkStyle, to_text,
};
use raktar_server::command_task::CommandSystem;
use raktar_server::identity::load_or_create_environment_identity;
use raktar_server::provider_worker::{ProviderEvent, ProviderTurnStatus};
use raktar_server::state_home;
use raktar_store::{
    ActionRecord, CommandStatus, CommitRequest, NewEvent, ReadModelChange, Store, TargetKind,
};

const PROJECT_ID: &str = "project-1";
const THREAD_ID: &str = "thread-1";
const RUN_ID: &str = "run-thread-1";
const ATTEMPT_ID: &str = "attempt-thread-1";
const MESSAGE_ID: &str = "message-1";
const TIME: &str = "2027-01-01T00:00:00Z";
const WORKSPACE_FOLDER: &str = "workspace";
const REQUEST_LOG_NAME: &str = "requests-refused-start.txt";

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

#[allow(clippy::too_many_arguments)]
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

fn seed_interrupted_run(
    path: &Path,
    identity: &str,
    workspace_root: &str,
    settings: LocalAgentSettings,
) {
    let mut store = Store::open(path).expect("open seed store");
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
            workspace_root: workspace_root.to_string(),
        }),
    )
    .expect("create project");
    commit_events(
        &mut store,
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
        &mut store,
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

    let saved = decide_save_local_agent_settings(
        &state,
        &SaveLocalAgentSettings {
            command_id: "cmd-settings".to_string(),
            event_id: "evt-settings".to_string(),
            stream: format!("environment:{identity}"),
            occurred_at: TIME.to_string(),
            provider_id: LOCAL_PROVIDER_ID.to_string(),
            settings,
        },
    )
    .expect("save settings");
    commit_events(
        &mut store,
        "cmd-settings",
        "local-agent-settings-update",
        TargetKind::Project,
        identity,
        &format!("environment:{identity}"),
        std::slice::from_ref(&saved.event),
        std::slice::from_ref(&saved.read_model_change),
        Vec::new(),
    );
    state = apply_events(state, std::slice::from_ref(&saved.event));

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
        &mut store,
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
            message_id_exists: false,
            open_items: Vec::new(),
        },
    )
    .expect("send message");
    commit_events(
        &mut store,
        "cmd-send",
        "send-message",
        TargetKind::Thread,
        THREAD_ID,
        &thread_stream(THREAD_ID),
        &sent.events,
        &sent.read_model_changes,
        Vec::new(),
    );
    state = apply_events(state, &sent.events);

    let stopped = decide_stop_thread(
        &state,
        &StopThread {
            command_id: "cmd-stop".to_string(),
            event_id: "evt-stop".to_string(),
            occurred_at: TIME.to_string(),
            thread_id: THREAD_ID.to_string(),
        },
    )
    .expect("stop thread");
    commit_events(
        &mut store,
        "cmd-stop",
        "stop-thread",
        TargetKind::Thread,
        THREAD_ID,
        &thread_stream(THREAD_ID),
        &stopped.events,
        &stopped.read_model_changes,
        Vec::new(),
    );
}

async fn start_interrupted_rig(name: &str) -> (WorkerRig, String) {
    let home = TempHome::new(name);
    let workspace = home.path.join(WORKSPACE_FOLDER);
    fs::create_dir_all(&workspace).expect("create workspace");
    let identity = load_or_create_environment_identity(&home.path).expect("identity");
    let request_log = home.path.join(REQUEST_LOG_NAME);
    let log_text = request_log.to_string_lossy().into_owned();
    let settings = agent_settings(
        &fake_agent_path(),
        &args(&["--turn-script", "wait-cancel", "--request-log", &log_text]),
    );
    let workspace_text = workspace.to_string_lossy().into_owned();
    seed_interrupted_run(
        &state_home::database_path(&home.path),
        &identity,
        &workspace_text,
        settings,
    );
    let store = Store::open(state_home::database_path(&home.path)).expect("reopen store");
    let mut system =
        CommandSystem::start_with_provider(store, identity, fast_config()).expect("start system");
    let workers = system.start_provider_workers(fast_config());
    let rig = WorkerRig {
        home,
        system,
        workers,
        workspace,
    };
    (rig, log_text)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b127_interrupted_run_refuses_turn_start_and_cancels_agent() {
    let (rig, request_log) = start_interrupted_rig("turn-refused-start").await;
    let before = turn_support::projection_of(&rig, THREAD_ID)
        .await
        .expect("projection");
    let run = before
        .runs
        .iter()
        .find(|run| run.run_id == RUN_ID)
        .expect("run row");
    assert_eq!(run.status, THREAD_STATUS_INTERRUPTED);
    let item_count = before.items.len();
    assert_eq!(item_count, 1);
    let mut events = rig.workers.subscribe();
    let request = turn_request(
        THREAD_ID,
        &rig.workspace,
        PermissionMode::AskFirst,
        WorkStyle::Normal,
    );
    let reply = rig.workers.start_turn(request).await;
    match reply {
        TurnStartReply::Failed { error } => assert_eq!(error.tag, "interrupted"),
        other => panic!("refused start must fail: {other:?}"),
    }
    let mut saw_activity = false;
    loop {
        let event = next_event(&mut events, |event| {
            matches!(
                event,
                ProviderEvent::Activity { .. } | ProviderEvent::TurnEnded { .. }
            )
        })
        .await;
        match event {
            ProviderEvent::Activity { .. } => saw_activity = true,
            ProviderEvent::TurnEnded { status, .. } => {
                assert_eq!(status, ProviderTurnStatus::Interrupted);
                break;
            }
            _ => {}
        }
        assert!(!saw_activity, "no activity may follow a refused turn start");
    }
    assert!(!saw_activity);
    assert!(turn_support::has_log_line(&request_log, "session/prompt"));
    assert!(turn_support::has_log_line(&request_log, "session/cancel"));
    let after = turn_support::projection_of(&rig, THREAD_ID)
        .await
        .expect("projection");
    assert_eq!(after.items.len(), item_count);
    let run = after
        .runs
        .iter()
        .find(|run| run.run_id == RUN_ID)
        .expect("run row");
    assert_eq!(run.status, THREAD_STATUS_INTERRUPTED);
    stop_rig(rig).await;
}
