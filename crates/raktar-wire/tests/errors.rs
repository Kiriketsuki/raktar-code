use raktar_wire::{
    Envelope, EnvelopeKind, ErrorPayload, ErrorReason, ErrorTag, SESSION_START, Scope, WireFailure,
    decode_http, encode_http,
};
use serde_json::{Map, Value, json};

const TAG_CASES: [(ErrorTag, &str, u16, bool); 9] = [
    (ErrorTag::Unauthenticated, "unauthenticated", 401, false),
    (ErrorTag::ScopeDenied, "scope-denied", 403, false),
    (ErrorTag::InvalidRequest, "invalid-request", 400, false),
    (ErrorTag::NotFound, "not-found", 404, false),
    (ErrorTag::Conflict, "conflict", 409, false),
    (ErrorTag::PayloadTooLarge, "payload-too-large", 413, false),
    (
        ErrorTag::VersionUnsupported,
        "version-unsupported",
        426,
        false,
    ),
    (ErrorTag::Unavailable, "unavailable", 503, true),
    (ErrorTag::InternalError, "internal-error", 500, true),
];

fn details() -> Map<String, Value> {
    let mut map = Map::new();
    map.insert("required_scope".into(), json!("state-read"));
    map
}

#[test]
fn each_tag_has_its_name_status_and_retryable_flag() {
    for (tag, name, status, retryable) in TAG_CASES {
        assert_eq!(tag.as_str(), name);
        assert_eq!(tag.http_status(), status);
        assert_eq!(tag.retryable(), retryable);
        let encoded = serde_json::to_value(tag).expect("serialize tag");
        assert_eq!(encoded, json!(name));
        assert_eq!(
            serde_json::from_value::<ErrorTag>(encoded).expect("parse tag"),
            tag
        );
        let payload = ErrorPayload::new(tag, "safe message");
        assert_eq!(payload.tag, tag);
        assert_eq!(payload.message, "safe message");
        assert_eq!(payload.retryable(), retryable);
        assert!(payload.details.is_none());
    }
}

#[test]
fn error_reply_has_expected_shape_for_each_tag() {
    for (tag, name, _, retryable) in TAG_CASES {
        let payload = ErrorPayload::new(tag, "safe message");
        let payload_value = serde_json::to_value(&payload).expect("serialize payload");
        let expected_payload =
            json!({"tag": name, "message": "safe message", "retryable": retryable});
        assert_eq!(payload_value, expected_payload);
        let envelope = Envelope::new(
            EnvelopeKind::Error,
            Some("req-1".into()),
            SESSION_START,
            payload_value,
        )
        .expect("valid error envelope");
        let bytes = encode_http(&envelope).expect("encode error reply");
        let raw: Value = serde_json::from_slice(&bytes).expect("json");
        assert_eq!(
            raw,
            json!({
                "version": 1,
                "kind": "error",
                "id": "req-1",
                "name": SESSION_START,
                "payload": expected_payload
            })
        );
        let decoded = decode_http(&bytes).expect("decode error reply");
        let parsed: ErrorPayload = serde_json::from_value(decoded.payload).expect("parse payload");
        assert_eq!(parsed, payload);
    }
}

#[test]
fn error_payload_includes_details_only_when_present() {
    let payload = ErrorPayload::new(ErrorTag::ScopeDenied, "scope denied").with_details(details());
    let encoded = serde_json::to_value(&payload).expect("serialize payload");
    assert_eq!(
        encoded,
        json!({
            "tag": "scope-denied",
            "message": "scope denied",
            "retryable": false,
            "details": {"required_scope": "state-read"}
        })
    );
    let decoded: ErrorPayload = serde_json::from_value(encoded).expect("parse payload");
    assert_eq!(decoded, payload);
}

#[test]
fn not_found_error_carries_unknown_thread_reason_tag() {
    let mut reason = Map::new();
    reason.insert("reason".into(), json!("unknown-thread"));
    let payload = ErrorPayload::new(ErrorTag::NotFound, "safe message").with_details(reason);
    let encoded = serde_json::to_value(&payload).expect("serialize payload");
    assert_eq!(
        encoded,
        json!({
            "tag": "not-found",
            "message": "safe message",
            "retryable": false,
            "details": {"reason": "unknown-thread"}
        })
    );
}

#[test]
fn error_details_provide_typed_reason_and_scope_values() {
    let reason_cases = [
        ("conflict", ErrorReason::Conflict),
        ("thread-exists", ErrorReason::ThreadExists),
        ("project-exists", ErrorReason::ProjectExists),
        (
            "project-workspace-root-taken",
            ErrorReason::ProjectWorkspaceRootTaken,
        ),
        ("provider-disabled", ErrorReason::ProviderDisabled),
        ("unknown-thread", ErrorReason::UnknownThread),
        ("not-found", ErrorReason::NotFound),
        ("unknown-project", ErrorReason::UnknownProject),
        ("unknown-provider", ErrorReason::UnknownProvider),
        ("unknown-request", ErrorReason::UnknownRequest),
        ("request-ended", ErrorReason::RequestEnded),
        ("request-unavailable", ErrorReason::RequestUnavailable),
        ("invalid-request", ErrorReason::InvalidRequest),
        ("invalid-cursor", ErrorReason::InvalidCursor),
        (
            "invalid-local-agent-settings",
            ErrorReason::InvalidLocalAgentSettings,
        ),
        ("invalid-provider-id", ErrorReason::InvalidProviderId),
    ];
    for (text, expected) in reason_cases {
        assert_eq!(ErrorReason::from_wire(text), expected);
        assert_eq!(expected.as_str(), text);
        let mut details = Map::new();
        details.insert("reason".into(), json!(text));
        let payload = ErrorPayload::new(ErrorTag::NotFound, "safe message").with_details(details);
        assert_eq!(payload.reason(), Some(expected));
    }
    let future = ErrorReason::from_wire("future-reason");
    assert_eq!(future, ErrorReason::Other("future-reason".to_string()));
    assert_eq!(future.as_str(), "future-reason");

    let scope_cases = [
        ("state-read", Scope::StateRead),
        ("state-operate", Scope::StateOperate),
        ("settings-update", Scope::SettingsUpdate),
        ("providers-configure", Scope::ProvidersConfigure),
        ("files-read", Scope::FilesRead),
    ];
    for (text, expected) in scope_cases {
        assert_eq!(Scope::from_wire(text), Some(expected));
        assert_eq!(expected.as_str(), text);
        let mut details = Map::new();
        details.insert("required_scope".into(), json!(text));
        let payload =
            ErrorPayload::new(ErrorTag::ScopeDenied, "scope denied").with_details(details);
        assert_eq!(payload.required_scope(), Some(expected));
    }
    assert_eq!(Scope::from_wire("future-scope"), None);
    let plain = ErrorPayload::new(ErrorTag::Conflict, "conflict");
    assert_eq!(plain.reason(), None);
    assert_eq!(plain.required_scope(), None);
}

#[test]
fn unknown_tag_is_rejected() {
    let value = json!({"tag": "future-error", "message": "safe message", "retryable": false});
    assert!(serde_json::from_value::<ErrorPayload>(value).is_err());
    assert!(serde_json::from_value::<ErrorTag>(json!("future-error")).is_err());
}

#[test]
fn failure_values_map_to_error_tags_and_status() {
    let cases = [
        (WireFailure::TooLarge, ErrorTag::PayloadTooLarge, 413),
        (WireFailure::MalformedJson, ErrorTag::InvalidRequest, 400),
        (WireFailure::InvalidEnvelope, ErrorTag::InvalidRequest, 400),
        (
            WireFailure::VersionUnsupported,
            ErrorTag::VersionUnsupported,
            426,
        ),
    ];
    for (failure, tag, status) in cases {
        assert_eq!(failure.tag(), tag);
        assert_eq!(failure.http_status(), status);
        let payload = failure.error_payload();
        assert_eq!(payload.tag, tag);
        assert_eq!(payload.message, failure.message());
        assert_eq!(payload.retryable(), tag.retryable());
        assert!(payload.details.is_none());
    }
    assert_eq!(
        WireFailure::TooLarge.message(),
        "payload exceeds the size limit"
    );
    assert_eq!(
        WireFailure::MalformedJson.message(),
        "frame is not valid JSON"
    );
    assert_eq!(
        WireFailure::InvalidEnvelope.message(),
        "envelope is not valid"
    );
    assert_eq!(
        WireFailure::VersionUnsupported.message(),
        "wire version is not supported"
    );
}
