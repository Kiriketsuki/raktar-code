use super::*;
use crate::approval::{ApprovalRequest, ApprovalToolKind, ChangedPaths};
use serde_json::json;

fn active_request(state: &SharedState, call_id: &str) -> ApprovalRequest {
    let mut inner = state.lock();
    inner
        .active_turn
        .as_mut()
        .expect("active turn")
        .changed_paths
        .approval_request("r".to_owned(), call_id)
}

#[test]
// Spec 05 B200 and B201.
fn comparison_update_without_readable_session_id_marks_named_call() {
    for session_id in [None, Some(json!(7))] {
        let state = SharedState::new();
        {
            let mut inner = state.lock();
            inner.session_id = Some("s".to_owned());
        }
        let (tx, _rx) = mpsc::unbounded();
        state.start_turn(tx).expect("start turn");
        state.record_raw(
            false,
            &json!({
                "sessionId": "s",
                "update": {
                    "sessionUpdate": "tool_call",
                    "toolCallId": "c",
                    "title": "Edit",
                    "kind": "edit",
                    "locations": [{"path": "/tmp/inside.txt"}],
                },
            }),
        );
        let mut params = serde_json::Map::new();
        params.insert(
            "update".to_owned(),
            json!({
                "sessionUpdate": "tool_call_update",
                "toolCallId": "c",
                "kind": "read",
                "locations": [{"path": "/tmp/inside.txt"}],
            }),
        );
        if let Some(session_id) = &session_id {
            params.insert("sessionId".to_owned(), session_id.clone());
        }
        state.record_raw(false, &serde_json::Value::Object(params));
        let request = active_request(&state, "c");
        assert_eq!(request.tool_kind, ApprovalToolKind::Edit);
        assert_eq!(request.changed_paths, ChangedPaths::Unknown);
        assert!(request.paths_unknown);
    }
}

#[test]
// Spec 05 B201: between turns, an unnamed message counts for nothing.
fn b201_between_turns_unnamed_message_counts_for_nothing() {
    let state = SharedState::new();
    {
        let mut inner = state.lock();
        inner.session_id = Some("s".to_owned());
    }
    let (tx, _rx) = mpsc::unbounded();
    state.start_turn(tx).expect("start first turn");
    state.record_raw(
        false,
        &json!({
            "sessionId": "s",
            "update": {
                "sessionUpdate": "tool_call",
                "toolCallId": "c",
                "title": "Edit",
                "kind": "edit",
                "locations": [{"path": "/tmp/inside.txt"}],
            },
        }),
    );
    state.end_turn();
    state.record_raw(
        false,
        &json!({
            "sessionId": "s",
            "update": {
                "sessionUpdate": "tool_call_update",
                "kind": "read",
                "locations": [{"path": "/tmp/inside.txt"}],
            },
        }),
    );
    let (tx, _rx) = mpsc::unbounded();
    state.start_turn(tx).expect("start second turn");
    state.record_raw(
        false,
        &json!({
            "sessionId": "s",
            "update": {
                "sessionUpdate": "tool_call",
                "toolCallId": "c",
                "title": "Edit",
                "kind": "edit",
                "locations": [{"path": "/tmp/inside.txt"}],
            },
        }),
    );
    state.record_raw(
        true,
        &json!({"sessionId": "s", "toolCall": {"toolCallId": "c"}}),
    );
    let request = active_request(&state, "c");
    assert_eq!(request.tool_kind, ApprovalToolKind::Edit);
    assert_eq!(
        request.changed_paths,
        ChangedPaths::Known(vec!["/tmp/inside.txt".to_owned()])
    );
    assert!(!request.paths_unknown);
}

#[test]
// Spec 05 B201: between turns, a named damaged message marks that call.
fn b201_between_turns_named_message_marks_that_call() {
    let state = SharedState::new();
    {
        let mut inner = state.lock();
        inner.session_id = Some("s".to_owned());
    }
    state.record_raw(
        false,
        &json!({
            "sessionId": "s",
            "update": {
                "sessionUpdate": "tool_call_update",
                "toolCallId": "c",
                "title": 9,
            },
        }),
    );
    let (tx, _rx) = mpsc::unbounded();
    state.start_turn(tx).expect("start turn");
    state.record_raw(
        false,
        &json!({
            "sessionId": "s",
            "update": {
                "sessionUpdate": "tool_call",
                "toolCallId": "c",
                "title": "Edit",
                "kind": "edit",
                "locations": [{"path": "/tmp/inside.txt"}],
            },
        }),
    );
    state.record_raw(
        true,
        &json!({"sessionId": "s", "toolCall": {"toolCallId": "c"}}),
    );
    let request = active_request(&state, "c");
    assert_eq!(request.changed_paths, ChangedPaths::Unknown);
    assert!(request.paths_unknown);
}

#[test]
// Spec 05 B193: call data ends with the turn.
fn b193_call_data_ends_with_the_turn() {
    let state = SharedState::new();
    {
        let mut inner = state.lock();
        inner.session_id = Some("s".to_owned());
    }
    let (tx, _rx) = mpsc::unbounded();
    state.start_turn(tx).expect("start first turn");
    state.record_raw(
        false,
        &json!({
            "sessionId": "s",
            "update": {
                "sessionUpdate": "tool_call",
                "toolCallId": "1",
                "title": "Read",
                "kind": "read",
                "locations": [{"path": "/tmp/inside.txt"}],
            },
        }),
    );
    state.end_turn();
    let (tx, _rx) = mpsc::unbounded();
    state.start_turn(tx).expect("start second turn");
    state.record_raw(
        true,
        &json!({
            "sessionId": "s",
            "toolCall": {"toolCallId": "1"},
        }),
    );
    let request = active_request(&state, "1");
    assert_eq!(request.tool_kind, ApprovalToolKind::Other);
    assert_eq!(request.changed_paths, ChangedPaths::Unknown);
}

#[test]
fn pending_cancel_waiter_wakes_on_response_and_skips_when_already_answered() {
    let state = SharedState::new();
    let (tx, _rx) = mpsc::unbounded();
    state.start_turn(tx).expect("start turn");
    {
        let mut inner = state.lock();
        inner.cancel_delivery = CancelDelivery::Pending;
    }
    let mut waiter = state
        .take_pending_cancel_waiter()
        .expect("pending cancel waiter");
    assert!(state.take_pending_cancel_waiter().is_none());
    state.note_response_received();
    assert!(matches!(waiter.try_recv(), Ok(Some(()))));
    let (tx, _rx) = mpsc::unbounded();
    state.end_turn();
    state.start_turn(tx).expect("start second turn");
    state.note_response_received();
    assert!(state.take_pending_cancel_waiter().is_none());
}
