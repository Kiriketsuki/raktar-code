use raktar_core::{
    ApprovalRequestEndReason, ApprovalRequestEnded, ApprovalRequestPending, Command, CoreError,
    CreateProject, CreateThread, CreateThreadWithFirstMessage, DecisionState, DeliveryChoice,
    LOCAL_PROVIDER_ID, PERMISSION_MODE_UNRESTRICTED, ProviderCheckResult, RecordProviderCheck,
    RunDecision, RunError, RunReply, SendMessage, StopThread, TurnEndState, TurnEnded,
    TurnStartFailed, TurnStarted, WORK_STYLE_NORMAL, WorkspaceReady, apply, decide,
    decide_activity_item_changed, decide_approval_request_ended, decide_approval_request_pending,
    decide_create_thread_with_first_message, decide_send_message, decide_stop_thread,
    decide_turn_ended, decide_turn_start_failed, decide_turn_started, decide_workspace_ready,
    read_run_record, rebuild, record_provider_check,
};
use raktar_messages::{
    ActivityItemChanged, ActivityItemRecord, FromValue, ReadModelChange, RunRecord, ThreadRecord,
    to_text,
};

const TIME: &str = "2026-12-21T16:00:00Z";
const TIME_2: &str = "2026-12-21T17:00:00Z";
const TIME_3: &str = "2026-12-21T18:00:00Z";
const PROVIDER: &str = LOCAL_PROVIDER_ID;
const MODEL: &str = "default";
const PROJECT_ID: &str = "project-1";
const THREAD_ID: &str = "thread-1";
const RUN_ID: &str = "run-1";
const ATTEMPT_ID: &str = "attempt-1";
const MESSAGE_ID: &str = "message-1";

mod activity;
mod catalog_summary;
mod create_first_message;
mod delete_open_items;
mod emergency_stop;
mod item_order;
mod pending_request;
mod queue;
mod queued_messages;
mod rebuild;
mod recovery;
mod retire;
mod runs;
mod send_message;
mod small_state;
mod steer;
mod steer_cases;
mod steer_edits;
mod stop;
mod thread_status;
mod turn_start;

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

fn ready_state() -> DecisionState {
    let state = base_state();
    let input = RecordProviderCheck {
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
    let decision = record_provider_check(&state, &input).expect("record provider check");
    apply(state, &decision.event).expect("apply provider")
}

fn idle_thread_state() -> DecisionState {
    let state = ready_state();
    let command = Command::CreateThread(CreateThread {
        command_id: "cmd-thread".to_string(),
        event_id: "evt-thread".to_string(),
        occurred_at: TIME.to_string(),
        thread_id: THREAD_ID.to_string(),
        project_id: PROJECT_ID.to_string(),
        title: "Thread".to_string(),
        provider: PROVIDER.to_string(),
        model: MODEL.to_string(),
        permission_mode: PERMISSION_MODE_UNRESTRICTED.to_string(),
        work_style: WORK_STYLE_NORMAL.to_string(),
    });
    let decision = decide(&state, &command).expect("create thread");
    let mut next = state;
    for event in &decision.events {
        next = apply(next, event).expect("apply thread");
    }
    next
}

fn create_first_message_command(
    command_id: &str,
    event_id: &str,
    thread_id: &str,
) -> CreateThreadWithFirstMessage {
    CreateThreadWithFirstMessage {
        command_id: command_id.to_string(),
        event_id: event_id.to_string(),
        occurred_at: TIME.to_string(),
        thread_id: thread_id.to_string(),
        project_id: PROJECT_ID.to_string(),
        title: "First thread".to_string(),
        provider: PROVIDER.to_string(),
        model: MODEL.to_string(),
        permission_mode: PERMISSION_MODE_UNRESTRICTED.to_string(),
        work_style: WORK_STYLE_NORMAL.to_string(),
        message_id: MESSAGE_ID.to_string(),
        message_text: "Hello world".to_string(),
        run_id: RUN_ID.to_string(),
        attempt_id: ATTEMPT_ID.to_string(),
        message_id_exists: false,
    }
}

fn create_first_message_state(thread_id: &str) -> DecisionState {
    let state = ready_state();
    let command = create_first_message_command("cmd-first", "evt-first", thread_id);
    let decision =
        decide_create_thread_with_first_message(&state, &command).expect("first message");
    apply_run(state, &decision)
}

fn send_command(
    command_id: &str,
    run_id: &str,
    attempt_id: &str,
    delivery: DeliveryChoice,
) -> SendMessage {
    SendMessage {
        command_id: command_id.to_string(),
        event_id: format!("evt-{command_id}"),
        occurred_at: TIME_2.to_string(),
        thread_id: THREAD_ID.to_string(),
        message_id: format!("message-{run_id}"),
        text: format!("Text for {run_id}"),
        delivery,
        run_id: run_id.to_string(),
        attempt_id: attempt_id.to_string(),
        message_id_exists: false,
        open_items: Vec::new(),
    }
}

fn send_message_state(
    state: DecisionState,
    command_id: &str,
    run_id: &str,
    delivery: DeliveryChoice,
) -> (DecisionState, RunDecision) {
    let attempt_id = if run_id == RUN_ID {
        ATTEMPT_ID.to_string()
    } else {
        format!("attempt-{run_id}")
    };
    let command = send_command(command_id, run_id, &attempt_id, delivery);
    let decision = decide_send_message(&state, &command).expect("send message");
    let next = apply_run(state, &decision);
    (next, decision)
}

fn recorded_base_state() -> (DecisionState, Vec<String>) {
    let mut state = DecisionState::default();
    let mut texts = Vec::new();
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
        texts.push(to_text(event).expect("encode project event"));
    }
    let input = RecordProviderCheck {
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
    let decision = record_provider_check(&state, &input).expect("record provider check");
    state = apply(state, &decision.event).expect("apply provider event");
    texts.push(to_text(&decision.event).expect("encode provider event"));
    (state, texts)
}

fn apply_run(state: DecisionState, decision: &RunDecision) -> DecisionState {
    let mut next = state;
    for event in &decision.events {
        next = apply(next, event).expect("apply run event");
    }
    next
}

fn collect_item_events(decision: &RunDecision, items: &mut Vec<ActivityItemRecord>) {
    for event in &decision.events {
        if event.event_type == raktar_core::ACTIVITY_ITEM_CHANGED_EVENT {
            let payload =
                ActivityItemChanged::from_value(event.payload.clone()).expect("item payload");
            items.push(payload.item);
        }
    }
}

fn sorted_items(mut items: Vec<ActivityItemRecord>) -> Vec<ActivityItemRecord> {
    items.sort_by_key(|item| item.ordinal);
    items
}

fn apply_run_recorded(
    state: DecisionState,
    decision: &RunDecision,
    texts: &mut Vec<String>,
) -> DecisionState {
    let mut next = state;
    for event in &decision.events {
        next = apply(next, event).expect("apply run event");
        texts.push(to_text(event).expect("encode event"));
    }
    next
}

fn workspace_ready(
    state: DecisionState,
    command_id: &str,
    run_id: &str,
) -> (DecisionState, RunDecision) {
    let input = WorkspaceReady {
        command_id: command_id.to_string(),
        event_id: format!("evt-{command_id}"),
        occurred_at: TIME_2.to_string(),
        run_id: run_id.to_string(),
    };
    let decision = decide_workspace_ready(&state, &input).expect("workspace ready");
    let next = apply_run(state, &decision);
    (next, decision)
}

fn turn_started(
    state: DecisionState,
    command_id: &str,
    run_id: &str,
    attempt_id: &str,
) -> (DecisionState, RunDecision) {
    let input = TurnStarted {
        command_id: command_id.to_string(),
        event_id: format!("evt-{command_id}"),
        occurred_at: TIME_2.to_string(),
        run_id: run_id.to_string(),
        attempt_id: attempt_id.to_string(),
        provider_conversation_id: Some("conversation-1".to_string()),
        steer_attempt_id: None,
        open_items: Vec::new(),
    };
    let decision = decide_turn_started(&state, &input).expect("turn started");
    let next = apply_run(state, &decision);
    (next, decision)
}

fn turn_ended(
    state: DecisionState,
    command_id: &str,
    run_id: &str,
    attempt_id: &str,
    end_state: TurnEndState,
) -> (DecisionState, RunDecision) {
    let input = TurnEnded {
        command_id: command_id.to_string(),
        event_id: format!("evt-{command_id}"),
        occurred_at: TIME_3.to_string(),
        run_id: run_id.to_string(),
        attempt_id: attempt_id.to_string(),
        state: end_state,
    };
    let decision = decide_turn_ended(&state, &input).expect("turn ended");
    let next = apply_run(state, &decision);
    (next, decision)
}

fn running_state() -> DecisionState {
    let state = create_first_message_state(THREAD_ID);
    let (state, _) = workspace_ready(state, "cmd-ready", RUN_ID);
    let (state, _) = turn_started(state, "cmd-start", RUN_ID, ATTEMPT_ID);
    state
}

fn stop_command(command_id: &str, occurred_at: &str) -> StopThread {
    StopThread {
        command_id: command_id.to_string(),
        event_id: format!("evt-{command_id}"),
        occurred_at: occurred_at.to_string(),
        thread_id: THREAD_ID.to_string(),
    }
}

fn pending_command(
    command_id: &str,
    run_id: &str,
    request_id: &str,
    created_at: &str,
) -> ApprovalRequestPending {
    ApprovalRequestPending {
        command_id: command_id.to_string(),
        event_id: format!("evt-{command_id}"),
        occurred_at: created_at.to_string(),
        run_id: run_id.to_string(),
        request_id: request_id.to_string(),
        kind: "command".to_string(),
        detail: "Run the tests".to_string(),
        paths_unknown: false,
        reason: None,
        tool_item_id: None,
    }
}

fn ended_command(
    command_id: &str,
    request_id: &str,
    reason: ApprovalRequestEndReason,
) -> ApprovalRequestEnded {
    ApprovalRequestEnded {
        command_id: command_id.to_string(),
        event_id: format!("evt-{command_id}"),
        occurred_at: TIME_3.to_string(),
        thread_id: THREAD_ID.to_string(),
        request_id: request_id.to_string(),
        reason,
        previous_row: None,
    }
}

fn read_model_text(changes: &[ReadModelChange], kind: &str, key: &str) -> Option<String> {
    changes.iter().find_map(|change| match change {
        ReadModelChange::Put {
            kind: change_kind,
            key: change_key,
            record_text,
            ..
        } if change_kind == kind && change_key == key => Some(record_text.clone()),
        _ => None,
    })
}

fn read_model_placement(
    changes: &[ReadModelChange],
    kind: &str,
    key: &str,
) -> Option<(Option<String>, Option<u64>)> {
    changes.iter().find_map(|change| match change {
        ReadModelChange::Put {
            kind: change_kind,
            key: change_key,
            thread_id,
            place,
            ..
        } if change_kind == kind && change_key == key => Some((thread_id.clone(), *place)),
        _ => None,
    })
}

fn thread_from_changes(changes: &[ReadModelChange]) -> Option<ThreadRecord> {
    let text = read_model_text(changes, raktar_core::THREAD_RECORD_KIND, THREAD_ID)?;
    raktar_messages::from_text(&text).ok()
}

fn run_from_changes(changes: &[ReadModelChange], run_id: &str) -> Option<RunRecord> {
    let text = read_model_text(changes, raktar_core::RUN_RECORD_KIND, run_id)?;
    read_run_record(&text).ok()
}

fn thread_status(state: &DecisionState) -> String {
    state
        .thread(THREAD_ID)
        .map(|thread| thread.status.clone())
        .expect("thread exists")
}
