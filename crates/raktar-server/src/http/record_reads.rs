//! Provider record read and startup report read routes of spec 02 B211.

use axum::body::Body;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::Response;
use raktar_wire::{
    EnvelopeKind, PAYLOAD_FIELD_PROVIDER_RECORDS, PAYLOAD_FIELD_STARTUP_REPORT,
    PROVIDER_RECORD_READ, STARTUP_REPORT_READ,
};
use serde_json::{Value, json};

use super::id_limit::{ID_TOO_LONG_MESSAGE, id_within_limit};
use super::respond;
use super::routes;
use super::session::SCOPE_STATE_READ;
use super::state::HttpState;
use crate::environment_parts;

const INVALID_ENVELOPE_MESSAGE: &str = "the request envelope is not valid";
const INVALID_PAYLOAD_MESSAGE: &str = "the request payload is not valid";
const UNKNOWN_OPERATION_MESSAGE: &str = "unknown read operation";
const COMMAND_TASK_UNAVAILABLE_TAG: &str = "command-task-unavailable";
const PROVIDER_RECORDS_ENCODE_TAG: &str = "provider-records-encode-failed";
const STARTUP_REPORT_ENCODE_TAG: &str = "startup-report-encode-failed";

struct ReadRequest {
    id: Option<String>,
    name: String,
}

/// Serve the provider record read with the `state-read` scope (spec 06 B49 to B51).
pub(super) async fn provider_record_read_route(
    State(state): State<HttpState>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let request = match prepare_read(&state, &headers, body, PROVIDER_RECORD_READ).await {
        Ok(request) => request,
        Err(response) => return response,
    };
    let Some(commands) = state.command_handle() else {
        return state.failed(COMMAND_TASK_UNAVAILABLE_TAG, request.id, &request.name);
    };
    let records = match environment_parts::provider_records(&commands.store_handle()).await {
        Ok(records) => records,
        Err(error) => return state.failed(error.tag(), request.id, &request.name),
    };
    let Ok(records_json) = serde_json::to_value(records) else {
        return state.failed(PROVIDER_RECORDS_ENCODE_TAG, request.id, &request.name);
    };
    respond::reply_response(
        request.id,
        &request.name,
        json!({ PAYLOAD_FIELD_PROVIDER_RECORDS: records_json }),
    )
}

/// Serve the startup report read with the `state-read` scope (spec 07 and spec 02 B211).
pub(super) async fn startup_report_read_route(
    State(state): State<HttpState>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let request = match prepare_read(&state, &headers, body, STARTUP_REPORT_READ).await {
        Ok(request) => request,
        Err(response) => return response,
    };
    let Some(commands) = state.command_handle() else {
        return state.failed(COMMAND_TASK_UNAVAILABLE_TAG, request.id, &request.name);
    };
    let report = match environment_parts::startup_report(&commands.store_handle()).await {
        Ok(report) => report,
        Err(error) => return state.failed(error.tag(), request.id, &request.name),
    };
    let Ok(report_json) = serde_json::to_value(report) else {
        return state.failed(STARTUP_REPORT_ENCODE_TAG, request.id, &request.name);
    };
    respond::reply_response(
        request.id,
        &request.name,
        json!({ PAYLOAD_FIELD_STARTUP_REPORT: report_json }),
    )
}

async fn prepare_read(
    state: &HttpState,
    headers: &HeaderMap,
    body: Body,
    expected_name: &str,
) -> Result<ReadRequest, Response> {
    if !state.is_ready() {
        return Err(respond::unavailable_response(expected_name));
    }
    let envelope = routes::read_envelope(headers, body, expected_name).await?;
    let id = envelope.id.clone();
    let name = envelope.name.clone();
    if id.as_deref().is_some_and(|value| !id_within_limit(value)) {
        return Err(respond::invalid_request(id, &name, ID_TOO_LONG_MESSAGE));
    }
    if envelope.kind != EnvelopeKind::Command {
        return Err(respond::invalid_request(
            id,
            &name,
            INVALID_ENVELOPE_MESSAGE,
        ));
    }
    let session = routes::authenticate_request(state, headers, id.clone(), &name).await?;
    if name != expected_name {
        return Err(respond::invalid_request(
            id,
            &name,
            UNKNOWN_OPERATION_MESSAGE,
        ));
    }
    if !session.has_scope(SCOPE_STATE_READ) {
        return Err(respond::scope_denied(id, &name, SCOPE_STATE_READ));
    }
    if !matches!(envelope.payload, Value::Object(_)) {
        return Err(respond::invalid_request(id, &name, INVALID_PAYLOAD_MESSAGE));
    }
    Ok(ReadRequest { id, name })
}
