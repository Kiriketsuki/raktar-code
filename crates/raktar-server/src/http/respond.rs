//! HTTP response building and request boundary helpers.

use axum::body::Body;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::Response;
use raktar_wire::{
    Envelope, EnvelopeKind, ErrorPayload, ErrorTag, MAX_HTTP_BODY_BYTES, PAYLOAD_FIELD_REASON,
    PAYLOAD_FIELD_REQUIRED_SCOPE, WireFailure, encode_http_reply,
};
use serde_json::{Map, Value};

const CONTENT_TYPE_JSON: &str = "application/json";
const RETRY_AFTER_VALUE: &str = "1";
const BEARER_PREFIX: &str = "Bearer ";
const FALLBACK_INTERNAL_ERROR: &[u8] = br#"{"version":1,"kind":"error","id":null,"name":"internal","payload":{"tag":"internal-error","message":"internal server error","retryable":true}}"#;
pub const REASON_UNKNOWN_THREAD: &str = "unknown-thread";
pub const REASON_INVALID_CURSOR: &str = "invalid-cursor";
pub const REASON_WINDOW_FULL: &str = "window-full";

pub fn reply_response(id: Option<String>, name: &str, payload: Value) -> Response {
    encode_envelope(
        EnvelopeKind::Reply,
        id,
        name,
        payload,
        StatusCode::OK,
        false,
    )
}

pub fn error_response(id: Option<String>, name: &str, payload: ErrorPayload) -> Response {
    let status = status_for_tag(payload.tag);
    let retry_after = payload.tag == ErrorTag::Unavailable;
    let value = match serde_json::to_value(&payload) {
        Ok(value) => value,
        Err(_) => return fallback_internal_error(),
    };
    encode_envelope(EnvelopeKind::Error, id, name, value, status, retry_after)
}

fn encode_envelope(
    kind: EnvelopeKind,
    id: Option<String>,
    name: &str,
    payload: Value,
    status: StatusCode,
    retry_after: bool,
) -> Response {
    let envelope = match Envelope::new(kind, id, name, payload) {
        Ok(envelope) => envelope,
        Err(_) => return fallback_internal_error(),
    };
    match encode_http_reply(&envelope) {
        Ok(bytes) => json_response(status, bytes, retry_after),
        Err(_) => fallback_internal_error(),
    }
}

pub fn unavailable_response(name: &str) -> Response {
    error_response(
        None,
        name,
        ErrorPayload::new(ErrorTag::Unavailable, "the server is not ready"),
    )
}

pub fn wire_failure_response(failure: WireFailure, id: Option<String>, name: &str) -> Response {
    error_response(id, name, failure.error_payload())
}

pub fn invalid_request(id: Option<String>, name: &str, message: &str) -> Response {
    error_response(
        id,
        name,
        ErrorPayload::new(ErrorTag::InvalidRequest, message),
    )
}

pub fn unauthenticated_response(id: Option<String>, name: &str, message: &str) -> Response {
    error_response(
        id,
        name,
        ErrorPayload::new(ErrorTag::Unauthenticated, message),
    )
}

pub fn scope_denied(id: Option<String>, name: &str, required_scope: &str) -> Response {
    error_response(id, name, scope_denied_payload(required_scope))
}

pub fn scope_denied_payload(required_scope: &str) -> ErrorPayload {
    let mut details = Map::new();
    details.insert(
        PAYLOAD_FIELD_REQUIRED_SCOPE.to_string(),
        Value::String(required_scope.to_string()),
    );
    ErrorPayload::new(
        ErrorTag::ScopeDenied,
        "the session lacks the required scope",
    )
    .with_details(details)
}

pub fn reason_payload(tag: ErrorTag, message: &str, reason: &str) -> ErrorPayload {
    let mut details = Map::new();
    details.insert(
        PAYLOAD_FIELD_REASON.to_string(),
        Value::String(reason.to_string()),
    );
    ErrorPayload::new(tag, message).with_details(details)
}

pub fn conflict_with_reason(
    id: Option<String>,
    name: &str,
    reason: &str,
    message: &str,
) -> Response {
    let mut details = Map::new();
    details.insert(
        PAYLOAD_FIELD_REASON.to_string(),
        Value::String(reason.to_string()),
    );
    let payload = ErrorPayload::new(ErrorTag::Conflict, message).with_details(details);
    error_response(id, name, payload)
}

pub fn internal_error_response(id: Option<String>, name: &str) -> Response {
    error_response(
        id,
        name,
        ErrorPayload::new(
            ErrorTag::InternalError,
            "the request could not be completed",
        ),
    )
}

pub async fn read_limited_body(headers: &HeaderMap, body: Body) -> Result<Vec<u8>, WireFailure> {
    if content_length(headers).is_some_and(|length| length > MAX_HTTP_BODY_BYTES) {
        return Err(WireFailure::TooLarge);
    }
    match axum::body::to_bytes(body, MAX_HTTP_BODY_BYTES).await {
        Ok(bytes) => Ok(bytes.to_vec()),
        Err(_) => Err(WireFailure::TooLarge),
    }
}

pub fn bearer_token(headers: &HeaderMap) -> Option<String> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let token = value.strip_prefix(BEARER_PREFIX)?;
    (!token.is_empty()).then(|| token.to_string())
}

fn content_length(headers: &HeaderMap) -> Option<usize> {
    headers
        .get(header::CONTENT_LENGTH)?
        .to_str()
        .ok()?
        .parse::<usize>()
        .ok()
}

fn status_for_tag(tag: ErrorTag) -> StatusCode {
    match StatusCode::from_u16(tag.http_status()) {
        Ok(status) => status,
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR,
    }
}

fn json_response(status: StatusCode, body: Vec<u8>, retry_after: bool) -> Response {
    let mut response = Response::new(Body::from(body));
    *response.status_mut() = status;
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(CONTENT_TYPE_JSON),
    );
    if retry_after {
        headers.insert(
            header::RETRY_AFTER,
            HeaderValue::from_static(RETRY_AFTER_VALUE),
        );
    }
    response
}

fn fallback_internal_error() -> Response {
    json_response(
        StatusCode::INTERNAL_SERVER_ERROR,
        FALLBACK_INTERNAL_ERROR.to_vec(),
        false,
    )
}
