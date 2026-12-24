use raktar_messages::{
    ActivityItemChanged, ActivityItemRecord, ErrorKind, FromValue, MessageError, ToValue,
    VALUE_VERSION, Value, from_text, record_field, to_text, write,
};

fn message_body(text: &str) -> Value {
    Value::Record(vec![
        ("role".to_string(), Value::Text("assistant".to_string())),
        ("maker".to_string(), Value::Text("agent".to_string())),
        ("text".to_string(), Value::Text(text.to_string())),
        (
            "created_at".to_string(),
            Value::Text("2027-01-01T00:00:00Z".to_string()),
        ),
    ])
}

fn sample_item(with_optional: bool) -> ActivityItemRecord {
    ActivityItemRecord {
        item_id: "message-1".to_string(),
        thread_id: "thread-1".to_string(),
        run_id: with_optional.then(|| "run-1".to_string()),
        attempt_id: with_optional.then(|| "attempt-1".to_string()),
        ordinal: 4,
        item_type: "message".to_string(),
        status: "completed".to_string(),
        body: message_body("Hello"),
        updated_at: "2027-01-01T00:00:00Z".to_string(),
    }
}

fn round_trip<T>(value: &T)
where
    T: ToValue + FromValue + PartialEq + std::fmt::Debug,
{
    let text = to_text(value).expect("encode");
    assert!(text.starts_with(&format!("rkm1 {VALUE_VERSION} ")));
    let decoded: T = from_text(&text).expect("decode");
    assert_eq!(decoded, *value);
}

#[test]
fn activity_item_record_round_trips_the_message_body_and_optional_run() {
    for with_optional in [true, false] {
        let item = sample_item(with_optional);
        round_trip(&item);
        let value = item.to_value();
        assert!(record_field(&value, "type").is_ok());
        assert!(record_field(&value, "item_type").is_err());
    }
}

#[test]
fn activity_item_changed_round_trips_with_and_without_continues_from() {
    let payload = ActivityItemChanged {
        item: sample_item(true),
        continues_from: Some(42),
    };
    round_trip(&payload);
    assert!(record_field(&payload.to_value(), "continues_from").is_ok());
    let payload = ActivityItemChanged {
        item: sample_item(false),
        continues_from: None,
    };
    round_trip(&payload);
    assert!(record_field(&payload.to_value(), "continues_from").is_err());
}

#[test]
fn b120_restart_notice_activity_item_round_trips_with_warning_mark() {
    let item = ActivityItemRecord {
        item_id: "run-1:restart-notice".to_string(),
        thread_id: "thread-1".to_string(),
        run_id: Some("run-1".to_string()),
        attempt_id: None,
        ordinal: 9,
        item_type: "notice".to_string(),
        status: "completed".to_string(),
        body: Value::Record(vec![
            (
                "text".to_string(),
                Value::Text("The server restarted before the work was done.".to_string()),
            ),
            ("mark".to_string(), Value::Text("warning".to_string())),
            (
                "created_at".to_string(),
                Value::Text("2027-01-01T00:00:00Z".to_string()),
            ),
        ]),
        updated_at: "2027-01-01T00:00:00Z".to_string(),
    };
    round_trip(&item);
    let payload = ActivityItemChanged {
        item,
        continues_from: None,
    };
    round_trip(&payload);
}

#[test]
fn activity_item_body_must_be_a_record() {
    let mut value = sample_item(true).to_value();
    let Value::Record(fields) = &mut value else {
        panic!("item must be a record");
    };
    for field in fields.iter_mut() {
        if field.0 == "body" {
            field.1 = Value::Text("not a record".to_string());
        }
    }
    let text = write(&value, VALUE_VERSION).expect("write");
    let error = from_text::<ActivityItemRecord>(&text).expect_err("bad body");
    let MessageError::Value(value_error) = error else {
        panic!("bad body must be a value error");
    };
    assert_eq!(value_error.kind, ErrorKind::WrongKind);
}

#[test]
fn b80_activity_item_record_round_trips_optional_attempt_id() {
    let with_attempt = sample_item(true);
    round_trip(&with_attempt);
    let value = with_attempt.to_value();
    assert_eq!(
        record_field(&value, "attempt_id"),
        Ok(&Value::Text("attempt-1".to_string()))
    );

    let without_attempt = sample_item(false);
    round_trip(&without_attempt);
    assert!(record_field(&without_attempt.to_value(), "attempt_id").is_err());

    let mut legacy = with_attempt.to_value();
    let Value::Record(fields) = &mut legacy else {
        panic!("item must be a record");
    };
    fields.retain(|(name, _)| name != "attempt_id");
    let text = write(&legacy, VALUE_VERSION).expect("write");
    let decoded: ActivityItemRecord = from_text(&text).expect("decode without attempt_id");
    assert_eq!(decoded.attempt_id, None);
}
