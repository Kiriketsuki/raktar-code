use raktar_core::{
    ATTEMPT_CREATED_EVENT, ATTEMPT_REASON_INITIAL, ATTEMPT_STATUS_PENDING, Command, CreateProject,
    CreateThread, DecisionState, FIRST_ATTEMPT_ORDINAL, FIRST_RUN_ORDINAL, LOCAL_PROVIDER_ID,
    MESSAGE_MAKER_USER, PERMISSION_MODE_UNRESTRICTED, ProviderCheckResult, RUN_CREATED_EVENT,
    RUN_UPDATED_EVENT, RecordProviderCheck, RunReply, StopThread, THREAD_STATUS_QUEUED,
    WORK_STYLE_NORMAL, apply, decide, decide_stop_thread, record_provider_check, thread_stream,
};
use raktar_messages::{AttemptRecord, Event, QueuedMessage, RunRecord, ToValue};

const TIME_CREATE: &str = "2026-12-21T16:00:00Z";
const TIME_QUEUE: &str = "2026-12-21T17:00:00Z";
const TIME_STOP: &str = "2026-12-21T18:00:00Z";
const PROJECT_ID: &str = "project-1";
const WORKSPACE_ROOT: &str = "/work/project";
const THREAD_ID: &str = "thread-1";
const MODEL: &str = "default";
const QUEUED_RUN_PLAIN: &str = "run-queued-plain";
const QUEUED_RUN_STEER: &str = "run-queued-steer";
const QUEUED_ATTEMPT_PLAIN: &str = "attempt-queued-plain";
const QUEUED_ATTEMPT_STEER: &str = "attempt-queued-steer";
const QUEUED_MSG_PLAIN: &str = "message-queued-plain";
const QUEUED_MSG_STEER: &str = "message-queued-steer";

const EXPECTED_HOLD_EVENTS: usize = 2;

struct QueuedRunSpec<'a> {
    run_id: &'a str,
    attempt_id: &'a str,
    message_id: &'a str,
    ordinal: u64,
    steer_when_running: bool,
}

fn ready_project_state() -> DecisionState {
    let state = DecisionState::default();
    let project = Command::CreateProject(CreateProject {
        command_id: "cmd-project".to_string(),
        event_id: "evt-project".to_string(),
        stream: format!("project:{PROJECT_ID}"),
        occurred_at: TIME_CREATE.to_string(),
        project_id: PROJECT_ID.to_string(),
        title: "Project".to_string(),
        workspace_root: WORKSPACE_ROOT.to_string(),
    });
    let project_decision = decide(&state, &project).expect("create project");
    let state = apply(state, &project_decision.events[0]).expect("apply project");
    let check = RecordProviderCheck {
        command_id: "cmd-provider".to_string(),
        event_id: "evt-provider".to_string(),
        stream: "environment:env-1".to_string(),
        occurred_at: TIME_CREATE.to_string(),
        provider_id: LOCAL_PROVIDER_ID.to_string(),
        checked_at: TIME_CREATE.to_string(),
        result: ProviderCheckResult::CheckSuccess {
            agent_version: None,
            models: None,
        },
    };
    let check_decision = record_provider_check(&state, &check).expect("record provider check");
    apply(state, &check_decision.event).expect("apply provider")
}

fn idle_thread_state() -> (DecisionState, u64) {
    let state = ready_project_state();
    let thread = Command::CreateThread(CreateThread {
        command_id: "cmd-thread".to_string(),
        event_id: "evt-thread".to_string(),
        occurred_at: TIME_CREATE.to_string(),
        thread_id: THREAD_ID.to_string(),
        project_id: PROJECT_ID.to_string(),
        title: "Thread".to_string(),
        provider: LOCAL_PROVIDER_ID.to_string(),
        model: MODEL.to_string(),
        permission_mode: PERMISSION_MODE_UNRESTRICTED.to_string(),
        work_style: WORK_STYLE_NORMAL.to_string(),
    });
    let thread_decision = decide(&state, &thread).expect("create thread");
    let mut next = state;
    for event in &thread_decision.events {
        next = apply(next, event).expect("apply thread");
    }
    let last_position = thread_decision
        .events
        .last()
        .map(|event| event.stream_position)
        .unwrap_or(0);
    (next, last_position)
}

fn thread_event(
    event_id: &str,
    stream_position: u64,
    event_type: &str,
    run_id: &str,
    payload: raktar_messages::Value,
) -> Event {
    Event {
        event_sequence: 0,
        event_id: event_id.to_string(),
        command_id: Some("cmd-seed-queue".to_string()),
        stream: thread_stream(THREAD_ID),
        stream_position,
        event_type: event_type.to_string(),
        occurred_at: TIME_QUEUE.to_string(),
        run_id: Some(run_id.to_string()),
        turn_step_id: None,
        payload,
    }
}

fn queued_run_record(spec: &QueuedRunSpec<'_>) -> RunRecord {
    RunRecord {
        run_id: spec.run_id.to_string(),
        thread_id: THREAD_ID.to_string(),
        ordinal: spec.ordinal,
        user_message_id: spec.message_id.to_string(),
        status: THREAD_STATUS_QUEUED.to_string(),
        current_attempt: Some(spec.attempt_id.to_string()),
        provider: LOCAL_PROVIDER_ID.to_string(),
        model: MODEL.to_string(),
        requested_at: TIME_QUEUE.to_string(),
        started_at: None,
        completed_at: None,
        on_hold: false,
        steer_when_running: spec.steer_when_running,
        stop_requested_at: None,
        queued_message: Some(QueuedMessage {
            message_id: spec.message_id.to_string(),
            maker: MESSAGE_MAKER_USER.to_string(),
            text: "Wait until released".to_string(),
            created_at: TIME_QUEUE.to_string(),
        }),
    }
}

fn add_unheld_queued_run(
    state: DecisionState,
    last_position: u64,
    spec: &QueuedRunSpec<'_>,
) -> (DecisionState, u64) {
    let run = queued_run_record(spec);
    let attempt = AttemptRecord {
        attempt_id: spec.attempt_id.to_string(),
        run_id: spec.run_id.to_string(),
        ordinal: FIRST_ATTEMPT_ORDINAL,
        status: ATTEMPT_STATUS_PENDING.to_string(),
        reason: ATTEMPT_REASON_INITIAL.to_string(),
        provider_conversation_id: String::new(),
        started_at: None,
        completed_at: None,
    };
    let run_pos = last_position + 1;
    let attempt_pos = run_pos + 1;
    let run_event = thread_event(
        &format!("evt-{}", spec.run_id),
        run_pos,
        RUN_CREATED_EVENT,
        spec.run_id,
        run.to_value(),
    );
    let attempt_event = thread_event(
        &format!("evt-{}", spec.attempt_id),
        attempt_pos,
        ATTEMPT_CREATED_EVENT,
        spec.run_id,
        attempt.to_value(),
    );
    let state = apply(state, &run_event).expect("apply queued run");
    let state = apply(state, &attempt_event).expect("apply queued attempt");
    (state, attempt_pos)
}

fn state_with_unheld_queued_runs_only() -> DecisionState {
    let (state, position) = idle_thread_state();
    let plain = QueuedRunSpec {
        run_id: QUEUED_RUN_PLAIN,
        attempt_id: QUEUED_ATTEMPT_PLAIN,
        message_id: QUEUED_MSG_PLAIN,
        ordinal: FIRST_RUN_ORDINAL,
        steer_when_running: false,
    };
    let steer = QueuedRunSpec {
        run_id: QUEUED_RUN_STEER,
        attempt_id: QUEUED_ATTEMPT_STEER,
        message_id: QUEUED_MSG_STEER,
        ordinal: FIRST_RUN_ORDINAL + 1,
        steer_when_running: true,
    };
    let (state, position) = add_unheld_queued_run(state, position, &plain);
    let (state, _) = add_unheld_queued_run(state, position, &steer);
    state
}

fn assert_held_queued_run(state: &DecisionState, run_id: &str) {
    let run = state.run(run_id).expect("queued run exists");
    assert_eq!(run.status, THREAD_STATUS_QUEUED);
    assert!(run.on_hold, "queued run must be placed on hold");
    assert!(
        !run.steer_when_running,
        "queued run must clear steer_when_running"
    );
}

// Spec 13 A5: stop with no in-flight run still holds unheld queued runs.
#[test]
fn spec13_a5_09_stop_without_in_flight_run_holds_unheld_queued_runs() {
    let state = state_with_unheld_queued_runs_only();
    assert!(
        state
            .thread_runs(THREAD_ID)
            .iter()
            .all(|run| run.status == THREAD_STATUS_QUEUED && !run.on_hold)
    );
    let command = StopThread {
        command_id: "cmd-stop".to_string(),
        event_id: "evt-stop".to_string(),
        occurred_at: TIME_STOP.to_string(),
        thread_id: THREAD_ID.to_string(),
    };
    let decision = decide_stop_thread(&state, &command).expect("stop thread");
    assert_eq!(decision.reply, RunReply::ThreadStopped { run_id: None });
    assert!(decision.queued_actions.is_empty());
    assert!(decision.cancelled_action_ids.is_empty());
    assert_eq!(decision.events.len(), EXPECTED_HOLD_EVENTS);
    assert!(
        decision
            .events
            .iter()
            .all(|event| event.event_type == RUN_UPDATED_EVENT)
    );
    let mut next = state;
    for event in &decision.events {
        next = apply(next, event).expect("apply stop event");
    }
    assert_held_queued_run(&next, QUEUED_RUN_PLAIN);
    assert_held_queued_run(&next, QUEUED_RUN_STEER);
}
