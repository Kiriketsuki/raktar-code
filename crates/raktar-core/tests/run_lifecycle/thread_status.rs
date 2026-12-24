use super::*;
use raktar_core::{
    THREAD_STATUS_CANCELLED, THREAD_STATUS_COMPLETED, THREAD_STATUS_FAILED, THREAD_STATUS_IDLE,
    THREAD_STATUS_INTERRUPTED, THREAD_STATUS_PREPARING, THREAD_STATUS_QUEUED,
    THREAD_STATUS_RUNNING, THREAD_STATUS_STARTING, presented_run, thread_status_from_runs,
};
use raktar_messages::RunRecord;

fn run_record(ordinal: u64, status: &str, held: bool, started: bool) -> RunRecord {
    RunRecord {
        run_id: format!("run-{ordinal}"),
        thread_id: THREAD_ID.to_string(),
        ordinal,
        user_message_id: format!("message-{ordinal}"),
        status: status.to_string(),
        current_attempt: None,
        provider: PROVIDER.to_string(),
        model: MODEL.to_string(),
        requested_at: TIME.to_string(),
        started_at: started.then(|| TIME.to_string()),
        completed_at: None,
        on_hold: held,
        steer_when_running: false,
        stop_requested_at: None,
        queued_message: None,
    }
}

#[test]
fn a1_b1_b5_b6_b7_b8_thread_status_shows_queued_preparing_starting_and_idle() {
    let idle = idle_thread_state();
    assert_eq!(thread_status(&idle), THREAD_STATUS_IDLE);
    let preparing = create_first_message_state(THREAD_ID);
    assert_eq!(thread_status(&preparing), THREAD_STATUS_PREPARING);
    let (starting, _) = workspace_ready(preparing, "cmd-ready", RUN_ID);
    assert_eq!(thread_status(&starting), THREAD_STATUS_STARTING);
    let (queued, _) = send_message_state(starting, "cmd-send", "run-2", DeliveryChoice::Queue);
    assert_eq!(thread_status(&queued), THREAD_STATUS_QUEUED);
    assert_eq!(
        queued.thread(THREAD_ID).expect("thread").status,
        THREAD_STATUS_QUEUED
    );
}

#[test]
fn a2_b9_b10_b11_b12_b13_thread_status_running_completed_interrupted_failed_cancelled() {
    let running = running_state();
    assert_eq!(thread_status(&running), THREAD_STATUS_RUNNING);
    let (completed, _) = turn_ended(
        running,
        "cmd-end-ok",
        RUN_ID,
        ATTEMPT_ID,
        TurnEndState::Completed,
    );
    assert_eq!(thread_status(&completed), THREAD_STATUS_COMPLETED);
    let starting = idle_thread_state();
    let (starting, _) = send_message_state(
        starting,
        "cmd-send-start",
        RUN_ID,
        DeliveryChoice::Automatic,
    );
    let stop = stop_command("cmd-stop", TIME_3);
    let stopped = decide_stop_thread(&starting, &stop).expect("stop starting");
    let interrupted = apply_run(starting, &stopped);
    assert_eq!(thread_status(&interrupted), THREAD_STATUS_INTERRUPTED);
    let preparing = create_first_message_state(THREAD_ID);
    let (starting_fail, _) = workspace_ready(preparing, "cmd-ready-fail", RUN_ID);
    let input = TurnStartFailed {
        command_id: "cmd-fail".to_string(),
        event_id: "evt-fail".to_string(),
        occurred_at: TIME_3.to_string(),
        run_id: RUN_ID.to_string(),
        attempt_id: ATTEMPT_ID.to_string(),
        error: raktar_messages::FailureItem {
            tag: "agent-start-failed".to_string(),
            code: None,
            message: "The agent start failed.".to_string(),
        },
    };
    let failed_decision = decide_turn_start_failed(&starting_fail, &input).expect("failed start");
    let failed = apply_run(starting_fail, &failed_decision);
    assert_eq!(thread_status(&failed), THREAD_STATUS_FAILED);
    let running = running_state();
    let (cancelled, _) = turn_ended(
        running,
        "cmd-end-cancel",
        RUN_ID,
        ATTEMPT_ID,
        TurnEndState::Cancelled,
    );
    assert_eq!(thread_status(&cancelled), THREAD_STATUS_CANCELLED);
}

#[test]
fn a3_b2_b3_b4_b14_b15_e4_presented_run_skips_held_queue_and_outlived_cancelled() {
    let mut earlier = run_record(1, THREAD_STATUS_COMPLETED, false, true);
    earlier.completed_at = Some(TIME_3.to_string());
    let mut cancelled = run_record(2, THREAD_STATUS_CANCELLED, false, false);
    cancelled.completed_at = Some(TIME_2.to_string());
    let held = run_record(3, THREAD_STATUS_QUEUED, true, false);
    let runs = vec![earlier.clone(), cancelled.clone(), held.clone()];
    assert_eq!(
        presented_run(&runs).map(|run| run.run_id.as_str()),
        Some("run-1")
    );
    assert_eq!(thread_status_from_runs(&runs), THREAD_STATUS_COMPLETED);
    let only_held = vec![held.clone()];
    assert_eq!(presented_run(&only_held), None);
    assert_eq!(thread_status_from_runs(&only_held), THREAD_STATUS_IDLE);
    let mut early = run_record(1, THREAD_STATUS_COMPLETED, false, true);
    early.completed_at = Some(TIME.to_string());
    let mut late_cancel = run_record(2, THREAD_STATUS_CANCELLED, false, false);
    late_cancel.completed_at = Some(TIME_2.to_string());
    let runs = vec![early, late_cancel];
    assert_eq!(
        presented_run(&runs).map(|run| run.status.as_str()),
        Some(THREAD_STATUS_CANCELLED)
    );
    assert_eq!(thread_status_from_runs(&runs), THREAD_STATUS_CANCELLED);
    let in_flight = run_record(1, THREAD_STATUS_RUNNING, false, true);
    let mut cancelled_later = run_record(2, THREAD_STATUS_CANCELLED, false, false);
    cancelled_later.completed_at = Some(TIME_2.to_string());
    let runs = vec![in_flight, cancelled_later];
    assert_eq!(
        presented_run(&runs).map(|run| run.run_id.as_str()),
        Some("run-1")
    );
}
