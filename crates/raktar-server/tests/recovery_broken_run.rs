mod common;

use std::io;
use std::sync::{Mutex, OnceLock};

use common::TempHome;
use raktar_core::{
    ACTIVITY_ITEM_RECORD_KIND, ACTIVITY_ITEM_TYPE_NOTICE, ATTEMPT_STATUS_CANCELLED,
    ApprovalRequestPending, Command, CreateProject, CreateThread, DecisionState, DeliveryChoice,
    LOCAL_PROVIDER_ID, PERMISSION_MODE_UNRESTRICTED, PROCESS_ENDED_REASON, ProviderCheckResult,
    RESTART_NOTICE_TEXT, RecordProviderCheck, SendMessage, THREAD_STATUS_CANCELLED, TurnStarted,
    WORK_STYLE_NORMAL, apply, decide, decide_approval_request_pending, decide_send_message,
    decide_turn_started, record_provider_check, thread_stream,
};
use raktar_messages::{
    ActivityItemRecord, Event, ReadModelChange as MessageChange, VALUE_VERSION, Value,
    record_field, to_text, write,
};
use raktar_server::command_task::CommandSystem;
use raktar_server::identity::load_or_create_environment_identity;
use raktar_server::state_home;
use raktar_server::thread_parts::thread_projection;
use raktar_store::{
    ActionRecord, ActionStatus, CommandStatus, CommitRequest, NewEvent,
    ReadModelChange as StoreReadModelChange, Store, TargetKind,
};
use tracing_subscriber::fmt::MakeWriter;

const PROJECT_ID: &str = "project-1";
const BROKEN_THREAD: &str = "thread-broken";
const HEALTHY_THREAD: &str = "thread-healthy";
const BROKEN_RUN: &str = "run-broken";
const BROKEN_ATTEMPT: &str = "attempt-broken";
const BROKEN_MESSAGE: &str = "message-broken";
const BROKEN_TEXT: &str = "Secret broken message";
const HEALTHY_RUN: &str = "run-healthy";
const HEALTHY_ATTEMPT: &str = "attempt-healthy";
const TIME: &str = "2027-01-01T00:00:00Z";
const NOW_MS: i64 = 1_800_000_000_000;
const RECOVERY_LOG_EVENT: &str = "startup_start_run_without_message";

static CAPTURED_LOGS: Mutex<String> = Mutex::new(String::new());
static CAPTURE_INIT: OnceLock<()> = OnceLock::new();

#[derive(Clone, Copy)]
struct CaptureWriter;

impl<'a> MakeWriter<'a> for CaptureWriter {
    type Writer = CaptureWriter;

    fn make_writer(&'a self) -> Self::Writer {
        CaptureWriter
    }
}

impl io::Write for CaptureWriter {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        let text = String::from_utf8_lossy(buffer);
        match CAPTURED_LOGS.lock() {
            Ok(mut logs) => logs.push_str(&text),
            Err(poisoned) => poisoned.into_inner().push_str(&text),
        }
        Ok(buffer.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn install_log_capture() {
    CAPTURE_INIT.get_or_init(|| {
        let subscriber = tracing_subscriber::fmt()
            .json()
            .flatten_event(true)
            .with_current_span(false)
            .with_span_list(false)
            .with_target(false)
            .with_ansi(false)
            .with_writer(CaptureWriter)
            .finish();
        let _ = tracing::subscriber::set_global_default(subscriber);
    });
}

fn clear_logs() {
    match CAPTURED_LOGS.lock() {
        Ok(mut logs) => logs.clear(),
        Err(poisoned) => poisoned.into_inner().clear(),
    }
}

fn captured_logs() -> String {
    match CAPTURED_LOGS.lock() {
        Ok(logs) => logs.clone(),
        Err(poisoned) => poisoned.into_inner().clone(),
    }
}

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

fn add_thread(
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

fn seed(store: &mut Store, identity: &str) {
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
    state = add_thread(
        store,
        state,
        BROKEN_THREAD,
        "cmd-thread-broken",
        "evt-thread-broken",
    );
    let broken = decide_send_message(
        &state,
        &SendMessage {
            command_id: "cmd-send-broken".to_string(),
            event_id: "evt-send-broken".to_string(),
            occurred_at: TIME.to_string(),
            thread_id: BROKEN_THREAD.to_string(),
            message_id: BROKEN_MESSAGE.to_string(),
            text: BROKEN_TEXT.to_string(),
            delivery: DeliveryChoice::Automatic,
            run_id: BROKEN_RUN.to_string(),
            attempt_id: BROKEN_ATTEMPT.to_string(),
            message_id_exists: false,
            open_items: Vec::new(),
        },
    )
    .expect("broken starting run");
    let broken_changes: Vec<MessageChange> = broken
        .read_model_changes
        .iter()
        .filter(|change| {
            let change = *change;
            !matches!(
                change,
                MessageChange::Put { kind, key, .. }
                    if kind == ACTIVITY_ITEM_RECORD_KIND && key == BROKEN_MESSAGE
            )
        })
        .cloned()
        .collect();
    let actions: Vec<ActionRecord> = broken.queued_actions.iter().map(action_record).collect();
    commit_events(
        store,
        "cmd-send-broken",
        "send-message",
        TargetKind::Thread,
        BROKEN_THREAD,
        &thread_stream(BROKEN_THREAD),
        &broken.events,
        &broken_changes,
        actions,
    );
    state = apply_events(state, &broken.events);
    state = add_thread(
        store,
        state,
        HEALTHY_THREAD,
        "cmd-thread-healthy",
        "evt-thread-healthy",
    );
    let sent = decide_send_message(
        &state,
        &SendMessage {
            command_id: "cmd-send-healthy".to_string(),
            event_id: "evt-send-healthy".to_string(),
            occurred_at: TIME.to_string(),
            thread_id: HEALTHY_THREAD.to_string(),
            message_id: "message-healthy".to_string(),
            text: "Healthy message".to_string(),
            delivery: DeliveryChoice::Automatic,
            run_id: HEALTHY_RUN.to_string(),
            attempt_id: HEALTHY_ATTEMPT.to_string(),
            message_id_exists: false,
            open_items: Vec::new(),
        },
    )
    .expect("healthy send");
    commit_events(
        store,
        "cmd-send-healthy",
        "send-message",
        TargetKind::Thread,
        HEALTHY_THREAD,
        &thread_stream(HEALTHY_THREAD),
        &sent.events,
        &sent.read_model_changes,
        Vec::new(),
    );
    state = apply_events(state, &sent.events);
    let started = decide_turn_started(
        &state,
        &TurnStarted {
            command_id: "cmd-start-healthy".to_string(),
            event_id: "evt-start-healthy".to_string(),
            occurred_at: TIME.to_string(),
            run_id: HEALTHY_RUN.to_string(),
            attempt_id: HEALTHY_ATTEMPT.to_string(),
            provider_conversation_id: Some("conversation-healthy".to_string()),
            steer_attempt_id: None,
            open_items: Vec::new(),
        },
    )
    .expect("healthy turn started");
    commit_events(
        store,
        "cmd-start-healthy",
        "turn.started",
        TargetKind::Thread,
        HEALTHY_THREAD,
        &thread_stream(HEALTHY_THREAD),
        &started.events,
        &started.read_model_changes,
        Vec::new(),
    );
    state = apply_events(state, &started.events);
    let pending = decide_approval_request_pending(
        &state,
        &ApprovalRequestPending {
            command_id: "cmd-pending-healthy".to_string(),
            event_id: "evt-pending-healthy".to_string(),
            occurred_at: TIME.to_string(),
            run_id: HEALTHY_RUN.to_string(),
            request_id: "request-healthy".to_string(),
            kind: "command".to_string(),
            detail: String::new(),
            paths_unknown: false,
            reason: None,
            tool_item_id: None,
        },
    )
    .expect("healthy pending request");
    commit_events(
        store,
        "cmd-pending-healthy",
        "approval.request.pending",
        TargetKind::Thread,
        HEALTHY_THREAD,
        &thread_stream(HEALTHY_THREAD),
        &pending.events,
        &pending.read_model_changes,
        Vec::new(),
    );
}

fn body_field(item: &ActivityItemRecord, name: &str) -> Option<String> {
    match record_field(&item.body, name) {
        Ok(Value::Text(text)) => Some(text.clone()),
        _ => None,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b34_b35_b120_missing_message_row_cancels_one_run_and_other_thread_recovers() {
    install_log_capture();
    clear_logs();
    let home = TempHome::new("recovery-broken-run");
    let identity = load_or_create_environment_identity(&home.path).expect("identity");
    let path = state_home::database_path(&home.path);
    {
        let mut store = Store::open(&path).expect("open seed store");
        seed(&mut store, &identity);
    }
    let store = Store::open(&path).expect("reopen store");
    let mut system =
        CommandSystem::start(store, identity).expect("server starts with one broken run");
    let handle = system.handle();
    let state = handle.decision_state().await.expect("decision state");
    let broken = state.run(BROKEN_RUN).expect("broken run");
    assert_eq!(broken.status, THREAD_STATUS_CANCELLED);
    assert!(broken.completed_at.is_some());
    assert!(broken.queued_message.is_none());
    assert_eq!(
        state
            .attempt(BROKEN_ATTEMPT)
            .expect("broken attempt")
            .status,
        ATTEMPT_STATUS_CANCELLED
    );
    let healthy = state.run(HEALTHY_RUN).expect("healthy run");
    assert_eq!(healthy.status, THREAD_STATUS_CANCELLED);
    assert_eq!(
        state
            .attempt(HEALTHY_ATTEMPT)
            .expect("healthy attempt")
            .status,
        ATTEMPT_STATUS_CANCELLED
    );
    assert_eq!(state.pending_request_count(HEALTHY_THREAD), 0);
    assert!(state.pending_request_mark(HEALTHY_THREAD).is_none());
    let broken_projection = thread_projection(&system.store_handle(), BROKEN_THREAD)
        .await
        .expect("broken projection")
        .expect("broken thread");
    assert_eq!(broken_projection.items.len(), 1);
    let broken_notice = &broken_projection.items[0];
    assert_eq!(broken_notice.run_id.as_deref(), Some(BROKEN_RUN));
    assert_eq!(broken_notice.item_type, ACTIVITY_ITEM_TYPE_NOTICE);
    assert_eq!(
        body_field(broken_notice, "text").as_deref(),
        Some(RESTART_NOTICE_TEXT)
    );
    let healthy_projection = thread_projection(&system.store_handle(), HEALTHY_THREAD)
        .await
        .expect("healthy projection")
        .expect("healthy thread");
    assert!(healthy_projection.pending_requests.is_empty());
    let healthy_notices: Vec<&ActivityItemRecord> = healthy_projection
        .items
        .iter()
        .filter(|item| {
            item.run_id.as_deref() == Some(HEALTHY_RUN)
                && item.item_type == ACTIVITY_ITEM_TYPE_NOTICE
        })
        .collect();
    assert_eq!(healthy_notices.len(), 1);
    let healthy_last = healthy_projection
        .items
        .iter()
        .filter(|item| item.run_id.as_deref() == Some(HEALTHY_RUN))
        .max_by_key(|item| item.ordinal)
        .expect("healthy item");
    assert_eq!(healthy_last.item_id, healthy_notices[0].item_id);
    let read_store = Store::open(&path).expect("read store");
    let actions = read_store.actions().expect("actions");
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0].action_id, "turn-start:attempt-broken");
    assert_eq!(actions[0].status, ActionStatus::Cancelled);
    assert_eq!(actions[0].last_error.as_deref(), Some(PROCESS_ENDED_REASON));
    let logs = captured_logs();
    let line = logs
        .lines()
        .find(|line| line.contains(RECOVERY_LOG_EVENT))
        .expect("recovery log line");
    assert!(line.contains(BROKEN_RUN), "log line: {line}");
    assert!(!logs.contains(BROKEN_TEXT), "message text reached a log");
    drop(read_store);
    drop(handle);
    system.shutdown().await;
}
