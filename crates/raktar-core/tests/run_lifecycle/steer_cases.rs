use super::steer::*;
use super::*;
use raktar_core::{
    ACTIVITY_ITEM_CHANGED_EVENT, ACTIVITY_ITEM_STATUS_CANCELLED, ACTIVITY_ITEM_STATUS_COMPLETED,
    ACTIVITY_ITEM_STATUS_PENDING, ACTIVITY_ITEM_STATUS_RUNNING, ACTIVITY_ITEM_TYPE_MESSAGE,
    ACTIVITY_ITEM_TYPE_NOTICE, ATTEMPT_STATUS_CANCELLED, ATTEMPT_STATUS_INTERRUPTED, ActionQueue,
    PERMISSION_MODE_ASK_FIRST, PROCESS_ENDED_REASON, QueueKinds, QueuedAction,
    RecordThreadCapabilities, START_TURN_ACTION_KIND, STEER_ACTION_KIND, STOP_ACTION_KIND,
    StartupRecovery, THREAD_EVENT_TYPES, THREAD_STATUS_CANCELLED, THREAD_STATUS_COMPLETED,
    THREAD_STATUS_INTERRUPTED, THREAD_STATUS_QUEUED, THREAD_STATUS_RUNNING, THREAD_STATUS_STARTING,
    claim, decide_record_thread_capabilities, decide_startup_recovery, decode_start_turn_ids,
    decode_steer_turn_ids, next_eligible_action, record_failure, recovery_notice_item_id,
    startup_recovery, turn_start_request, turn_steer_action_id, turn_steer_restart_request,
};
use raktar_messages::{ActionStatus, PermissionMode, QueuedMessage, Value, from_text};

const COMMAND_ITEM_TYPE: &str = "command";
const PLAN_ITEM_TYPE: &str = "plan";

fn steer_restart_running_state() -> DecisionState {
    let state = running_state();
    let (state, _) = add_agent_item(state, "cmd-agent-1", ATTEMPT_ID, AGENT_ITEM_1, "Working");
    let steer = steer_command(
        "cmd-steer",
        STEER_RUN_ID,
        ATTEMPT_2,
        STEER_MESSAGE_ID,
        "Change direction",
    );
    let decision = decide_send_message(&state, &steer).expect("steer restart");
    apply_run(state, &decision)
}

fn queued_action(action_id: &str, kind: &str, created_at_ms: i64) -> QueuedAction {
    QueuedAction {
        action_id: action_id.to_string(),
        command_id: format!("cmd-{action_id}"),
        thread_id: THREAD_ID.to_string(),
        kind: kind.to_string(),
        request_body: Value::Record(Vec::new()),
        status: ActionStatus::Pending,
        attempt_count: 0,
        available_at_ms: created_at_ms,
        owner: None,
        created_at_ms,
        updated_at_ms: created_at_ms,
        completed_at_ms: None,
        last_error: None,
    }
}

fn assert_all_thread_events_known(texts: &[String]) {
    for text in texts {
        let event: raktar_messages::Event = from_text(text).expect("decode event");
        if event.stream.starts_with(raktar_core::THREAD_STREAM_PREFIX) {
            assert!(
                THREAD_EVENT_TYPES.contains(&event.event_type.as_str()),
                "missing event type {}",
                event.event_type
            );
        }
    }
}

fn starting_state_recorded(mut state: DecisionState, texts: &mut Vec<String>) -> DecisionState {
    let create = create_first_message_command("cmd-first", "evt-first", THREAD_ID);
    let decision = decide_create_thread_with_first_message(&state, &create).expect("create");
    state = apply_run_recorded(state, &decision, texts);
    let ready = WorkspaceReady {
        command_id: "cmd-ready".to_string(),
        event_id: "evt-ready".to_string(),
        occurred_at: TIME_2.to_string(),
        run_id: RUN_ID.to_string(),
    };
    let decision = decide_workspace_ready(&state, &ready).expect("ready");
    apply_run_recorded(state, &decision, texts)
}

#[test]
fn b125_owner_note_new_attempt_after_steer_takes_new_permission_mode() {
    let state = idle_thread_state();
    let (state, send_decision) =
        send_message_state(state, "cmd-send-1", RUN_ID, DeliveryChoice::Automatic);
    let first_item = item_from_changes(&send_decision, "message-run-1");
    let start_ids = decode_start_turn_ids(&send_decision.queued_actions[0].request_body)
        .expect("decode start ids");
    let before_mode_change =
        turn_start_request(&state, &start_ids, &first_item).expect("initial request");
    assert_eq!(
        before_mode_change.permission_mode,
        PermissionMode::Unrestricted
    );

    let starting_new_mode =
        set_permission_mode(state.clone(), "cmd-mode-start", PERMISSION_MODE_ASK_FIRST);
    let starting_request =
        turn_start_request(&starting_new_mode, &start_ids, &first_item).expect("updated request");
    assert_eq!(starting_request.permission_mode, PermissionMode::AskFirst);

    let (state, _) = turn_started(state, "cmd-start-1", RUN_ID, ATTEMPT_ID);
    let state = set_permission_mode(state, "cmd-mode-steer", PERMISSION_MODE_ASK_FIRST);
    let steer = steer_command(
        "cmd-steer",
        STEER_RUN_ID,
        ATTEMPT_2,
        STEER_MESSAGE_ID,
        "Switch mode on restart",
    );
    let steer_decision = decide_send_message(&state, &steer).expect("steer restart");
    let steer_item = item_from_changes(&steer_decision, STEER_MESSAGE_ID);
    let steer_ids = decode_steer_turn_ids(&steer_decision.queued_actions[0].request_body)
        .expect("decode steer ids");
    let state = apply_run(state, &steer_decision);
    let restart_request =
        turn_steer_restart_request(&state, &steer_ids, &steer_item).expect("restart request");
    assert_eq!(restart_request.permission_mode, PermissionMode::AskFirst);
    assert_eq!(restart_request.attempt_id, ATTEMPT_2);
}

#[test]
fn b126_owner_note_duplicate_message_id_from_store_row_refused_without_state_change() {
    let state = idle_thread_state();
    let before = state.clone();
    let mut send = send_command(
        "cmd-send-dup",
        RUN_ID,
        ATTEMPT_ID,
        DeliveryChoice::Automatic,
    );
    send.message_id_exists = true;
    let error = decide_send_message(&state, &send).expect_err("send duplicate from store row");
    assert_eq!(error, CoreError::Run(RunError::MessageIdExists));
    assert_eq!(state, before);

    let ready = ready_state();
    let before = ready.clone();
    let mut create = create_first_message_command("cmd-create-dup", "evt-create-dup", THREAD_ID);
    create.message_id_exists = true;
    let error = decide_create_thread_with_first_message(&ready, &create)
        .expect_err("create duplicate from store row");
    assert_eq!(error, CoreError::Run(RunError::MessageIdExists));
    assert_eq!(ready, before);
}

#[test]
fn b23_b26_stop_during_steer_restart_cancels_steer_action_and_stops_turn() {
    let state = steer_restart_running_state();
    let stop = stop_command("cmd-stop", TIME_3);
    let decision = decide_stop_thread(&state, &stop).expect("stop during steer restart");
    assert_eq!(
        decision.cancelled_action_ids,
        vec![turn_steer_action_id(ATTEMPT_2)]
    );
    assert_eq!(decision.queued_actions.len(), 1);
    assert_eq!(decision.queued_actions[0].kind, STOP_ACTION_KIND);
    let next = apply_run(state, &decision);
    assert_eq!(
        next.run(RUN_ID).expect("run").status,
        THREAD_STATUS_INTERRUPTED
    );
    assert_eq!(
        next.attempt(ATTEMPT_2).expect("attempt 2").status,
        ATTEMPT_STATUS_INTERRUPTED
    );

    let kinds = QueueKinds::default()
        .with_stop(STOP_ACTION_KIND)
        .with_steer(STEER_ACTION_KIND);
    let pending_queue = ActionQueue::with_actions(
        kinds.clone(),
        vec![
            queued_action("steer", STEER_ACTION_KIND, QUEUE_NOW_MS),
            queued_action("stop", STOP_ACTION_KIND, QUEUE_NOW_MS + 1),
        ],
    );
    let (_queue, next) = next_eligible_action(pending_queue, THREAD_ID, QUEUE_NOW_MS + 2);
    assert_eq!(next.expect("stop passes pending steer").action_id, "stop");

    let running_queue = ActionQueue::with_actions(
        kinds,
        vec![
            queued_action("steer", STEER_ACTION_KIND, QUEUE_NOW_MS),
            queued_action("stop", STOP_ACTION_KIND, QUEUE_NOW_MS + 1),
        ],
    );
    let (running_queue, claimed) = claim(running_queue, "steer", QUEUE_WORKER, QUEUE_NOW_MS + 2);
    claimed.expect("claim steer");
    let (_queue, next) = next_eligible_action(running_queue, THREAD_ID, QUEUE_NOW_MS + 3);
    assert_eq!(next.expect("stop passes running steer").action_id, "stop");
}

#[test]
fn b34_recovery_cancels_steer_restart_in_flight_instead_of_requeueing() {
    let state = steer_restart_running_state();
    assert_eq!(
        state.run(RUN_ID).expect("run").status,
        THREAD_STATUS_STARTING
    );
    assert!(state.run(RUN_ID).expect("run").started_at.is_some());
    let recovery = StartupRecovery {
        command_id: "cmd-recovery".to_string(),
        event_id: "evt-recovery".to_string(),
        occurred_at: TIME_3.to_string(),
        begun_start_run_ids: Vec::new(),
        queued_messages: vec![QueuedMessage {
            message_id: MESSAGE_ID.to_string(),
            maker: "user".to_string(),
            text: "Hello world".to_string(),
            created_at: TIME.to_string(),
        }],
        open_items: Vec::new(),
    };
    let decision = decide_startup_recovery(&state, &recovery).expect("recovery");
    assert_eq!(
        decision.cancelled_action_ids,
        vec![turn_steer_action_id(ATTEMPT_2)]
    );
    let notice = item_events(&decision)
        .into_iter()
        .find(|item| item.item_id == recovery_notice_item_id(RUN_ID))
        .expect("restart notice");
    assert_eq!(notice.item_type, ACTIVITY_ITEM_TYPE_NOTICE);
    assert_eq!(notice.attempt_id, None);
    let next = apply_run(state, &decision);
    assert_eq!(
        next.run(RUN_ID).expect("run").status,
        THREAD_STATUS_CANCELLED
    );
    assert_eq!(
        next.attempt(ATTEMPT_2).expect("attempt 2").status,
        ATTEMPT_STATUS_CANCELLED
    );
}

fn record_waiting_and_restart_steer(
    state: DecisionState,
    texts: &mut Vec<String>,
) -> DecisionState {
    let waiting = decide_send_message(
        &state,
        &steer_command(
            "cmd-wait-steer",
            "run-wait",
            "attempt-wait",
            "message-wait",
            "Waiting steer",
        ),
    )
    .expect("waiting steer");
    let state = apply_run_recorded(state, &waiting, texts);
    let state = turn_started_recorded(
        state,
        "cmd-start-join",
        ATTEMPT_ID,
        Some(STEER_JOIN_ATTEMPT),
        texts,
    );
    let state = turn_started_recorded(state, "cmd-start-2", STEER_JOIN_ATTEMPT, None, texts);
    let restart = decide_send_message(
        &state,
        &steer_command(
            "cmd-steer-restart",
            "run-restart",
            ATTEMPT_2,
            "message-restart",
            "Restart steer",
        ),
    )
    .expect("restart steer");
    assert!(
        restart
            .events
            .iter()
            .any(|event| event.event_type == ACTIVITY_ITEM_CHANGED_EVENT)
    );
    apply_run_recorded(state, &restart, texts)
}

#[test]
fn a6_b3_rebuild_from_event_text_equals_incremental_state_across_steer_flows() {
    let (state, mut texts) = recorded_base_state();
    let state = starting_state_recorded(state, &mut texts);
    let state = record_waiting_and_restart_steer(state, &mut texts);
    let active_caps = capabilities_with(true, false, true, true);
    let cap_input = RecordThreadCapabilities {
        command_id: "cmd-cap-active".to_string(),
        event_id: "evt-cap-active".to_string(),
        occurred_at: TIME_2.to_string(),
        thread_id: THREAD_ID.to_string(),
        capability_report: active_caps.clone(),
    };
    let cap_decision =
        decide_record_thread_capabilities(&state, &cap_input).expect("record active caps");
    let state = apply_run_recorded(state, &cap_decision, &mut texts);
    let state = turn_started_recorded(state, "cmd-start-3", ATTEMPT_2, None, &mut texts);
    let active = decide_send_message(
        &state,
        &steer_command(
            "cmd-steer-active",
            "run-active",
            "attempt-active",
            "message-active",
            "Active steer",
        ),
    )
    .expect("active steer");
    let state = apply_run_recorded(state, &active, &mut texts);
    let rebuilt = rebuild(&texts).expect("rebuild");
    assert_eq!(rebuilt, state);
    assert_eq!(
        rebuilt.stored_thread_capability_report(THREAD_ID),
        Some(&active_caps)
    );
    assert_all_thread_events_known(&texts);
}

fn activity_item(
    item_id: &str,
    attempt_id: Option<&str>,
    ordinal: u64,
    item_type: &str,
    status: &str,
    body: Value,
) -> ActivityItemRecord {
    ActivityItemRecord {
        item_id: item_id.to_string(),
        thread_id: THREAD_ID.to_string(),
        run_id: Some(RUN_ID.to_string()),
        attempt_id: attempt_id.map(str::to_string),
        ordinal,
        item_type: item_type.to_string(),
        status: status.to_string(),
        body,
        updated_at: TIME_2.to_string(),
    }
}

fn steer_restart_open_items() -> Vec<ActivityItemRecord> {
    let text = |k: &str, v: &str| Value::Record(vec![(k.to_string(), Value::Text(v.to_string()))]);
    let (msg, cmd, plan) = (
        ACTIVITY_ITEM_TYPE_MESSAGE,
        COMMAND_ITEM_TYPE,
        PLAN_ITEM_TYPE,
    );
    let (run, pend, done) = (
        ACTIVITY_ITEM_STATUS_RUNNING,
        ACTIVITY_ITEM_STATUS_PENDING,
        ACTIVITY_ITEM_STATUS_COMPLETED,
    );
    let a1 = Some(ATTEMPT_ID);
    vec![
        activity_item(
            "open-assistant",
            a1,
            10,
            msg,
            run,
            agent_message_body("Draft"),
        ),
        activity_item(
            "open-command",
            a1,
            11,
            cmd,
            run,
            text("command", "cargo test"),
        ),
        activity_item("open-plan", a1, 12, plan, pend, text("title", "Plan")),
        activity_item("done-user", None, 1, msg, done, text("text", "User prompt")),
        activity_item(
            "done-agent",
            a1,
            9,
            msg,
            done,
            agent_message_body("Finished step"),
        ),
    ]
}

#[test]
fn b20_b127_steer_restart_closes_open_items_of_superseded_attempt() {
    let state = running_state();
    let items = steer_restart_open_items();
    let mut steer = steer_command(
        "cmd-steer-h1",
        STEER_RUN_ID,
        ATTEMPT_2,
        STEER_MESSAGE_ID,
        "Restart and close open items",
    );
    steer.open_items = items.clone();
    let decision = decide_send_message(&state, &steer).expect("steer restart");
    assert!(
        decision
            .events
            .iter()
            .any(|event| event.event_type == ACTIVITY_ITEM_CHANGED_EVENT)
    );
    let emitted = item_events(&decision);
    for original in &items[..3] {
        let closed = emitted
            .iter()
            .find(|item| item.item_id == original.item_id)
            .expect("closed open item");
        assert_eq!(closed.status, ACTIVITY_ITEM_STATUS_CANCELLED);
        assert_eq!(closed.attempt_id.as_deref(), Some(ATTEMPT_ID));
        assert_eq!(closed.ordinal, original.ordinal);
        assert_eq!(closed.body, original.body);
    }
    assert!(emitted.iter().all(|item| item.item_id != "done-user"));
    assert!(emitted.iter().all(|item| item.item_id != "done-agent"));

    let next = apply_run(state, &decision);
    let (next, _) = turn_started(next, "cmd-start-2", RUN_ID, ATTEMPT_2);
    assert_late_attempt_update_rejected(&next, ATTEMPT_ID);
}

fn starting_with_waiting_steer() -> DecisionState {
    let state = idle_thread_state();
    let (state, _) = send_message_state(state, "cmd-send-1", RUN_ID, DeliveryChoice::Automatic);
    let steer = steer_command(
        "cmd-steer",
        STEER_RUN_ID,
        ATTEMPT_2,
        STEER_MESSAGE_ID,
        "Wait then steer",
    );
    let waiting = decide_send_message(&state, &steer).expect("waiting steer");
    let state = apply_run(state, &waiting);
    assert!(
        state
            .run(STEER_RUN_ID)
            .expect("waiting steer run")
            .steer_when_running
    );
    state
}

fn assert_held_steer_runs_normally(state: DecisionState, label: &str) {
    let held = state.run(STEER_RUN_ID).expect("held steer run");
    assert!(held.on_hold && !held.steer_when_running, "{label}");
    assert_eq!(held.status, THREAD_STATUS_QUEUED, "{label}");

    let (state, _) = send_message_state(state, "cmd-send-3", "run-3", DeliveryChoice::Automatic);
    let released = state.run(STEER_RUN_ID).expect("released steer run");
    assert!(!released.on_hold && !released.steer_when_running, "{label}");
    assert_eq!(released.status, THREAD_STATUS_QUEUED, "{label}");
    assert_eq!(
        state.run("run-3").expect("run 3").status,
        THREAD_STATUS_STARTING,
        "{label}"
    );

    let (state, started) = turn_started(state, "cmd-start-3", "run-3", "attempt-run-3");
    assert!(started.queued_actions.is_empty(), "{label}: no steer join");
    let run_3 = state.run("run-3").expect("run 3 running");
    assert_eq!(run_3.status, THREAD_STATUS_RUNNING, "{label}");
    assert_eq!(
        run_3.current_attempt.as_deref(),
        Some("attempt-run-3"),
        "{label}"
    );
    let waiting = state.run(STEER_RUN_ID).expect("steer still queued");
    assert_eq!(waiting.status, THREAD_STATUS_QUEUED, "{label}");
    assert!(!waiting.steer_when_running, "{label}");

    let (state, ended) = turn_ended(
        state,
        "cmd-end-3",
        "run-3",
        "attempt-run-3",
        TurnEndState::Completed,
    );
    assert_eq!(
        state.run("run-3").expect("run 3 done").status,
        THREAD_STATUS_COMPLETED,
        "{label}"
    );
    let started_steer = state.run(STEER_RUN_ID).expect("steer started normally");
    assert_eq!(started_steer.status, THREAD_STATUS_STARTING, "{label}");
    assert!(!started_steer.steer_when_running, "{label}");
    assert_eq!(ended.queued_actions.len(), 1, "{label}");
    assert_eq!(
        ended.queued_actions[0].kind, START_TURN_ACTION_KIND,
        "{label}"
    );
}

#[test]
fn b18_b21_b35_held_waiting_steer_clears_flag_after_stop_and_restart() {
    let state = starting_with_waiting_steer();
    let stop = stop_command("cmd-stop", TIME_3);
    let stopped = decide_stop_thread(&state, &stop).expect("stop starting run");
    assert_held_steer_runs_normally(apply_run(state, &stopped), "after stop");

    let state = starting_with_waiting_steer();
    let recovery = StartupRecovery {
        command_id: "cmd-recovery".to_string(),
        event_id: "evt-recovery".to_string(),
        occurred_at: TIME_3.to_string(),
        begun_start_run_ids: Vec::new(),
        queued_messages: Vec::new(),
        open_items: Vec::new(),
    };
    let recovered = decide_startup_recovery(&state, &recovery).expect("startup recovery");
    assert_held_steer_runs_normally(apply_run(state, &recovered), "after recovery");
}

#[test]
fn b23_stop_in_retry_delay_blocks_ready_steer() {
    let kinds = QueueKinds::default()
        .with_stop(STOP_ACTION_KIND)
        .with_steer(STEER_ACTION_KIND);
    let mut delayed_stop = queued_action("stop", STOP_ACTION_KIND, 1_000);
    delayed_stop.available_at_ms = 2_000;
    let mut ready_steer = queued_action("steer", STEER_ACTION_KIND, 1_001);
    ready_steer.available_at_ms = 1_000;
    let queue = ActionQueue::with_actions(kinds, vec![delayed_stop, ready_steer]);

    let (queue, next) = next_eligible_action(queue, THREAD_ID, 1_500);
    assert!(next.is_none());
    let (_queue, next) = next_eligible_action(queue, THREAD_ID, 2_000);
    assert_eq!(next.expect("stop runs first").action_id, "stop");
}

#[test]
fn b21_b4_capability_change_before_turn_start_falls_back_or_cancels_waiting_steer() {
    let cases = [
        ("fallback", true, THREAD_STATUS_QUEUED),
        ("cancel", false, THREAD_STATUS_CANCELLED),
    ];
    for (label, queued_messages, expected_status) in cases {
        let state = starting_with_waiting_steer();
        let caps = capabilities_with(false, false, true, queued_messages);
        let (state, _) = record_capabilities(state, &format!("cmd-cap-{label}"), caps);
        let (state, started) = turn_started(state, "cmd-start-1", RUN_ID, ATTEMPT_ID);
        assert!(started.queued_actions.is_empty(), "{label}");
        let run_1 = state.run(RUN_ID).expect("run 1");
        assert_eq!(run_1.status, THREAD_STATUS_RUNNING, "{label}");
        assert_eq!(
            run_1.current_attempt.as_deref(),
            Some(ATTEMPT_ID),
            "{label}"
        );
        let run_2 = state.run(STEER_RUN_ID).expect("run 2");
        assert_eq!(run_2.status, expected_status, "{label}");
        assert!(!run_2.steer_when_running, "{label}");
    }
}

#[test]
fn b36_steer_action_marked_as_start_run_retries_past_five_failures() {
    let kinds = QueueKinds::default()
        .with_steer(STEER_ACTION_KIND)
        .with_start_run(STEER_ACTION_KIND)
        .with_stop(STOP_ACTION_KIND)
        .with_start_override(STOP_ACTION_KIND);
    let mut queue = ActionQueue::with_actions(
        kinds.clone(),
        vec![queued_action("steer", STEER_ACTION_KIND, QUEUE_NOW_MS)],
    );
    let mut now_ms = QUEUE_NOW_MS;
    for _ in 0..6 {
        let (claimed_queue, result) = claim(queue, "steer", QUEUE_WORKER, now_ms);
        result.expect("claim steer");
        let (failed_queue, result) =
            record_failure(claimed_queue, "steer", QUEUE_WORKER, "boom", now_ms);
        result.expect("record steer failure");
        now_ms = failed_queue
            .action("steer")
            .expect("steer action")
            .available_at_ms;
        queue = failed_queue;
    }
    let after_six = queue.action("steer").expect("steer after six failures");
    assert_eq!(after_six.status, ActionStatus::Pending);
    assert_eq!(after_six.attempt_count, 6);

    let running = ActionQueue::with_actions(
        kinds,
        vec![queued_action(
            "steer-running",
            STEER_ACTION_KIND,
            QUEUE_NOW_MS,
        )],
    );
    let (running, result) = claim(running, "steer-running", QUEUE_WORKER, QUEUE_NOW_MS);
    result.expect("claim running steer");
    let recovered = startup_recovery(running, QUEUE_NOW_MS + 1);
    let cancelled = recovered
        .action("steer-running")
        .expect("recovered steer action");
    assert_eq!(cancelled.status, ActionStatus::Cancelled);
    assert_eq!(cancelled.last_error.as_deref(), Some(PROCESS_ENDED_REASON));
}
