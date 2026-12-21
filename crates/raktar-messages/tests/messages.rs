use raktar_messages::{
    ActionRequest, ActionStatus, ActionTimes, CommandRecordResult, CommandStatus, CommitBatch,
    Event, MessageError, ReadModelChange, VALUE_VERSION, Value, from_text, to_text,
};

fn sample_event(with_optional: bool) -> Event {
    Event {
        event_sequence: 7,
        event_id: "evt-1".to_string(),
        command_id: with_optional.then(|| "cmd-1".to_string()),
        stream: "thread:thread-1".to_string(),
        stream_position: 3,
        event_type: "thread.created".to_string(),
        occurred_at: "2026-12-21T16:00:00Z".to_string(),
        run_id: with_optional.then(|| "run-1".to_string()),
        node_id: with_optional.then(|| "node-1".to_string()),
        payload: Value::Record(vec![(
            "title".to_string(),
            Value::Text("first".to_string()),
        )]),
    }
}

fn sample_action(with_runtime: bool) -> ActionRequest {
    ActionRequest {
        action_id: "act-1".to_string(),
        command_id: "cmd-1".to_string(),
        thread_id: "thread-1".to_string(),
        kind: "start_turn".to_string(),
        request_body: Value::Record(vec![(
            "message_id".to_string(),
            Value::Text("msg-1".to_string()),
        )]),
        status: if with_runtime {
            ActionStatus::Running
        } else {
            ActionStatus::Pending
        },
        attempt_count: if with_runtime { 2 } else { 0 },
        available_at: "2026-12-21T16:00:00Z".to_string(),
        owner: with_runtime.then(|| "worker-1".to_string()),
        times: ActionTimes {
            created_at: "2026-12-21T16:00:00Z".to_string(),
            updated_at: "2026-12-21T16:00:01Z".to_string(),
            completed_at: with_runtime.then(|| "2026-12-21T16:00:02Z".to_string()),
        },
        last_error: with_runtime.then(|| "timeout".to_string()),
    }
}

fn assert_round_trip<T>(value: &T)
where
    T: raktar_messages::ToValue + raktar_messages::FromValue + PartialEq + std::fmt::Debug,
{
    let text = to_text(value).expect("write message");
    assert!(
        text.starts_with(&format!("rkm1 {VALUE_VERSION} ")),
        "text must carry the value version: {text}"
    );
    let decoded: T = from_text(&text).expect("read message");
    assert_eq!(decoded, *value);
}

#[test]
fn value_version_is_one() {
    assert_eq!(VALUE_VERSION, 1);
}

#[test]
fn event_round_trips_with_optional_fields() {
    for with_optional in [true, false] {
        assert_round_trip(&sample_event(with_optional));
    }
}

#[test]
fn read_model_change_round_trips_put_and_delete() {
    let put = ReadModelChange::Put {
        kind: "environment_setting".to_string(),
        key: "display_name".to_string(),
        record_text: "rkm1 1 {\"display_name\":\"Desk\"}".to_string(),
    };
    let delete = ReadModelChange::Delete {
        kind: "environment_setting".to_string(),
        key: "display_name".to_string(),
    };
    assert_round_trip(&put);
    assert_round_trip(&delete);
}

#[test]
fn queued_action_request_round_trips_each_status() {
    for status in [
        ActionStatus::Pending,
        ActionStatus::Running,
        ActionStatus::Succeeded,
        ActionStatus::Failed,
        ActionStatus::Cancelled,
    ] {
        let mut action = sample_action(false);
        action.status = status;
        assert_round_trip(&action);
    }
    assert_round_trip(&sample_action(true));
}

#[test]
fn command_record_result_round_trips_accepted_and_rejected() {
    let accepted = CommandRecordResult {
        status: CommandStatus::Accepted,
        result_sequence: 12,
        error: None,
    };
    let rejected = CommandRecordResult {
        status: CommandStatus::Rejected,
        result_sequence: 12,
        error: Some("display name is empty".to_string()),
    };
    assert_round_trip(&accepted);
    assert_round_trip(&rejected);
}

#[test]
fn commit_batch_round_trips_ordered_content() {
    let batch = CommitBatch {
        command_id: "cmd-1".to_string(),
        target_kind: "environment".to_string(),
        target_id: "env-1".to_string(),
        events: vec![sample_event(true), sample_event(false)],
        read_model_changes: vec![
            ReadModelChange::Put {
                kind: "environment_setting".to_string(),
                key: "display_name".to_string(),
                record_text: "rkm1 1 {\"display_name\":\"Desk\"}".to_string(),
            },
            ReadModelChange::Delete {
                kind: "environment_setting".to_string(),
                key: "old".to_string(),
            },
        ],
        queued_actions: vec![sample_action(true), sample_action(false)],
    };
    assert_round_trip(&batch);
}

#[test]
fn codec_reports_errors_as_values() {
    let error = from_text::<Event>("rkm1 2 u1").expect_err("wrong version");
    assert_eq!(
        error,
        MessageError::UnsupportedValueVersion {
            found: 2,
            expected: VALUE_VERSION,
        }
    );
    let error = from_text::<Event>("rkm1 1 u1").expect_err("wrong value kind");
    assert!(matches!(error, MessageError::Value(_)));
    let error = from_text::<Event>("bad").expect_err("bad text");
    assert!(matches!(error, MessageError::Read(_)));
}
