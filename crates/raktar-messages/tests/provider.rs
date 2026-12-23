use raktar_messages::{
    ErrorKind, FromValue, MessageError, ModelEntry, ProviderRecord, ProviderRecordChanged,
    ProviderStatus, SignInStatus, ToValue, VALUE_VERSION, Value, from_text, to_text, write,
};

const CHECKED_AT: &str = "2026-12-21T16:00:00Z";

fn sample_model(id: &str, name: &str, default_flag: bool) -> ModelEntry {
    ModelEntry {
        id: id.to_string(),
        name: name.to_string(),
        default_flag,
    }
}

fn sample_record() -> ProviderRecord {
    ProviderRecord {
        status: ProviderStatus::Ready,
        found: true,
        version: Some("1.2.3".to_string()),
        sign_in_status: SignInStatus::Unknown,
        message: Some("ready".to_string()),
        checked_at: CHECKED_AT.to_string(),
        models: vec![
            sample_model("model-a", "Model A", true),
            sample_model("model-b", "Model B", false),
        ],
        permission_modes: vec!["ask_first".to_string(), "unrestricted".to_string()],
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

fn without_field<T: ToValue>(value: &T, field: &str) -> String {
    let mut encoded = value.to_value();
    let Value::Record(fields) = &mut encoded else {
        panic!("test value must be a record");
    };
    fields.retain(|(name, _)| name != field);
    write(&encoded, VALUE_VERSION).expect("write record")
}

#[test]
fn provider_record_round_trips_each_status_and_sign_in_status() {
    let statuses = [
        ProviderStatus::Ready,
        ProviderStatus::Warning,
        ProviderStatus::Error,
        ProviderStatus::Disabled,
    ];
    let sign_in_statuses = [
        SignInStatus::Unknown,
        SignInStatus::Unauthenticated,
        SignInStatus::Authenticated,
    ];
    for status in statuses {
        for sign_in_status in sign_in_statuses {
            for optional in [false, true] {
                let record = ProviderRecord {
                    status,
                    found: status == ProviderStatus::Ready,
                    version: optional.then(|| "2.0.0".to_string()),
                    sign_in_status,
                    message: optional.then(|| "needs sign-in".to_string()),
                    checked_at: CHECKED_AT.to_string(),
                    models: sample_record().models,
                    permission_modes: if optional {
                        vec!["ask_first".to_string()]
                    } else {
                        Vec::new()
                    },
                };
                assert_round_trip(&record);
            }
        }
    }
    let changed = ProviderRecordChanged {
        provider_id: "local-acp".to_string(),
        record: sample_record(),
    };
    assert_round_trip(&changed);
}

#[test]
fn provider_record_accepts_missing_permission_modes() {
    let record = sample_record();
    let text = without_field(&record, "permission_modes");
    let decoded: ProviderRecord = from_text(&text).expect("decode missing modes");
    assert!(decoded.permission_modes.is_empty());
}

#[test]
fn model_entry_round_trips_default_flag_and_accepts_missing_flag() {
    assert_round_trip(&sample_model("model-a", "Model A", true));
    assert_round_trip(&sample_model("model-b", "Model B", false));
    let record = sample_record();
    let Value::Record(mut fields) = record.models[0].to_value() else {
        panic!("model entry must be a record");
    };
    fields.retain(|(name, _)| name != "default_flag");
    let text = write(&Value::Record(fields), VALUE_VERSION).expect("write entry");
    let entry: ModelEntry = from_text(&text).expect("decode missing flag");
    assert_eq!(entry, sample_model("model-a", "Model A", false));
}

#[test]
fn provider_record_decode_rejects_missing_required_fields() {
    for field in ["status", "found", "checked_at", "models"] {
        let text = without_field(&sample_record(), field);
        let error = from_text::<ProviderRecord>(&text).expect_err("missing field must fail");
        let MessageError::Value(value_error) = error else {
            panic!("missing field must be a value error");
        };
        assert_eq!(value_error.kind, ErrorKind::MissingField, "field {field}");
    }
}

#[test]
fn provider_enums_reject_unknown_tags() {
    let unknown = Value::Text("paused".to_string());
    assert_unknown_tag::<ProviderStatus>(unknown.clone());
    assert_unknown_tag::<SignInStatus>(unknown);
}

fn assert_unknown_tag<T: FromValue + std::fmt::Debug>(value: Value) {
    let text = write(&value, VALUE_VERSION).expect("write value");
    let error = from_text::<T>(&text).expect_err("unknown tag must fail");
    let MessageError::Value(value_error) = error else {
        panic!("unknown tag must be a value error");
    };
    assert_eq!(value_error.kind, ErrorKind::UnknownTag);
}
