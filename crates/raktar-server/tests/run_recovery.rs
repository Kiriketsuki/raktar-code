mod common;
mod provider_worker_support;
mod turn_support;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::{TempHome, WAIT_TIMEOUT};
use provider_worker_support::{agent_settings, args, fake_agent_path, fast_config};
use raktar_core::{
    ACTIVITY_ITEM_RECORD_KIND, ACTIVITY_ITEM_TYPE_NOTICE, ATTEMPT_STATUS_CANCELLED,
    ApprovalRequestPending, Command, CreateProject, CreateThread, DecisionState, DeliveryChoice,
    LOCAL_PROVIDER_ID, NOTICE_MARK_WARNING, PERMISSION_MODE_UNRESTRICTED, PROCESS_ENDED_REASON,
    ProviderCheckResult, RESTART_NOTICE_TEXT, RecordProviderCheck, SendMessage,
    THREAD_STATUS_CANCELLED, THREAD_STATUS_QUEUED, THREAD_STATUS_RUNNING, TurnStarted,
    WORK_STYLE_NORMAL, apply, decide, decide_approval_request_pending, decide_send_message,
    decide_turn_started, record_provider_check, thread_stream,
};
use raktar_messages::{
    ActivityItemRecord, Event, ReadModelChange as MessageChange, Value, record_field, to_text,
};
use raktar_server::command_task::{CommandSystem, CreateThreadInput, SettingsSaveOutcome};
use raktar_server::follow_up_task::FollowUpConfig;
use raktar_server::identity::load_or_create_environment_identity;
use raktar_server::state_home;
use raktar_server::thread_parts::{ThreadProjection, thread_projection};
use raktar_store::{
    ActionRecord, ActionStatus, CommandStatus, CommitRequest, NewEvent,
    ReadModelChange as StoreReadModelChange, Store, TargetKind,
};

const PROJECT_ID: &str = "project-1";
const THREAD_ID: &str = "thread-1";
const THREAD_2: &str = "thread-2";
const TIME: &str = "2027-01-01T00:00:00Z";
const NOW_MS: i64 = 1_800_000_000_000;
const WORKSPACE_FOLDER: &str = "workspace";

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

fn convert_change(change: &MessageChange) -> StoreReadModelChange {
    match change {
        MessageChange::Put {
            kind,
            key,
            record_text,
            thread_id,
            place,
        } => StoreReadModelChange::Put {
            kind: kind.clone(),
            key: key.clone(),
            record_text: record_text.clone(),
            thread_id: thread_id.clone(),
            place: place.map(|value| i64::try_from(value).expect("place")),
        },
        MessageChange::Delete { kind, key } => StoreReadModelChange::Delete {
            kind: kind.clone(),
            key: key.clone(),
        },
    }
}

fn action_record(request: &raktar_messages::ActionRequest) -> ActionRecord {
    ActionRecord {
        action_id: request.action_id.clone(),
        command_id: request.command_id.clone(),
        thread_id: request.thread_id.clone(),
        kind: request.kind.clone(),
        request_body: raktar_messages::write(&request.request_body, raktar_messages::VALUE_VERSION)
            .expect("encode action"),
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

fn seed_recovery_state(store: &mut Store, identity: &str) {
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
    state = seed_thread(store, state, THREAD_ID, "cmd-thread-1", "evt-thread-1");
    let sent = decide_send_message(
        &state,
        &SendMessage {
            command_id: "cmd-send-1".to_string(),
            event_id: "evt-send-1".to_string(),
            occurred_at: TIME.to_string(),
            thread_id: THREAD_ID.to_string(),
            message_id: "message-1".to_string(),
            text: "First message".to_string(),
            delivery: DeliveryChoice::Automatic,
            run_id: "run-1".to_string(),
            attempt_id: "attempt-1".to_string(),
            message_id_exists: false,
            open_items: Vec::new(),
        },
    )
    .expect("send first message");
    commit_events(
        store,
        "cmd-send-1",
        "send-message",
        TargetKind::Thread,
        THREAD_ID,
        &thread_stream(THREAD_ID),
        &sent.events,
        &sent.read_model_changes,
        Vec::new(),
    );
    state = apply_events(state, &sent.events);
    let started = decide_turn_started(
        &state,
        &TurnStarted {
            command_id: "cmd-start-1".to_string(),
            event_id: "evt-start-1".to_string(),
            occurred_at: TIME.to_string(),
            run_id: "run-1".to_string(),
            attempt_id: "attempt-1".to_string(),
            provider_conversation_id: Some("conversation-1".to_string()),
            steer_attempt_id: None,
            open_items: Vec::new(),
        },
    )
    .expect("turn started");
    commit_events(
        store,
        "cmd-start-1",
        "turn.started",
        TargetKind::Thread,
        THREAD_ID,
        &thread_stream(THREAD_ID),
        &started.events,
        &started.read_model_changes,
        Vec::new(),
    );
    state = apply_events(state, &started.events);
    let pending = decide_approval_request_pending(
        &state,
        &ApprovalRequestPending {
            command_id: "cmd-pending".to_string(),
            event_id: "evt-pending".to_string(),
            occurred_at: TIME.to_string(),
            run_id: "run-1".to_string(),
            request_id: "request-1".to_string(),
            kind: "command".to_string(),
            detail: "Run the tests".to_string(),
            paths_unknown: false,
            reason: None,
            tool_item_id: None,
        },
    )
    .expect("pending request");
    commit_events(
        store,
        "cmd-pending",
        "approval.request.pending",
        TargetKind::Thread,
        THREAD_ID,
        &thread_stream(THREAD_ID),
        &pending.events,
        &pending.read_model_changes,
        Vec::new(),
    );
    state = apply_events(state, &pending.events);
    let queued = decide_send_message(
        &state,
        &SendMessage {
            command_id: "cmd-send-2".to_string(),
            event_id: "evt-send-2".to_string(),
            occurred_at: TIME.to_string(),
            thread_id: THREAD_ID.to_string(),
            message_id: "message-2".to_string(),
            text: "Queued message".to_string(),
            delivery: DeliveryChoice::Queue,
            run_id: "run-2".to_string(),
            attempt_id: "attempt-2".to_string(),
            message_id_exists: false,
            open_items: Vec::new(),
        },
    )
    .expect("queued message");
    commit_events(
        store,
        "cmd-send-2",
        "send-message",
        TargetKind::Thread,
        THREAD_ID,
        &thread_stream(THREAD_ID),
        &queued.events,
        &queued.read_model_changes,
        Vec::new(),
    );
    let state = apply_events(state, &queued.events);
    let state = seed_thread(store, state, THREAD_2, "cmd-thread-2", "evt-thread-2");
    let starting = decide_send_message(
        &state,
        &SendMessage {
            command_id: "cmd-send-3".to_string(),
            event_id: "evt-send-3".to_string(),
            occurred_at: TIME.to_string(),
            thread_id: THREAD_2.to_string(),
            message_id: "message-3".to_string(),
            text: "Starting message".to_string(),
            delivery: DeliveryChoice::Automatic,
            run_id: "run-3".to_string(),
            attempt_id: "attempt-3".to_string(),
            message_id_exists: false,
            open_items: Vec::new(),
        },
    )
    .expect("starting message");
    let actions = starting
        .queued_actions
        .iter()
        .map(action_record)
        .collect::<Vec<_>>();
    commit_events(
        store,
        "cmd-send-3",
        "send-message",
        TargetKind::Thread,
        THREAD_2,
        &thread_stream(THREAD_2),
        &starting.events,
        &starting.read_model_changes,
        actions,
    );
}

fn seed_thread(
    store: &mut Store,
    state: DecisionState,
    thread_id: &str,
    command_id: &str,
    event_id: &str,
) -> DecisionState {
    let thread = decide(
        &state,
        &Command::CreateThread(CreateThread {
            command_id: command_id.to_string(),
            event_id: event_id.to_string(),
            occurred_at: TIME.to_string(),
            thread_id: thread_id.to_string(),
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
        command_id,
        "create-thread",
        TargetKind::Thread,
        thread_id,
        &thread_stream(thread_id),
        &thread.events,
        &thread.read_model_changes,
        Vec::new(),
    );
    apply_events(state, &thread.events)
}

fn body_field(item: &ActivityItemRecord, name: &str) -> Option<String> {
    match record_field(&item.body, name) {
        Ok(Value::Text(text)) => Some(text.clone()),
        _ => None,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a9_b34_b35_b36_e16_restart_recovery_expires_request_holds_queue_and_requeues_start() {
    let home = TempHome::new("run-recovery-a9");
    let identity = load_or_create_environment_identity(&home.path).expect("identity");
    let path = state_home::database_path(&home.path);
    {
        let mut store = Store::open(&path).expect("open seed store");
        seed_recovery_state(&mut store, &identity);
    }
    let store = Store::open(&path).expect("reopen store");
    let mut system = CommandSystem::start(store, identity.clone()).expect("start system");
    let handle = system.handle();
    let state = handle.decision_state().await.expect("decision state");
    let run = state.run("run-1").expect("run 1");
    assert_eq!(run.status, THREAD_STATUS_CANCELLED);
    assert!(run.completed_at.is_some());
    let attempt = state.attempt("attempt-1").expect("attempt 1");
    assert_eq!(attempt.status, ATTEMPT_STATUS_CANCELLED);
    let queued = state.run("run-2").expect("run 2");
    assert_eq!(queued.status, THREAD_STATUS_QUEUED);
    assert!(queued.on_hold);
    assert_eq!(
        queued.queued_message.as_ref().expect("queued message").text,
        "Queued message"
    );
    assert_eq!(state.pending_request_count(THREAD_ID), 0);
    assert!(state.pending_request_mark(THREAD_ID).is_none());
    let requeued = state.run("run-3").expect("run 3");
    assert_eq!(requeued.status, THREAD_STATUS_QUEUED);
    assert!(requeued.on_hold);
    let queued_message = requeued.queued_message.as_ref().expect("requeued message");
    assert_eq!(queued_message.message_id, "message-3");
    assert_eq!(queued_message.text, "Starting message");
    let read_store = Store::open(&path).expect("read store");
    let actions = read_store.actions().expect("actions");
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0].action_id, "turn-start:attempt-3");
    assert_eq!(actions[0].status, ActionStatus::Cancelled);
    assert_eq!(actions[0].last_error.as_deref(), Some(PROCESS_ENDED_REASON));
    assert!(
        read_store
            .read_model_row(ACTIVITY_ITEM_RECORD_KIND, "message-3")
            .expect("item row")
            .is_some()
    );
    let projection = thread_projection(&system.store_handle(), THREAD_ID)
        .await
        .expect("projection")
        .expect("thread");
    assert!(projection.pending_requests.is_empty());
    let notices: Vec<&ActivityItemRecord> = projection
        .items
        .iter()
        .filter(|item| {
            item.run_id.as_deref() == Some("run-1") && item.item_type == ACTIVITY_ITEM_TYPE_NOTICE
        })
        .collect();
    assert_eq!(notices.len(), 1);
    assert_eq!(
        body_field(notices[0], "text").as_deref(),
        Some(RESTART_NOTICE_TEXT)
    );
    assert_eq!(
        body_field(notices[0], "mark").as_deref(),
        Some(NOTICE_MARK_WARNING)
    );
    let run_one_last = projection
        .items
        .iter()
        .filter(|item| item.run_id.as_deref() == Some("run-1"))
        .max_by_key(|item| item.ordinal)
        .expect("run 1 item");
    assert_eq!(run_one_last.item_id, notices[0].item_id);
    let projection_2 = thread_projection(&system.store_handle(), THREAD_2)
        .await
        .expect("projection 2")
        .expect("thread 2");
    assert_eq!(projection_2.runs[0].status, THREAD_STATUS_QUEUED);
    assert!(projection_2.runs[0].on_hold);
    assert!(
        projection_2
            .items
            .iter()
            .all(|item| item.item_id != "message-3")
    );
    drop(read_store);
    drop(handle);
    system.shutdown().await;
    let store = Store::open(&path).expect("reopen again");
    let mut restarted = CommandSystem::start(store, identity).expect("restart system");
    let projection_again = thread_projection(&restarted.store_handle(), THREAD_ID)
        .await
        .expect("projection again")
        .expect("thread again");
    assert_eq!(
        projection_again
            .items
            .iter()
            .filter(|item| {
                item.run_id.as_deref() == Some("run-1")
                    && item.item_type == ACTIVITY_ITEM_TYPE_NOTICE
            })
            .count(),
        1
    );
    restarted.shutdown().await;
}

struct ServerCase {
    home: TempHome,
    workspace: PathBuf,
    identity: String,
}

impl ServerCase {
    fn new(name: &str) -> Self {
        let home = TempHome::new(name);
        let workspace = home.path.join(WORKSPACE_FOLDER);
        std::fs::create_dir_all(&workspace).expect("create workspace");
        let identity = load_or_create_environment_identity(&home.path).expect("identity");
        Self {
            home,
            workspace,
            identity,
        }
    }
}

struct RunningServer {
    system: CommandSystem,
}

async fn start_server(case: &ServerCase) -> RunningServer {
    let store = Store::open(state_home::database_path(&case.home.path)).expect("open store");
    let mut system = CommandSystem::start_with_follow_up(
        store,
        case.identity.clone(),
        FollowUpConfig::default(),
    )
    .expect("start system");
    system.start_provider_workers(fast_config());
    RunningServer { system }
}

async fn save_agent(server: &RunningServer, command_id: &str) {
    let settings = agent_settings(&fake_agent_path(), &args(&["--turn-script", "wait-cancel"]));
    let outcome = server
        .system
        .handle()
        .save_local_agent_settings(command_id, settings)
        .await
        .expect("save agent settings");
    assert!(matches!(outcome, SettingsSaveOutcome::Saved(_)));
}

async fn seed_ready(server: &RunningServer, workspace: &Path) {
    let handle = server.system.handle();
    handle
        .record_provider_check(RecordProviderCheck {
            command_id: "cmd-provider".to_string(),
            event_id: "evt-provider".to_string(),
            stream: String::new(),
            occurred_at: TIME.to_string(),
            provider_id: LOCAL_PROVIDER_ID.to_string(),
            checked_at: TIME.to_string(),
            result: ProviderCheckResult::CheckSuccess {
                agent_version: None,
                models: None,
            },
        })
        .await
        .expect("provider check");
    let root = workspace.to_string_lossy().into_owned();
    handle
        .create_project("cmd-project", PROJECT_ID, "Project", &root, false)
        .await
        .expect("create project");
    handle
        .create_thread(CreateThreadInput {
            command_id: "cmd-thread",
            thread_id: Some(THREAD_ID),
            project_id: PROJECT_ID,
            title: "Thread",
            provider: LOCAL_PROVIDER_ID,
            model: "default",
            permission_mode: PERMISSION_MODE_UNRESTRICTED,
            work_style: WORK_STYLE_NORMAL,
        })
        .await
        .expect("create thread");
}

async fn projection_of(server: &RunningServer, thread_id: &str) -> ThreadProjection {
    thread_projection(&server.system.store_handle(), thread_id)
        .await
        .expect("projection")
        .expect("thread")
}

async fn wait_run_status(
    server: &RunningServer,
    thread_id: &str,
    run_id: &str,
    status: &str,
) -> ThreadProjection {
    let deadline = Instant::now() + WAIT_TIMEOUT;
    loop {
        let projection = projection_of(server, thread_id).await;
        if projection
            .runs
            .iter()
            .any(|run| run.run_id == run_id && run.status == status)
        {
            return projection;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for run status {status}"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

async fn start_running_turn(case: &ServerCase, server: &RunningServer) -> String {
    save_agent(server, "cmd-agent").await;
    seed_ready(server, &case.workspace).await;
    let handle = server.system.handle();
    let run_id = turn_support::send_run_id(
        &handle,
        "cmd-send-1",
        THREAD_ID,
        "message-1",
        "Run one turn",
        DeliveryChoice::Automatic,
    )
    .await;
    wait_run_status(server, THREAD_ID, &run_id, THREAD_STATUS_RUNNING).await;
    run_id
}

async fn assert_recovered(server: &RunningServer, run_id: &str) {
    let projection = projection_of(server, THREAD_ID).await;
    let run = projection
        .runs
        .iter()
        .find(|run| run.run_id == run_id)
        .expect("run row");
    assert_eq!(run.status, THREAD_STATUS_CANCELLED);
    assert!(run.completed_at.is_some());
    let attempt = projection
        .attempts
        .iter()
        .find(|attempt| attempt.run_id == run_id)
        .expect("attempt row");
    assert_eq!(attempt.status, ATTEMPT_STATUS_CANCELLED);
    let notices: Vec<&ActivityItemRecord> = projection
        .items
        .iter()
        .filter(|item| {
            item.run_id.as_deref() == Some(run_id) && item.item_type == ACTIVITY_ITEM_TYPE_NOTICE
        })
        .collect();
    assert_eq!(notices.len(), 1);
    assert_eq!(
        body_field(notices[0], "text").as_deref(),
        Some(RESTART_NOTICE_TEXT)
    );
    let last = projection
        .items
        .iter()
        .filter(|item| item.run_id.as_deref() == Some(run_id))
        .max_by_key(|item| item.ordinal)
        .expect("run item");
    assert_eq!(last.item_id, notices[0].item_id);
    let handle = server.system.handle();
    let reply = turn_support::send_run_id(
        &handle,
        "cmd-send-next",
        THREAD_ID,
        "message-next",
        "Next message",
        DeliveryChoice::Automatic,
    )
    .await;
    wait_run_status(server, THREAD_ID, &reply, THREAD_STATUS_RUNNING).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b121_orderly_stop_cancels_run_adds_one_notice_and_thread_takes_new_message() {
    let case = ServerCase::new("run-recovery-orderly");
    let run_id = {
        let mut server = start_server(&case).await;
        let run_id = start_running_turn(&case, &server).await;
        server.system.shutdown().await;
        run_id
    };
    {
        let mut server = start_server(&case).await;
        assert_recovered(&server, &run_id).await;
        server.system.shutdown().await;
    }
    {
        let mut server = start_server(&case).await;
        let projection = projection_of(&server, THREAD_ID).await;
        assert_eq!(
            projection
                .items
                .iter()
                .filter(|item| {
                    item.run_id.as_deref() == Some(run_id.as_str())
                        && item.item_type == ACTIVITY_ITEM_TYPE_NOTICE
                })
                .count(),
            1
        );
        let handle = server.system.handle();
        let reply = turn_support::send_run_id(
            &handle,
            "cmd-send-after",
            THREAD_ID,
            "message-after",
            "Another message",
            DeliveryChoice::Automatic,
        )
        .await;
        wait_run_status(&server, THREAD_ID, &reply, THREAD_STATUS_RUNNING).await;
        server.system.shutdown().await;
    }
}

#[test]
fn a33_forced_end_cancels_run_adds_one_notice_and_thread_takes_new_message() {
    let case = ServerCase::new("run-recovery-forced");
    let run_id = {
        let runtime = build_runtime();
        let run_id = runtime.block_on(async {
            let server = start_server(&case).await;
            let run_id = start_running_turn(&case, &server).await;
            // Keep the handles leaked so runtime shutdown is the forced end.
            std::mem::forget(server);
            run_id
        });
        runtime.shutdown_background();
        std::thread::sleep(Duration::from_millis(100));
        run_id
    };
    let runtime = build_runtime();
    runtime.block_on(async {
        let mut server = start_server(&case).await;
        assert_recovered(&server, &run_id).await;
        server.system.shutdown().await;
    });
    let runtime = build_runtime();
    runtime.block_on(async {
        let mut server = start_server(&case).await;
        let projection = projection_of(&server, THREAD_ID).await;
        assert_eq!(
            projection
                .items
                .iter()
                .filter(|item| {
                    item.run_id.as_deref() == Some(run_id.as_str())
                        && item.item_type == ACTIVITY_ITEM_TYPE_NOTICE
                })
                .count(),
            1
        );
        server.system.shutdown().await;
    });
}

fn build_runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("build runtime")
}
