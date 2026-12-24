//! Repository state read route of spec 19 B1 to B9, E1, E8 and E9.

use std::path::Path;

use axum::body::Body;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::Response;
use raktar_host::{HostCall, HostErrorTag, HostReply, RepositoryState, RepositoryStateRequest};
use raktar_wire::{EnvelopeKind, ErrorTag, REPOSITORY_STATE_READ};
use serde_json::Value;

use super::id_limit::{ID_TOO_LONG_MESSAGE, id_within_limit};
use super::respond;
use super::routes;
use super::session::SCOPE_STATE_READ;
use super::state::HttpState;

const INVALID_ENVELOPE_MESSAGE: &str = "the request envelope is not valid";
const INVALID_PAYLOAD_MESSAGE: &str = "the request payload is not valid";
const UNKNOWN_OPERATION_MESSAGE: &str = "unknown read operation";
const FOLDER_FIELD: &str = "folder";
const INDEX_LOCKED_REASON: &str = "index-locked";
const INDEX_LOCKED_MESSAGE: &str = "the git index is locked";
const GIT_ERROR_REASON: &str = "git-error";
const GIT_ERROR_MESSAGE: &str = "the git query failed";
const ENCODE_FAILED_TAG: &str = "repository-state-encode-failed";

struct ParsedEnvelope {
    id: Option<String>,
    name: String,
    payload: Value,
}

/// Serve the repository state read with the `state-read` scope (spec 19 B1).
pub(super) async fn repository_state_route(
    State(state): State<HttpState>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    if !state.is_ready() {
        return respond::unavailable_response(REPOSITORY_STATE_READ);
    }
    let envelope = match read_envelope_and_session(&state, &headers, body).await {
        Ok(envelope) => envelope,
        Err(response) => return response,
    };
    let Some(folder) = parse_folder(&envelope.payload) else {
        return respond::invalid_request(envelope.id, &envelope.name, INVALID_PAYLOAD_MESSAGE);
    };
    let request = RepositoryStateRequest { folder };
    let host = state.host_handle();
    match host.call(HostCall::ReadRepositoryState(request)).await {
        HostReply::RepositoryState { state: repo_state } => {
            success_response(&state, envelope.id, &envelope.name, repo_state)
        }
        HostReply::Error { error } => error_response(envelope.id, &envelope.name, error.tag()),
        _ => git_error_response(envelope.id, &envelope.name),
    }
}

async fn read_envelope_and_session(
    state: &HttpState,
    headers: &HeaderMap,
    body: Body,
) -> Result<ParsedEnvelope, Response> {
    let envelope = routes::read_envelope(headers, body, REPOSITORY_STATE_READ).await?;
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
    if name != REPOSITORY_STATE_READ {
        return Err(respond::invalid_request(
            id,
            &name,
            UNKNOWN_OPERATION_MESSAGE,
        ));
    }
    if !session.has_scope(SCOPE_STATE_READ) {
        return Err(respond::scope_denied(id, &name, SCOPE_STATE_READ));
    }
    Ok(ParsedEnvelope {
        id,
        name,
        payload: envelope.payload,
    })
}

fn parse_folder(payload: &Value) -> Option<String> {
    let folder = payload.as_object()?.get(FOLDER_FIELD)?.as_str()?;
    if !Path::new(folder).is_absolute() {
        return None;
    }
    Some(folder.to_string())
}

fn success_response(
    state: &HttpState,
    id: Option<String>,
    name: &str,
    repo_state: RepositoryState,
) -> Response {
    match serde_json::to_value(&repo_state) {
        Ok(payload) => respond::reply_response(id, name, payload),
        Err(_) => state.failed(ENCODE_FAILED_TAG, id, name),
    }
}

fn error_response(id: Option<String>, name: &str, tag: HostErrorTag) -> Response {
    match tag {
        HostErrorTag::IndexLocked => {
            respond::conflict_with_reason(id, name, INDEX_LOCKED_REASON, INDEX_LOCKED_MESSAGE)
        }
        HostErrorTag::InvalidArgument | HostErrorTag::InvalidWorkingFolder => {
            respond::invalid_request(id, name, INVALID_PAYLOAD_MESSAGE)
        }
        _ => git_error_response(id, name),
    }
}

fn git_error_response(id: Option<String>, name: &str) -> Response {
    let payload = respond::reason_payload(
        ErrorTag::InvalidRequest,
        GIT_ERROR_MESSAGE,
        GIT_ERROR_REASON,
    );
    respond::error_response(id, name, payload)
}
