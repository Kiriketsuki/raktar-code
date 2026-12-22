use raktar_wire::{
    ENVIRONMENT_CARD_REQUEST, Envelope, EnvelopeKind, ErrorTag, VERSION_PATH_PREFIX, WIRE_VERSION,
    WireFailure, decode_http, encode_http,
};
use serde_json::{Value, json};

#[test]
fn envelope_round_trips_each_kind() {
    let kinds = [
        (EnvelopeKind::Command, "command"),
        (EnvelopeKind::Reply, "reply"),
        (EnvelopeKind::Error, "error"),
        (EnvelopeKind::Subscribe, "subscribe"),
        (EnvelopeKind::Unsubscribe, "unsubscribe"),
        (EnvelopeKind::Snapshot, "snapshot"),
        (EnvelopeKind::Update, "update"),
        (EnvelopeKind::Marker, "marker"),
    ];
    for (kind, expected) in kinds {
        let envelope = Envelope::new(kind, Some("id-1".into()), "catalog", json!({"cursor": 3}))
            .expect("valid envelope");
        let bytes = encode_http(&envelope).expect("encode envelope");
        let raw: Value = serde_json::from_slice(&bytes).expect("json value");
        assert_eq!(
            raw,
            json!({
                "version": WIRE_VERSION,
                "kind": expected,
                "id": "id-1",
                "name": "catalog",
                "payload": {"cursor": 3}
            })
        );
        assert_eq!(decode_http(&bytes).expect("decode envelope"), envelope);
    }
}

#[test]
fn envelope_accepts_null_id() {
    let envelope = Envelope::new(
        EnvelopeKind::Reply,
        None,
        ENVIRONMENT_CARD_REQUEST,
        json!({"id": "env-1"}),
    )
    .expect("valid envelope");
    let bytes = encode_http(&envelope).expect("encode envelope");
    let raw: Value = serde_json::from_slice(&bytes).expect("json value");
    assert_eq!(raw.get("id"), Some(&Value::Null));
    assert_eq!(decode_http(&bytes).expect("decode envelope").id, None);
}

#[test]
fn envelope_ignores_unknown_fields() {
    let text = r#"{"version":1,"kind":"reply","id":"r-1","name":"session-start",
        "payload":{"scopes":[],"future":true},"future_field":{"ignored":true}}"#;
    let envelope = decode_http(text.as_bytes()).expect("decode envelope");
    assert_eq!(envelope.kind, EnvelopeKind::Reply);
    assert_eq!(envelope.payload, json!({"scopes": [], "future": true}));
}

#[test]
fn envelope_requires_each_field() {
    for field in ["version", "kind", "id", "name", "payload"] {
        let mut value = json!({
            "version": 1, "kind": "command", "id": "c-1", "name": "rename", "payload": {}
        });
        value.as_object_mut().expect("object").remove(field);
        let bytes = serde_json::to_vec(&value).expect("json");
        assert_eq!(
            decode_http(&bytes),
            Err(WireFailure::InvalidEnvelope),
            "field {field}"
        );
    }
}

#[test]
fn envelope_payload_must_be_an_object() {
    for payload in [json!(null), json!([]), json!("text"), json!(7)] {
        let text = serde_json::to_vec(&json!({
            "version": 1, "kind": "command", "id": "c-1", "name": "rename", "payload": payload
        }))
        .expect("json");
        assert_eq!(decode_http(&text), Err(WireFailure::InvalidEnvelope));
    }
    let envelope = Envelope {
        version: WIRE_VERSION,
        kind: EnvelopeKind::Command,
        id: None,
        name: "rename".into(),
        payload: json!([]),
    };
    assert_eq!(encode_http(&envelope), Err(WireFailure::InvalidEnvelope));
}

#[test]
fn unknown_kind_is_invalid_request() {
    let text = br#"{"version":1,"kind":"future","id":null,"name":"x","payload":{}}"#;
    let failure = decode_http(text).expect_err("unknown kind must fail");
    assert_eq!(failure, WireFailure::InvalidEnvelope);
    assert_eq!(failure.tag(), ErrorTag::InvalidRequest);
    assert_eq!(failure.http_status(), 400);
}

#[test]
fn wrong_version_gets_version_unsupported() {
    for version in [0, 2, 99] {
        let text = serde_json::to_vec(&json!({
            "version": version, "kind": "command", "id": "c-1", "name": "rename", "payload": {}
        }))
        .expect("json");
        let failure = decode_http(&text).expect_err("wrong version must fail");
        assert_eq!(failure, WireFailure::VersionUnsupported);
        assert_eq!(failure.tag(), ErrorTag::VersionUnsupported);
        assert_eq!(failure.http_status(), 426);
        assert!(!failure.error_payload().retryable());
    }
    assert_eq!(
        decode_http(br#"{"version":2}"#),
        Err(WireFailure::VersionUnsupported)
    );
    let envelope = Envelope {
        version: 2,
        kind: EnvelopeKind::Command,
        id: None,
        name: "rename".into(),
        payload: json!({}),
    };
    assert_eq!(encode_http(&envelope), Err(WireFailure::VersionUnsupported));
}

#[test]
fn non_integer_version_is_invalid_request() {
    let text = br#"{"version":"1","kind":"command","id":null,"name":"x","payload":{}}"#;
    assert_eq!(decode_http(text), Err(WireFailure::InvalidEnvelope));
}

#[test]
fn malformed_json_is_invalid_request() {
    for bytes in [&b"{not json"[..], &b"\xff\xfe"[..], &b""[..], &b"{} {}"[..]] {
        let failure = decode_http(bytes).expect_err("malformed json must fail");
        assert_eq!(failure, WireFailure::MalformedJson);
        assert_eq!(failure.tag(), ErrorTag::InvalidRequest);
        assert_eq!(failure.http_status(), 400);
        assert_eq!(failure.error_payload().tag, ErrorTag::InvalidRequest);
    }
    assert_eq!(decode_http(b"[]"), Err(WireFailure::InvalidEnvelope));
}

#[test]
fn version_constants_match_the_spec() {
    assert_eq!(VERSION_PATH_PREFIX, "/v1/");
    assert_eq!(WIRE_VERSION, 1);
}
