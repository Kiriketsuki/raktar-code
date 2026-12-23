use super::*;
use raktar_core::{
    PENDING_REQUEST_MARK_RECORD_KIND, THREAD_STATUS_RUNNING, read_pending_request_mark,
};

#[test]
fn a4_b17_b18_e18_pending_request_mark_is_separate_and_clears_with_last_request() {
    let state = running_state();
    let first = decide_approval_request_pending(
        &state,
        &pending_command("cmd-pending-1", RUN_ID, "request-1", TIME_2),
    )
    .expect("first pending");
    let mark_text = read_model_text(
        &first.read_model_changes,
        PENDING_REQUEST_MARK_RECORD_KIND,
        THREAD_ID,
    )
    .expect("pending mark put");
    let mark = read_pending_request_mark(&mark_text).expect("decode mark");
    assert_eq!(mark.request_id, "request-1");
    assert_eq!(mark.kind, "command");
    assert_eq!(mark.created_at, TIME_2);
    assert_eq!(
        read_model_placement(
            &first.read_model_changes,
            PENDING_REQUEST_MARK_RECORD_KIND,
            THREAD_ID,
        ),
        Some((Some(THREAD_ID.to_string()), Some(0)))
    );
    let state = apply_run(state, &first);
    let mark = state.pending_request_mark(THREAD_ID).expect("mark present");
    assert_eq!(mark.request_id, "request-1");
    assert_eq!(
        state.thread(THREAD_ID).expect("thread").status,
        THREAD_STATUS_RUNNING
    );
    assert_eq!(
        state.run(RUN_ID).expect("run").status,
        THREAD_STATUS_RUNNING
    );
    let second = decide_approval_request_pending(
        &state,
        &pending_command("cmd-pending-2", RUN_ID, "request-2", TIME_3),
    )
    .expect("second pending");
    let state = apply_run(state, &second);
    let mark = state.pending_request_mark(THREAD_ID).expect("newest mark");
    assert_eq!(mark.request_id, "request-2");
    assert_eq!(state.pending_request_count(THREAD_ID), 2);
    assert_eq!(
        state.thread(THREAD_ID).expect("thread").status,
        THREAD_STATUS_RUNNING
    );
    let end_first = decide_approval_request_ended(
        &state,
        &ended_command("cmd-end-1", "request-1", ApprovalRequestOutcome::Resolved),
    )
    .expect("end first");
    let state = apply_run(state, &end_first);
    assert_eq!(
        state
            .pending_request_mark(THREAD_ID)
            .expect("mark stays")
            .request_id,
        "request-2"
    );
    assert_eq!(
        state.thread(THREAD_ID).expect("thread").status,
        THREAD_STATUS_RUNNING
    );
    let end_second = decide_approval_request_ended(
        &state,
        &ended_command("cmd-end-2", "request-2", ApprovalRequestOutcome::Resolved),
    )
    .expect("end second");
    assert!(end_second.read_model_changes.iter().any(|change| matches!(
        change,
        ReadModelChange::Delete { kind, key }
            if kind == PENDING_REQUEST_MARK_RECORD_KIND && key == THREAD_ID
    )));
    let state = apply_run(state, &end_second);
    assert!(state.pending_request_mark(THREAD_ID).is_none());
    assert_eq!(state.pending_request_count(THREAD_ID), 0);
    assert_eq!(
        state.thread(THREAD_ID).expect("thread").status,
        THREAD_STATUS_RUNNING
    );
    assert_eq!(
        state.run(RUN_ID).expect("run").status,
        THREAD_STATUS_RUNNING
    );
}

#[test]
fn a4_b18_e18_stop_clears_pending_mark_and_keeps_running_status() {
    let state = running_state();
    let pending = decide_approval_request_pending(
        &state,
        &pending_command("cmd-pending", RUN_ID, "request-1", TIME_2),
    )
    .expect("pending");
    let state = apply_run(state, &pending);
    assert!(state.pending_request_mark(THREAD_ID).is_some());
    let stop = stop_command("cmd-stop", TIME_3);
    let decision = decide_stop_thread(&state, &stop).expect("stop");
    let next = apply_run(state, &decision);
    assert!(next.pending_request_mark(THREAD_ID).is_none());
    assert_eq!(
        next.thread(THREAD_ID).expect("thread").status,
        THREAD_STATUS_RUNNING
    );
    assert!(decision.read_model_changes.iter().any(|change| matches!(
        change,
        ReadModelChange::Delete { kind, key }
            if kind == PENDING_REQUEST_MARK_RECORD_KIND && key == THREAD_ID
    )));
}
