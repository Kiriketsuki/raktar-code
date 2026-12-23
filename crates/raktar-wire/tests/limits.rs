use raktar_wire::{
    CATALOG_REPLAY_MAX_BYTES, CATALOG_REPLAY_MAX_EVENTS, Envelope, EnvelopeKind, ErrorTag,
    FrameKind, MAX_HTTP_BODY_BYTES, MAX_SOCKET_FRAME_BYTES, THREAD_REPLAY_MAX_BYTES,
    THREAD_REPLAY_MAX_EVENTS, WireFailure, decode_frame, decode_http, decode_http_reply,
    decode_socket, encode_frame, encode_http, encode_http_reply, encode_socket,
};
use serde_json::{Value, json};

const PREFIX: &str = r#"{"version":1,"kind":"command","id":null,"name":"n","payload":{"data":""#;
const SUFFIX: &str = r#""}}"#;

fn frame_of_size(size: usize) -> Vec<u8> {
    let fill = size - PREFIX.len() - SUFFIX.len();
    let mut bytes = Vec::with_capacity(size);
    bytes.extend_from_slice(PREFIX.as_bytes());
    bytes.extend(std::iter::repeat_n(b'a', fill));
    bytes.extend_from_slice(SUFFIX.as_bytes());
    assert_eq!(bytes.len(), size);
    bytes
}

fn envelope_with_data_bytes(fill: usize) -> Envelope {
    Envelope::new(
        EnvelopeKind::Command,
        None,
        "n",
        json!({"data": "a".repeat(fill)}),
    )
    .expect("valid envelope")
}

#[test]
fn spec_default_limits_are_exported() {
    assert_eq!(MAX_HTTP_BODY_BYTES, 1024 * 1024);
    assert_eq!(MAX_SOCKET_FRAME_BYTES, 8 * 1024 * 1024);
    assert_eq!(CATALOG_REPLAY_MAX_EVENTS, 1_000);
    assert_eq!(CATALOG_REPLAY_MAX_BYTES, 8 * 1024 * 1024);
    assert_eq!(THREAD_REPLAY_MAX_EVENTS, 128);
    assert_eq!(THREAD_REPLAY_MAX_BYTES, 1024 * 1024);
    assert_eq!(FrameKind::Http.max_bytes(), MAX_HTTP_BODY_BYTES);
    assert_eq!(FrameKind::Socket.max_bytes(), MAX_SOCKET_FRAME_BYTES);
}

#[test]
fn http_body_at_limit_is_accepted() {
    let bytes = frame_of_size(MAX_HTTP_BODY_BYTES);
    let envelope = decode_http(&bytes).expect("body at limit must pass");
    let Value::Object(payload) = envelope.payload else {
        panic!("payload must be object");
    };
    let data_len = payload.get("data").and_then(Value::as_str).map(str::len);
    assert_eq!(
        data_len,
        Some(MAX_HTTP_BODY_BYTES - PREFIX.len() - SUFFIX.len())
    );
}

#[test]
fn http_body_over_limit_is_payload_too_large() {
    let bytes = frame_of_size(MAX_HTTP_BODY_BYTES + 1);
    let failure = decode_http(&bytes).expect_err("oversize body must fail");
    assert_eq!(failure, WireFailure::TooLarge);
    assert_eq!(failure.tag(), ErrorTag::PayloadTooLarge);
    assert_eq!(failure.http_status(), 413);
    assert!(!failure.error_payload().retryable());
}

#[test]
fn socket_frame_limits_are_checked() {
    let at_limit = frame_of_size(MAX_SOCKET_FRAME_BYTES);
    decode_socket(&at_limit).expect("socket frame at limit must pass");
    decode_frame(&at_limit, FrameKind::Socket).expect("socket frame at limit must pass");
    let over_limit = frame_of_size(MAX_SOCKET_FRAME_BYTES + 1);
    let failure = decode_socket(&over_limit).expect_err("oversize frame must fail");
    assert_eq!(failure, WireFailure::TooLarge);
    assert_eq!(failure.tag(), ErrorTag::PayloadTooLarge);
    assert_eq!(failure.http_status(), 413);
    let http_failure = decode_frame(&over_limit, FrameKind::Http).expect_err("http fails too");
    assert_eq!(http_failure, WireFailure::TooLarge);
}

#[test]
fn encode_respects_each_frame_limit() {
    let fill = MAX_HTTP_BODY_BYTES - PREFIX.len() - SUFFIX.len();
    let at_http_limit = envelope_with_data_bytes(fill);
    let bytes = encode_http(&at_http_limit).expect("encode at limit");
    assert_eq!(bytes.len(), MAX_HTTP_BODY_BYTES);
    let over_http_limit = envelope_with_data_bytes(fill + 1);
    assert_eq!(encode_http(&over_http_limit), Err(WireFailure::TooLarge));
    encode_socket(&over_http_limit).expect("socket frame has a larger limit");

    let socket_fill = MAX_SOCKET_FRAME_BYTES - PREFIX.len() - SUFFIX.len();
    let at_socket_limit = envelope_with_data_bytes(socket_fill);
    let bytes = encode_socket(&at_socket_limit).expect("encode socket at limit");
    assert_eq!(bytes.len(), MAX_SOCKET_FRAME_BYTES);
    let over_socket_limit = envelope_with_data_bytes(socket_fill + 1);
    assert_eq!(
        encode_socket(&over_socket_limit),
        Err(WireFailure::TooLarge)
    );
    assert_eq!(
        encode_frame(&at_socket_limit, FrameKind::Http),
        Err(WireFailure::TooLarge)
    );
}

#[test]
fn b5_http_reply_has_no_body_size_limit() {
    let fill = MAX_HTTP_BODY_BYTES + 1;
    let reply = Envelope::new(
        EnvelopeKind::Reply,
        None,
        "n",
        json!({"data": "a".repeat(fill)}),
    )
    .expect("valid reply");
    assert_eq!(encode_http(&reply), Err(WireFailure::TooLarge));
    let bytes = encode_http_reply(&reply).expect("reply has no body bound");
    assert!(bytes.len() > MAX_HTTP_BODY_BYTES);
    assert_eq!(decode_http(&bytes), Err(WireFailure::TooLarge));
    assert_eq!(decode_http_reply(&bytes).expect("decode reply"), reply);
}
