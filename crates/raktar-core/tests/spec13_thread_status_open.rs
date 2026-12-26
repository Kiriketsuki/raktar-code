use raktar_core::{
    Command, CreateProject, CreateThread, DecisionState, DeliveryChoice, LOCAL_PROVIDER_ID,
    PERMISSION_MODE_UNRESTRICTED, ProviderCheckResult, RecordProviderCheck, RemoveQueuedMessage,
    SendMessage, StopThread, THREAD_STATUS_CANCELLED, THREAD_STATUS_COMPLETED,
    THREAD_STATUS_FAILED, THREAD_STATUS_PREPARING, THREAD_STATUS_QUEUED, THREAD_STATUS_RUNNING,
    TurnEndState, TurnEnded, TurnStarted, WORK_STYLE_NORMAL, apply, decide,
    decide_remove_queued_message, decide_send_message, decide_stop_thread, decide_turn_ended,
    decide_turn_started, presented_run, record_provider_check, thread_status_from_runs,
};
use raktar_messages::{Event, RunRecord};

const PROJECT_ID: &str = "project-1";
const THREAD_ID: &str = "thread-1";
const RUN_ONE: &str = "run-1";
const RUN_TWO: &str = "run-2";
const ATTEMPT_ONE: &str = "attempt-1";
const ATTEMPT_TWO: &str = "attempt-2";
const MODEL: &str = "default";
const TIME_1: &str = "2026-12-21T16:00:00Z";
const TIME_2: &str = "2026-12-21T17:00:00Z";
const TIME_3: &str = "2026-12-21T18:00:00Z";
const WORKSPACE_ROOT: &str = "/work/project";

fn run_record(
    ordinal: u64,
    status: &str,
    held: bool,
    started_at: Option<&str>,
    completed_at: Option<&str>,
) -> RunRecord {
    RunRecord {
        run_id: format!("run-{ordinal}"),
        thread_id: THREAD_ID.to_string(),
        ordinal,
        user_message_id: format!("message-{ordinal}"),
        status: status.to_string(),
        current_attempt: None,
        provider: LOCAL_PROVIDER_ID.to_string(),
        model: MODEL.to_string(),
        requested_at: TIME_1.to_string(),
        started_at: started_at.map(str::to_string),
        completed_at: completed_at.map(str::to_string),
        on_hold: held,
        steer_when_running: false,
        stop_requested_at: None,
        queued_message: None,
    }
}

fn apply_all(mut state: DecisionState, events: &[Event]) -> DecisionState {
    for event in events {
        state = apply(state, event).expect("apply event");
    }
    state
}

fn thread_state() -> DecisionState {
    let project = Command::CreateProject(CreateProject {
        command_id: "cmd-project".to_string(),
        event_id: "evt-project".to_string(),
        stream: format!("project:{PROJECT_ID}"),
        occurred_at: TIME_1.to_string(),
        project_id: PROJECT_ID.to_string(),
        title: "Project".to_string(),
        workspace_root: WORKSPACE_ROOT.to_string(),
    });
    let state = DecisionState::default();
    let project_decision = decide(&state, &project).expect("create project");
    let state = apply_all(state, &project_decision.events);
    let check = RecordProviderCheck {
        command_id: "cmd-provider".to_string(),
        event_id: "evt-provider".to_string(),
        stream: "environment:env-1".to_string(),
        occurred_at: TIME_1.to_string(),
        provider_id: LOCAL_PROVIDER_ID.to_string(),
        checked_at: TIME_1.to_string(),
        result: ProviderCheckResult::CheckSuccess {
            agent_version: None,
            models: None,
        },
    };
    let check_decision = record_provider_check(&state, &check).expect("provider check");
    let state = apply(state, &check_decision.event).expect("apply provider check");
    let thread = Command::CreateThread(CreateThread {
        command_id: "cmd-thread".to_string(),
        event_id: "evt-thread".to_string(),
        occurred_at: TIME_1.to_string(),
        thread_id: THREAD_ID.to_string(),
        project_id: PROJECT_ID.to_string(),
        title: "Thread".to_string(),
        provider: LOCAL_PROVIDER_ID.to_string(),
        model: MODEL.to_string(),
        permission_mode: PERMISSION_MODE_UNRESTRICTED.to_string(),
        work_style: WORK_STYLE_NORMAL.to_string(),
    });
    let thread_decision = decide(&state, &thread).expect("create thread");
    apply_all(state, &thread_decision.events)
}

fn send_run(
    state: DecisionState,
    command_id: &str,
    run_id: &str,
    attempt_id: &str,
    delivery: DeliveryChoice,
    occurred_at: &str,
) -> DecisionState {
    let command = SendMessage {
        command_id: command_id.to_string(),
        event_id: format!("evt-{command_id}"),
        occurred_at: occurred_at.to_string(),
        thread_id: THREAD_ID.to_string(),
        message_id: format!("msg-{run_id}"),
        text: "Hello".to_string(),
        delivery,
        run_id: run_id.to_string(),
        attempt_id: attempt_id.to_string(),
        message_id_exists: false,
        open_items: Vec::new(),
    };
    let decision = decide_send_message(&state, &command).expect("send message");
    apply_all(state, &decision.events)
}

fn running_thread_state() -> DecisionState {
    let state = send_run(
        thread_state(),
        "cmd-send-1",
        RUN_ONE,
        ATTEMPT_ONE,
        DeliveryChoice::Automatic,
        TIME_1,
    );
    let started = TurnStarted {
        command_id: "cmd-start".to_string(),
        event_id: "evt-start".to_string(),
        occurred_at: TIME_1.to_string(),
        run_id: RUN_ONE.to_string(),
        attempt_id: ATTEMPT_ONE.to_string(),
        provider_conversation_id: None,
        steer_attempt_id: None,
        open_items: Vec::new(),
    };
    let started_decision = decide_turn_started(&state, &started).expect("turn started");
    apply_all(state, &started_decision.events)
}

fn remove_queued_run(state: DecisionState, run_id: &str, occurred_at: &str) -> DecisionState {
    let command = RemoveQueuedMessage {
        command_id: format!("cmd-remove-{run_id}"),
        event_id: format!("evt-remove-{run_id}"),
        occurred_at: occurred_at.to_string(),
        thread_id: THREAD_ID.to_string(),
        run_id: run_id.to_string(),
    };
    let decision = decide_remove_queued_message(&state, &command).expect("remove queued run");
    apply_all(state, &decision.events)
}

#[test]
// Spec 13 A3, B2, B3: a cancelled run that started is never outlived.
fn spec13_a3_cancelled_started_run_is_not_outlived_by_earlier_run() {
    let running_earlier = run_record(1, THREAD_STATUS_RUNNING, false, Some(TIME_1), None);
    let cancelled_started = run_record(
        2,
        THREAD_STATUS_CANCELLED,
        false,
        Some(TIME_1),
        Some(TIME_2),
    );
    let runs_vs_running = vec![running_earlier, cancelled_started.clone()];
    assert_eq!(
        presented_run(&runs_vs_running).map(|run| run.run_id.as_str()),
        Some(RUN_TWO)
    );
    assert_eq!(
        thread_status_from_runs(&runs_vs_running),
        THREAD_STATUS_CANCELLED
    );

    let completed_later = run_record(
        1,
        THREAD_STATUS_COMPLETED,
        false,
        Some(TIME_1),
        Some(TIME_3),
    );
    let runs_vs_completed = vec![completed_later, cancelled_started];
    assert_eq!(
        presented_run(&runs_vs_completed).map(|run| run.run_id.as_str()),
        Some(RUN_TWO)
    );
    assert_eq!(
        thread_status_from_runs(&runs_vs_completed),
        THREAD_STATUS_CANCELLED
    );
}

#[test]
// Spec 13 A3, B2, B3, E4: removing a queued run keeps an earlier running run.
fn spec13_a3_removed_queued_run_keeps_earlier_running_status() {
    let queued = send_run(
        running_thread_state(),
        "cmd-send-2",
        RUN_TWO,
        ATTEMPT_TWO,
        DeliveryChoice::Queue,
        TIME_1,
    );
    let after_remove = remove_queued_run(queued, RUN_TWO, TIME_2);
    let runs: Vec<RunRecord> = after_remove.runs().cloned().collect();
    let removed = runs
        .iter()
        .find(|run| run.run_id == RUN_TWO)
        .expect("removed run");
    assert_eq!(removed.status, THREAD_STATUS_CANCELLED);
    assert_eq!(removed.started_at, None);
    assert_eq!(
        presented_run(&runs).map(|run| run.run_id.as_str()),
        Some(RUN_ONE)
    );
    assert_eq!(
        after_remove.thread(THREAD_ID).expect("thread").status,
        THREAD_STATUS_RUNNING
    );
}

#[test]
// Spec 13 A3, B2, B3, E4: an earlier run ended at or after removal outlives it.
fn spec13_a3_removed_queued_run_keeps_earlier_run_ended_later() {
    let removed = run_record(2, THREAD_STATUS_CANCELLED, false, None, Some(TIME_2));
    for (status, ended_at) in [
        (THREAD_STATUS_COMPLETED, TIME_3),
        (THREAD_STATUS_FAILED, TIME_3),
        (THREAD_STATUS_COMPLETED, TIME_2),
    ] {
        let earlier = run_record(1, status, false, Some(TIME_1), Some(ended_at));
        let runs = vec![earlier, removed.clone()];
        assert_eq!(
            presented_run(&runs).map(|run| run.run_id.as_str()),
            Some(RUN_ONE)
        );
        assert_eq!(thread_status_from_runs(&runs), status);
    }
}

fn stop_and_interrupt_run_one(state: DecisionState) -> DecisionState {
    let stop = StopThread {
        command_id: "cmd-stop-1".to_string(),
        event_id: "evt-stop-1".to_string(),
        occurred_at: TIME_1.to_string(),
        thread_id: THREAD_ID.to_string(),
    };
    let stop_decision = decide_stop_thread(&state, &stop).expect("stop thread");
    let stopped = apply_all(state, &stop_decision.events);
    let ended = TurnEnded {
        command_id: "cmd-end-1".to_string(),
        event_id: "evt-end-1".to_string(),
        occurred_at: TIME_1.to_string(),
        run_id: RUN_ONE.to_string(),
        attempt_id: ATTEMPT_ONE.to_string(),
        state: TurnEndState::Interrupted,
    };
    let end_decision = decide_turn_ended(&stopped, &ended).expect("end run one");
    apply_all(stopped, &end_decision.events)
}

#[test]
// Spec 13 A3, B2, B3: removing a queued run after an earlier end shows cancelled.
fn spec13_a3_removed_queued_run_becomes_cancelled_when_earlier_ended_before() {
    let queued = send_run(
        running_thread_state(),
        "cmd-send-2",
        RUN_TWO,
        ATTEMPT_TWO,
        DeliveryChoice::Queue,
        TIME_1,
    );
    let finished = stop_and_interrupt_run_one(queued);
    let after_remove = remove_queued_run(finished, RUN_TWO, TIME_2);
    assert_eq!(
        after_remove.thread(THREAD_ID).expect("thread").status,
        THREAD_STATUS_CANCELLED
    );

    let completed_earlier = run_record(
        1,
        THREAD_STATUS_COMPLETED,
        false,
        Some(TIME_1),
        Some(TIME_1),
    );
    let removed = run_record(2, THREAD_STATUS_CANCELLED, false, None, Some(TIME_2));
    let runs = vec![completed_earlier, removed];
    assert_eq!(
        presented_run(&runs).map(|run| run.run_id.as_str()),
        Some(RUN_TWO)
    );
    assert_eq!(thread_status_from_runs(&runs), THREAD_STATUS_CANCELLED);
}

#[test]
// Spec 13 A3, B2, B14: a newer non-held run keeps its status over removed queue.
fn spec13_a3_newer_run_higher_ordinal_wins_over_removed_queued_run() {
    let earlier = run_record(
        1,
        THREAD_STATUS_COMPLETED,
        false,
        Some(TIME_1),
        Some(TIME_1),
    );
    let removed = run_record(2, THREAD_STATUS_CANCELLED, false, None, Some(TIME_2));
    for newer_status in [
        THREAD_STATUS_QUEUED,
        THREAD_STATUS_PREPARING,
        THREAD_STATUS_RUNNING,
        THREAD_STATUS_COMPLETED,
        THREAD_STATUS_FAILED,
    ] {
        let newer = run_record(3, newer_status, false, Some(TIME_3), None);
        let runs = vec![earlier.clone(), removed.clone(), newer];
        assert_eq!(
            presented_run(&runs).map(|run| run.run_id.as_str()),
            Some("run-3")
        );
        assert_eq!(thread_status_from_runs(&runs), newer_status);
    }
    let held_newer = run_record(3, THREAD_STATUS_QUEUED, true, None, None);
    let runs_with_held = vec![earlier, removed, held_newer];
    assert_eq!(
        presented_run(&runs_with_held).map(|run| run.run_id.as_str()),
        Some(RUN_TWO)
    );
    assert_eq!(
        thread_status_from_runs(&runs_with_held),
        THREAD_STATUS_CANCELLED
    );
}
