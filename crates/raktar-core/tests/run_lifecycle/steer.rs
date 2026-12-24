use super::*;
use raktar_core::{
    ACTIVITY_ITEM_RECORD_KIND, ACTIVITY_ITEM_STATUS_RUNNING, ACTIVITY_ITEM_TYPE_MESSAGE,
    APPROVAL_REQUEST_ENDED_EVENT, ATTEMPT_REASON_STEER_RESTART, ATTEMPT_STATUS_CANCELLED,
    ATTEMPT_STATUS_PENDING, ATTEMPT_STATUS_RUNNING, ATTEMPT_STATUS_SUPERSEDED, ActivityItemUpdate,
    FIRST_ATTEMPT_ORDINAL, FIRST_RUN_ORDINAL, MESSAGE_MAKER_AGENT, MESSAGE_ROLE_ASSISTANT,
    RUN_ORDINAL_STRIDE, RecordThreadCapabilities, STEER_ACTION_KIND, SetThreadPermissionMode,
    SteerActionMode, THREAD_CAPABILITIES_RECORD_KIND, THREAD_CAPABILITIES_UPDATED_EVENT,
    THREAD_STATUS_CANCELLED, THREAD_STATUS_QUEUED, THREAD_STATUS_RUNNING, THREAD_STATUS_STARTING,
    approval_request_row_id, decide_record_thread_capabilities, decode_steer_turn_ids,
    read_activity_item_record, read_thread_capabilities_record, turn_steer_action_id,
};
use raktar_messages::{CapabilityReport, Value};

pub(super) const ATTEMPT_2: &str = "attempt-2";
pub(super) const STEER_RUN_ID: &str = "run-steer";
pub(super) const STEER_MESSAGE_ID: &str = "message-steer";
pub(super) const STEER_JOIN_ATTEMPT: &str = "attempt-steer-join";
pub(super) const AGENT_ITEM_1: &str = "agent-item-1";
pub(super) const AGENT_ITEM_2: &str = "agent-item-2";
pub(super) const REQUEST_1: &str = "request-1";
pub(super) const QUEUE_NOW_MS: i64 = 10_000;
pub(super) const QUEUE_WORKER: &str = "worker-1";

pub(super) fn capabilities_with(
    active_steering: bool,
    steer_by_interrupt_and_restart: bool,
    interrupt: bool,
    queued_messages: bool,
) -> CapabilityReport {
    let mut report = CapabilityReport::acp_base();
    report.turns.active_steering = active_steering;
    report.turns.steer_by_interrupt_and_restart = steer_by_interrupt_and_restart;
    report.turns.interrupt = interrupt;
    report.turns.queued_messages = queued_messages;
    report
}

pub(super) fn record_capabilities(
    state: DecisionState,
    command_id: &str,
    report: CapabilityReport,
) -> (DecisionState, RunDecision) {
    let input = RecordThreadCapabilities {
        command_id: command_id.to_string(),
        event_id: format!("evt-{command_id}"),
        occurred_at: TIME_2.to_string(),
        thread_id: THREAD_ID.to_string(),
        capability_report: report,
    };
    let decision = decide_record_thread_capabilities(&state, &input).expect("record capabilities");
    let next = apply_run(state, &decision);
    (next, decision)
}

pub(super) fn assert_steer_error(
    state: &DecisionState,
    steer: &SendMessage,
    expected: RunError,
    msg: &str,
) {
    let before = state.clone();
    let error = decide_send_message(state, steer).expect_err(msg);
    assert_eq!(error, CoreError::Run(expected));
    assert_eq!(state, &before);
}

pub(super) fn item_from_changes(decision: &RunDecision, item_id: &str) -> ActivityItemRecord {
    let text = read_model_text(
        &decision.read_model_changes,
        ACTIVITY_ITEM_RECORD_KIND,
        item_id,
    )
    .expect("activity item row");
    read_activity_item_record(&text).expect("decode activity item")
}

pub(super) fn steer_command(
    command_id: &str,
    run_id: &str,
    attempt_id: &str,
    message_id: &str,
    text: &str,
) -> SendMessage {
    SendMessage {
        command_id: command_id.to_string(),
        event_id: format!("evt-{command_id}"),
        occurred_at: TIME_3.to_string(),
        thread_id: THREAD_ID.to_string(),
        message_id: message_id.to_string(),
        text: text.to_string(),
        delivery: DeliveryChoice::Steer,
        run_id: run_id.to_string(),
        attempt_id: attempt_id.to_string(),
        message_id_exists: false,
        open_items: Vec::new(),
    }
}

pub(super) fn agent_message_body(text: &str) -> Value {
    let field = |k: &str, v: &str| (k.to_string(), Value::Text(v.to_string()));
    Value::Record(vec![
        field("role", MESSAGE_ROLE_ASSISTANT),
        field("maker", MESSAGE_MAKER_AGENT),
        field("text", text),
        field("created_at", TIME_2),
    ])
}

pub(super) fn add_agent_item(
    state: DecisionState,
    command_id: &str,
    attempt_id: &str,
    item_id: &str,
    text: &str,
) -> (DecisionState, ActivityItemRecord) {
    let update = ActivityItemUpdate {
        command_id: command_id.to_string(),
        event_id: format!("evt-{command_id}"),
        occurred_at: TIME_2.to_string(),
        thread_id: THREAD_ID.to_string(),
        run_id: RUN_ID.to_string(),
        attempt_id: Some(attempt_id.to_string()),
        item_id: item_id.to_string(),
        item_type: ACTIVITY_ITEM_TYPE_MESSAGE.to_string(),
        status: ACTIVITY_ITEM_STATUS_RUNNING.to_string(),
        body: agent_message_body(text),
        previous: None,
    };
    let decision = decide_activity_item_changed(&state, &update).expect("agent item");
    let mut items = Vec::new();
    collect_item_events(&decision, &mut items);
    let item = items.pop().expect("emitted agent item");
    (apply_run(state, &decision), item)
}

pub(super) fn item_events(decision: &RunDecision) -> Vec<ActivityItemRecord> {
    let mut items = Vec::new();
    collect_item_events(decision, &mut items);
    items
}

pub(super) fn set_permission_mode(
    state: DecisionState,
    command_id: &str,
    mode: &str,
) -> DecisionState {
    let command = Command::SetThreadPermissionMode(SetThreadPermissionMode {
        command_id: command_id.to_string(),
        event_id: format!("evt-{command_id}"),
        occurred_at: TIME_3.to_string(),
        thread_id: THREAD_ID.to_string(),
        permission_mode: mode.to_string(),
    });
    let decision = decide(&state, &command).expect("set permission mode");
    let mut next = state;
    for event in &decision.events {
        next = apply(next, event).expect("apply permission mode");
    }
    next
}

pub(super) fn turn_started_with_steer(
    state: DecisionState,
    command_id: &str,
    run_id: &str,
    attempt_id: &str,
    steer_attempt_id: Option<&str>,
) -> (DecisionState, RunDecision) {
    let input = TurnStarted {
        command_id: command_id.to_string(),
        event_id: format!("evt-{command_id}"),
        occurred_at: TIME_2.to_string(),
        run_id: run_id.to_string(),
        attempt_id: attempt_id.to_string(),
        provider_conversation_id: Some("conversation-1".to_string()),
        steer_attempt_id: steer_attempt_id.map(str::to_string),
        open_items: Vec::new(),
    };
    let decision = decide_turn_started(&state, &input).expect("turn started");
    let next = apply_run(state, &decision);
    (next, decision)
}

pub(super) fn item_ordinal(run_ordinal: u64, item_number: u64) -> u64 {
    run_ordinal * RUN_ORDINAL_STRIDE + item_number
}

pub(super) fn turn_started_recorded(
    state: DecisionState,
    command_id: &str,
    attempt_id: &str,
    steer_attempt_id: Option<&str>,
    texts: &mut Vec<String>,
) -> DecisionState {
    let input = TurnStarted {
        command_id: command_id.to_string(),
        event_id: format!("evt-{command_id}"),
        occurred_at: TIME_3.to_string(),
        run_id: RUN_ID.to_string(),
        attempt_id: attempt_id.to_string(),
        provider_conversation_id: Some("conversation-1".to_string()),
        steer_attempt_id: steer_attempt_id.map(str::to_string),
        open_items: Vec::new(),
    };
    let decision = decide_turn_started(&state, &input).expect("turn started");
    apply_run_recorded(state, &decision, texts)
}

pub(super) fn assert_late_attempt_update_rejected(state: &DecisionState, attempt_id: &str) {
    let late_update = ActivityItemUpdate {
        command_id: "cmd-late-1".to_string(),
        event_id: "evt-late-1".to_string(),
        occurred_at: TIME_3.to_string(),
        thread_id: THREAD_ID.to_string(),
        run_id: RUN_ID.to_string(),
        attempt_id: Some(attempt_id.to_string()),
        item_id: "late-item".to_string(),
        item_type: ACTIVITY_ITEM_TYPE_MESSAGE.to_string(),
        status: ACTIVITY_ITEM_STATUS_RUNNING.to_string(),
        body: agent_message_body("Late chunk"),
        previous: None,
    };
    assert_eq!(
        decide_activity_item_changed(state, &late_update),
        Err(CoreError::Run(RunError::AttemptNotActive))
    );
}

fn assert_active_capabilities_recorded(
    state: &DecisionState,
    cap: &RunDecision,
    report: &CapabilityReport,
) {
    assert_eq!(
        cap.reply,
        RunReply::ThreadCapabilitiesUpdated {
            thread_id: THREAD_ID.to_string()
        }
    );
    assert_eq!(cap.events[0].event_type, THREAD_CAPABILITIES_UPDATED_EVENT);
    let cap_text = read_model_text(
        &cap.read_model_changes,
        THREAD_CAPABILITIES_RECORD_KIND,
        THREAD_ID,
    )
    .expect("capability record");
    let decoded = read_thread_capabilities_record(&cap_text).expect("decode capabilities");
    assert_eq!(decoded.thread_id, THREAD_ID);
    assert_eq!(&decoded.capability_report, report);
    assert_eq!(
        state.stored_thread_capability_report(THREAD_ID),
        Some(report)
    );
    assert_eq!(&state.thread_capability_report(THREAD_ID), report);
}

#[test]
fn a6_b19_active_steering_joins_active_turn_and_attempt_with_item_at_send() {
    let state = running_state();
    assert_eq!(state.stored_thread_capability_report(THREAD_ID), None);
    assert_eq!(
        state.thread_capability_report(THREAD_ID),
        CapabilityReport::acp_base()
    );
    let report = capabilities_with(true, false, true, true);
    let (state, cap_decision) = record_capabilities(state, "cmd-cap", report.clone());
    assert_active_capabilities_recorded(&state, &cap_decision, &report);

    let (state, agent_item) =
        add_agent_item(state, "cmd-agent-1", ATTEMPT_ID, AGENT_ITEM_1, "Drafting");
    assert_eq!(agent_item.attempt_id.as_deref(), Some(ATTEMPT_ID));
    let steer = steer_command(
        "cmd-steer",
        STEER_RUN_ID,
        ATTEMPT_2,
        STEER_MESSAGE_ID,
        "Add a summary",
    );
    let decision = decide_send_message(&state, &steer).expect("active steer");
    assert_active_steer_result(&decision, &agent_item);
    let next = apply_run(state, &decision);
    assert!(next.run(STEER_RUN_ID).is_none());
    assert_eq!(next.run(RUN_ID).expect("run").status, THREAD_STATUS_RUNNING);
    assert_eq!(
        next.attempt(ATTEMPT_ID).expect("attempt").status,
        ATTEMPT_STATUS_RUNNING
    );
    assert_eq!(
        next.run(RUN_ID).expect("run").current_attempt.as_deref(),
        Some(ATTEMPT_ID)
    );
}

fn assert_active_steer_result(decision: &RunDecision, agent_item: &ActivityItemRecord) {
    let steer_items = item_events(decision);
    assert_eq!(steer_items.len(), 1);
    assert_eq!(steer_items[0].item_id, STEER_MESSAGE_ID);
    assert_eq!(steer_items[0].run_id.as_deref(), Some(RUN_ID));
    assert_eq!(steer_items[0].attempt_id, None);
    assert!(steer_items[0].ordinal > agent_item.ordinal);
    assert_eq!(decision.queued_actions.len(), 1);
    let action = &decision.queued_actions[0];
    assert_eq!(action.kind, STEER_ACTION_KIND);
    let ids = decode_steer_turn_ids(&action.request_body).expect("decode steer ids");
    assert_eq!(ids.thread_id, THREAD_ID);
    assert_eq!(ids.run_id, RUN_ID);
    assert_eq!(ids.attempt_id, ATTEMPT_ID);
    assert_eq!(ids.user_message_id, STEER_MESSAGE_ID);
    assert_eq!(ids.mode, SteerActionMode::Active);
}

fn assert_steer_restart_decision(
    decision: &RunDecision,
    old_agent_item: &ActivityItemRecord,
    request_row: &ActivityItemRecord,
) -> ActivityItemRecord {
    assert!(
        decision
            .events
            .iter()
            .any(|event| event.event_type == APPROVAL_REQUEST_ENDED_EVENT)
    );
    let steer_item = item_events(decision)
        .into_iter()
        .find(|item| item.item_id == STEER_MESSAGE_ID)
        .expect("steer item");
    assert_eq!(steer_item.run_id.as_deref(), Some(RUN_ID));
    assert_eq!(steer_item.attempt_id, None);
    assert!(steer_item.ordinal > old_agent_item.ordinal);
    assert!(steer_item.ordinal > request_row.ordinal);
    assert_eq!(decision.queued_actions.len(), 1);
    let action = &decision.queued_actions[0];
    assert_eq!(action.kind, STEER_ACTION_KIND);
    assert_eq!(action.action_id, turn_steer_action_id(ATTEMPT_2));
    let ids = decode_steer_turn_ids(&action.request_body).expect("decode steer ids");
    assert_eq!(ids.thread_id, THREAD_ID);
    assert_eq!(ids.run_id, RUN_ID);
    assert_eq!(ids.attempt_id, ATTEMPT_2);
    assert_eq!(ids.user_message_id, STEER_MESSAGE_ID);
    assert_eq!(ids.mode, SteerActionMode::Restart);
    steer_item
}

#[test]
fn a6_b20_b119_b40_steer_restart_supersedes_attempt_starts_new_attempt_and_cancels_requests() {
    let state = running_state();
    let original_started_at = state.run(RUN_ID).expect("run").started_at.clone();
    let (state, old_agent_item) =
        add_agent_item(state, "cmd-agent-1", ATTEMPT_ID, AGENT_ITEM_1, "First try");
    let pending_input = pending_command("cmd-pending", RUN_ID, REQUEST_1, TIME_2);
    let pending_decision =
        decide_approval_request_pending(&state, &pending_input).expect("pending");
    let request_row = item_events(&pending_decision)
        .into_iter()
        .find(|item| item.item_id == approval_request_row_id(REQUEST_1))
        .expect("request row");
    assert_eq!(request_row.attempt_id.as_deref(), Some(ATTEMPT_ID));
    let state = apply_run(state, &pending_decision);

    let steer = steer_command(
        "cmd-steer",
        STEER_RUN_ID,
        ATTEMPT_2,
        STEER_MESSAGE_ID,
        "Try another way",
    );
    let decision = decide_send_message(&state, &steer).expect("steer restart");
    let steer_item = assert_steer_restart_decision(&decision, &old_agent_item, &request_row);

    let next = apply_run(state, &decision);
    assert!(next.run(STEER_RUN_ID).is_none());
    let run = next.run(RUN_ID).expect("run");
    assert_eq!(run.status, THREAD_STATUS_STARTING);
    assert_eq!(run.started_at, original_started_at);
    assert_eq!(run.current_attempt.as_deref(), Some(ATTEMPT_2));
    let old_attempt = next.attempt(ATTEMPT_ID).expect("old attempt");
    assert_eq!(old_attempt.status, ATTEMPT_STATUS_SUPERSEDED);
    assert_eq!(old_attempt.completed_at.as_deref(), Some(TIME_3));
    let new_attempt = next.attempt(ATTEMPT_2).expect("new attempt");
    assert_eq!(new_attempt.ordinal, FIRST_ATTEMPT_ORDINAL + 1);
    assert_eq!(new_attempt.status, ATTEMPT_STATUS_PENDING);
    assert_eq!(new_attempt.reason, ATTEMPT_REASON_STEER_RESTART);
    assert_eq!(next.pending_request_count(THREAD_ID), 0);

    let (next, _) = turn_started(next, "cmd-start-2", RUN_ID, ATTEMPT_2);
    assert_late_attempt_update_rejected(&next, ATTEMPT_ID);
    let (_next, new_agent_item) =
        add_agent_item(next, "cmd-agent-2", ATTEMPT_2, AGENT_ITEM_2, "Second try");
    assert_eq!(new_agent_item.attempt_id.as_deref(), Some(ATTEMPT_2));
    assert!(new_agent_item.ordinal > steer_item.ordinal);
    assert_eq!(old_agent_item.attempt_id.as_deref(), Some(ATTEMPT_ID));
}

fn assert_joined_steer(
    state: &DecisionState,
    started: &RunDecision,
    label: &str,
    expected_mode: SteerActionMode,
    first_attempt_status: &str,
    target_attempt: &str,
) {
    let joined_items = item_events(started);
    assert_eq!(joined_items.len(), 1, "{label}");
    assert_eq!(joined_items[0].item_id, STEER_MESSAGE_ID, "{label}");
    assert_eq!(joined_items[0].run_id.as_deref(), Some(RUN_ID), "{label}");
    assert_eq!(joined_items[0].attempt_id, None, "{label}");
    assert_eq!(
        joined_items[0].ordinal,
        item_ordinal(FIRST_RUN_ORDINAL, 2),
        "{label}"
    );
    let cancelled = state.run(STEER_RUN_ID).expect("cancelled steer run");
    assert_eq!(cancelled.status, THREAD_STATUS_CANCELLED, "{label}");
    assert!(cancelled.queued_message.is_none(), "{label}");
    assert_eq!(
        state.attempt(ATTEMPT_2).expect("queued attempt").status,
        ATTEMPT_STATUS_CANCELLED,
        "{label}"
    );
    assert_eq!(
        state.attempt(ATTEMPT_ID).expect("first attempt").status,
        first_attempt_status,
        "{label}"
    );
    assert_eq!(started.queued_actions.len(), 1, "{label}");
    assert_eq!(started.queued_actions[0].kind, STEER_ACTION_KIND, "{label}");
    let ids = decode_steer_turn_ids(&started.queued_actions[0].request_body).expect("steer ids");
    assert_eq!(ids.mode, expected_mode, "{label}");
    assert_eq!(ids.attempt_id, target_attempt, "{label}");
}

fn assert_waiting_steer_case(
    label: &str,
    report: CapabilityReport,
    expected_mode: SteerActionMode,
    steer_attempt_id: Option<&str>,
    first_attempt_status: &str,
    target_attempt: &str,
) {
    let state = idle_thread_state();
    let (state, _) = record_capabilities(state, &format!("cmd-cap-{label}"), report);
    let (state, _) = send_message_state(state, "cmd-send-1", RUN_ID, DeliveryChoice::Automatic);
    let steer = steer_command(
        "cmd-steer",
        STEER_RUN_ID,
        ATTEMPT_2,
        STEER_MESSAGE_ID,
        "Wait then join",
    );
    let waiting = decide_send_message(&state, &steer).expect("waiting steer");
    assert!(item_events(&waiting).is_empty(), "{label}: no item yet");
    let state = apply_run(state, &waiting);
    let queued = state.run(STEER_RUN_ID).expect("queued steer run");
    assert_eq!(queued.status, THREAD_STATUS_QUEUED, "{label}");
    assert!(queued.steer_when_running, "{label}");
    let (state, started) =
        turn_started_with_steer(state, "cmd-start-1", RUN_ID, ATTEMPT_ID, steer_attempt_id);
    assert_joined_steer(
        &state,
        &started,
        label,
        expected_mode,
        first_attempt_status,
        target_attempt,
    );
}

#[test]
fn a6_b21_b119_steer_before_provider_turn_waits_then_joins_and_cancels_queued_run() {
    assert_waiting_steer_case(
        "restart",
        CapabilityReport::acp_base(),
        SteerActionMode::Restart,
        Some(STEER_JOIN_ATTEMPT),
        ATTEMPT_STATUS_SUPERSEDED,
        STEER_JOIN_ATTEMPT,
    );
    assert_waiting_steer_case(
        "active",
        capabilities_with(true, false, true, true),
        SteerActionMode::Active,
        None,
        ATTEMPT_STATUS_RUNNING,
        ATTEMPT_ID,
    );
}

#[test]
fn a6_b22_e7_steer_to_stopped_run_fails_and_changes_nothing() {
    let state = running_state();
    let stop = stop_command("cmd-stop", TIME_3);
    let stopped = decide_stop_thread(&state, &stop).expect("stop");
    let state = apply_run(state, &stopped);
    let steer = steer_command(
        "cmd-steer",
        STEER_RUN_ID,
        ATTEMPT_2,
        STEER_MESSAGE_ID,
        "Too late",
    );
    assert_steer_error(&state, &steer, RunError::SteerStopReached, "stop reached");
}

#[test]
fn a6_b22_e7_b4_capability_gates_fallback_queue_and_failures() {
    let queue_only = capabilities_with(false, false, true, true);
    let state = running_state();
    let (state, _) = record_capabilities(state, "cmd-cap-queue", queue_only.clone());
    let steer = steer_command(
        "cmd-steer-queue",
        STEER_RUN_ID,
        ATTEMPT_2,
        STEER_MESSAGE_ID,
        "Queue fallback",
    );
    let decision = decide_send_message(&state, &steer).expect("queue fallback");
    assert!(decision.queued_actions.is_empty());
    assert!(item_events(&decision).is_empty());
    let next = apply_run(state, &decision);
    let queued = next.run(STEER_RUN_ID).expect("queued run");
    assert_eq!(queued.status, THREAD_STATUS_QUEUED);
    assert!(!queued.steer_when_running);

    let (state, _) = record_capabilities(
        running_state(),
        "cmd-cap-none",
        capabilities_with(false, false, true, false),
    );
    assert_steer_error(&state, &steer, RunError::SteerUnavailable, "no steer");
    let (preparing, _) = record_capabilities(
        create_first_message_state(THREAD_ID),
        "cmd-cap-prep",
        queue_only,
    );
    assert_steer_error(&preparing, &steer, RunError::SteerUnavailable, "preparing");
    let (starting, _) = workspace_ready(preparing, "cmd-ready", RUN_ID);
    assert_steer_error(&starting, &steer, RunError::SteerUnavailable, "starting");
    let (no_int, _) = record_capabilities(
        running_state(),
        "cmd-cap-no-int",
        capabilities_with(false, true, false, false),
    );
    assert_steer_error(&no_int, &steer, RunError::SteerUnavailable, "no interrupt");
}
