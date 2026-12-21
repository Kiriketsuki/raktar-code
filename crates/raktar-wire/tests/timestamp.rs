use raktar_wire::Timestamp;
use serde_json::json;

#[test]
fn timestamp_accepts_rfc3339_utc_text() {
    let value = Timestamp::new("2026-12-21T16:00:00Z").expect("good timestamp");
    assert_eq!(value.as_str(), "2026-12-21T16:00:00Z");
    let encoded = serde_json::to_value(&value).expect("serialize timestamp");
    assert_eq!(encoded, json!("2026-12-21T16:00:00Z"));
    let decoded: Timestamp =
        serde_json::from_value(json!("2026-12-21T16:00:00Z")).expect("parse timestamp");
    assert_eq!(decoded, value);
    let fractional = Timestamp::new("2026-12-21T16:00:00.250Z").expect("fractional timestamp");
    assert_eq!(fractional.as_str(), "2026-12-21T16:00:00.250Z");
}

#[test]
fn timestamp_rejects_bad_forms() {
    for text in [
        "",
        "2026-12-21 16:00:00Z",
        "2026-12-21T16:00:00",
        "2026-12-21T16:00:00+00:00",
        "2026-13-21T16:00:00Z",
        "2026-12-32T16:00:00Z",
        "2026-12-21T24:00:00Z",
        "2026-12-21T16:60:00Z",
        "2026-12-21T16:00:00.Z",
        "not-a-timestamp",
    ] {
        assert!(Timestamp::new(text).is_err(), "bad form {text}");
        let parsed = serde_json::from_value::<Timestamp>(json!(text));
        assert!(parsed.is_err(), "bad serde {text}");
    }
}

#[test]
fn timestamp_rejects_a_number() {
    let parsed = serde_json::from_value::<Timestamp>(json!(1_735_000_000));
    assert!(parsed.is_err());
}
