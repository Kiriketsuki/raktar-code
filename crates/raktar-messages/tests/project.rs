use raktar_messages::{
    ErrorKind, FromValue, MessageError, ProjectRecord, ToValue, VALUE_VERSION, Value, from_text,
    to_text, write,
};

const TIME: &str = "2026-12-21T16:00:00Z";

fn sample_record(deleted_at: Option<&str>) -> ProjectRecord {
    ProjectRecord {
        project_id: "project-1".to_string(),
        title: "Work Folder".to_string(),
        workspace_root: "C:\\work\\folder".to_string(),
        created_at: TIME.to_string(),
        updated_at: TIME.to_string(),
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
fn project_record_round_trips_with_and_without_deleted_at() {
    assert_round_trip(&sample_record(None));
    assert_round_trip(&sample_record(Some(TIME)));
}

#[test]
fn project_record_decode_accepts_missing_deleted_at() {
    let mut encoded = sample_record(None).to_value();
    let Value::Record(fields) = &mut encoded else {
        panic!("project record must be a record");
    };
    fields.retain(|(name, _)| name != "deleted_at");
    let text = write(&encoded, VALUE_VERSION).expect("write record");
    let decoded: ProjectRecord = from_text(&text).expect("decode record");
    assert_eq!(decoded, sample_record(None));
}

#[test]
fn project_record_decode_rejects_missing_required_fields() {
    for field in [
        "project_id",
        "title",
        "workspace_root",
        "created_at",
        "updated_at",
    ] {
        let mut encoded = sample_record(None).to_value();
        let Value::Record(fields) = &mut encoded else {
            panic!("project record must be a record");
        };
        fields.retain(|(name, _)| name != field);
        let text = write(&encoded, VALUE_VERSION).expect("write record");
        let error = from_text::<ProjectRecord>(&text).expect_err("missing field must fail");
        let MessageError::Value(value_error) = error else {
            panic!("missing field must be a value error");
        };
        assert_eq!(value_error.kind, ErrorKind::MissingField, "field {field}");
    }
}
