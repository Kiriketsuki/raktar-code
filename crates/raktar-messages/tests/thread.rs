use raktar_messages::{
    ErrorKind, FromValue, MessageError, ThreadRecord, ToValue, VALUE_VERSION, Value, from_text,
    to_text, write,
};

const TIME: &str = "2026-12-21T16:00:00Z";

fn sample_record(retired_at: Option<&str>, deleted_at: Option<&str>) -> ThreadRecord {
    ThreadRecord {
        thread_id: "thread-1".to_string(),
        project_id: "project-1".to_string(),
        title: "First thread".to_string(),
        status: "idle".to_string(),
        provider: "local-acp".to_string(),
        model: "default".to_string(),
        permission_mode: "unrestricted".to_string(),
        work_style: "normal_work".to_string(),
        retired: retired_at.is_some(),
        retired_at: retired_at.map(str::to_string),
        created_at: TIME.to_string(),
        updated_at: TIME.to_string(),
        last_visited_at: None,
        deleted_at: deleted_at.map(str::to_string),
    }
}

fn assert_round_trip<T>(value: &T)
where
    T: ToValue + FromValue + PartialEq + std::fmt::Debug,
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
fn thread_record_round_trips_active_retired_and_deleted_values() {
    assert_round_trip(&sample_record(None, None));
    assert_round_trip(&sample_record(Some(TIME), None));
    assert_round_trip(&sample_record(Some(TIME), Some(TIME)));
}

#[test]
fn thread_record_decode_accepts_missing_optional_fields() {
    for field in ["retired_at", "last_visited_at", "deleted_at"] {
        let mut encoded = sample_record(None, None).to_value();
        let Value::Record(fields) = &mut encoded else {
            panic!("thread record must be a record");
        };
        fields.retain(|(name, _)| name != field);
        let text = write(&encoded, VALUE_VERSION).expect("write record");
        let decoded: ThreadRecord = from_text(&text).expect("decode record");
        assert_eq!(decoded, sample_record(None, None));
    }
}

#[test]
fn thread_record_decode_rejects_missing_required_fields() {
    for field in [
        "thread_id",
        "project_id",
        "title",
        "status",
        "provider",
        "model",
        "permission_mode",
        "work_style",
        "retired",
        "created_at",
        "updated_at",
    ] {
        let mut encoded = sample_record(None, None).to_value();
        let Value::Record(fields) = &mut encoded else {
            panic!("thread record must be a record");
        };
        fields.retain(|(name, _)| name != field);
        let text = write(&encoded, VALUE_VERSION).expect("write record");
        let error = from_text::<ThreadRecord>(&text).expect_err("missing field must fail");
        let MessageError::Value(value_error) = error else {
            panic!("missing field must be a value error");
        };
        assert_eq!(value_error.kind, ErrorKind::MissingField, "field {field}");
    }
}
