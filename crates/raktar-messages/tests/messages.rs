use raktar_messages::{
    ActionRequest, ActionStatus, ActionTimes, CommandRecordResult, CommandStatus, CommitBatch,
    ErrorKind, Event, FromValue, MessageError, ReadModelChange, ToValue, VALUE_VERSION, Value,
    from_text, to_text, write,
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
        turn_step_id: with_optional.then(|| "turn-step-1".to_string()),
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

fn assert_missing_field<T>(value: &T, field: &str)
where
    T: ToValue + FromValue + std::fmt::Debug,
{
    let mut encoded = value.to_value();
    let Value::Record(fields) = &mut encoded else {
        panic!("test value must be a record");
    };
    fields.retain(|(name, _)| name != field);
    let text = write(&encoded, VALUE_VERSION).expect("write record");
    let error = from_text::<T>(&text).expect_err("missing field must fail");
    let MessageError::Value(value_error) = error else {
        panic!("missing field must be a value error");
    };
    assert_eq!(value_error.kind, ErrorKind::MissingField, "field {field}");
}

fn assert_unknown_tag<T>(value: Value)
where
    T: FromValue + std::fmt::Debug,
{
    let text = write(&value, VALUE_VERSION).expect("write value");
    let error = from_text::<T>(&text).expect_err("unknown tag must fail");
    let MessageError::Value(value_error) = error else {
        panic!("unknown tag must be a value error");
    };
    assert_eq!(value_error.kind, ErrorKind::UnknownTag);
}

fn sample_accepted_result() -> CommandRecordResult {
    CommandRecordResult {
        status: CommandStatus::Accepted,
        outcome_sequence: 12,
        error: None,
    }
}

fn sample_batch() -> CommitBatch {
    CommitBatch {
        command_id: "cmd-1".to_string(),
        target_kind: "environment".to_string(),
        target_id: "env-1".to_string(),
        events: vec![sample_event(true), sample_event(false)],
        read_model_changes: vec![
            ReadModelChange::Put {
                kind: "environment_setting".to_string(),
                key: "display_name".to_string(),
                record_text: "rkm1 1 {\"display_name\":\"Desk\"}".to_string(),
                thread_id: None,
                place: None,
            },
            ReadModelChange::Delete {
                kind: "environment_setting".to_string(),
                key: "old".to_string(),
            },
        ],
        queued_actions: vec![sample_action(true), sample_action(false)],
    }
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
        thread_id: None,
        place: None,
    };
    let delete = ReadModelChange::Delete {
        kind: "environment_setting".to_string(),
        key: "display_name".to_string(),
    };
    assert_round_trip(&put);
    assert_round_trip(&delete);
    let located = ReadModelChange::Put {
        kind: "activity_item".to_string(),
        key: "item-1".to_string(),
        record_text: "rkm1 1 \"item\"".to_string(),
        thread_id: Some("thread-1".to_string()),
        place: Some(7),
    };
    assert_round_trip(&located);
}

#[test]
fn read_model_change_put_decodes_without_the_optional_thread_and_place() {
    let old = Value::Variant {
        tag: "put".to_string(),
        value: Box::new(Value::Record(vec![
            (
                "kind".to_string(),
                Value::Text("thread".to_string()),
            ),
            ("key".to_string(), Value::Text("t1".to_string())),
            (
                "record_text".to_string(),
                Value::Text("rkm1 1 \"record\"".to_string()),
            ),
        ])),
    };
    let text = write(&old, VALUE_VERSION).expect("write old put");
    let decoded: ReadModelChange = from_text(&text).expect("decode old put");
    assert_eq!(
        decoded,
        ReadModelChange::Put {
            kind: "thread".to_string(),
            key: "t1".to_string(),
            record_text: "rkm1 1 \"record\"".to_string(),
            thread_id: None,
            place: None,
        }
    );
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
    let accepted = sample_accepted_result();
    let rejected = CommandRecordResult {
        status: CommandStatus::Rejected,
        outcome_sequence: 12,
        error: Some("display name is empty".to_string()),
    };
    assert_round_trip(&accepted);
    assert_round_trip(&rejected);
}

#[test]
fn commit_batch_round_trips_ordered_content() {
    let batch = sample_batch();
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

#[test]
fn decode_rejects_missing_required_fields() {
    assert_missing_field(&sample_event(true), "payload");
    assert_missing_field(&sample_action(true), "times");
    assert_missing_field(&sample_action(true).times, "updated_at");
    assert_missing_field(&sample_accepted_result(), "outcome_sequence");
    assert_missing_field(&sample_batch(), "queued_actions");
}

#[test]
fn decode_rejects_unknown_variant_tags() {
    assert_unknown_tag::<ReadModelChange>(Value::Variant {
        tag: "upsert".to_string(),
        value: Box::new(Value::Record(Vec::new())),
    });
    assert_unknown_tag::<ActionStatus>(Value::Text("paused".to_string()));
    assert_unknown_tag::<CommandStatus>(Value::Text("pending".to_string()));
}
