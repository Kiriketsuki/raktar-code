//! Thread history page route of the wire protocol.

use axum::extract::{Path, RawQuery, State};
use axum::http::HeaderMap;
use axum::response::Response;
use raktar_wire::ErrorTag;

use super::respond;
use super::session::{SCOPE_STATE_READ, SessionAccess};
use super::state::HttpState;

const HISTORY_NAME: &str = "threads/history";
const UNAUTHENTICATED_SESSION: &str = "the session token is not valid";
const UNKNOWN_THREAD_MESSAGE: &str = "the thread was not found";
const INVALID_CURSOR_MESSAGE: &str = "the cursor is not valid";
const CURSOR_QUERY_PREFIX: &str = "cursor=";

pub(super) async fn history_route(
    State(state): State<HttpState>,
    Path(_thread_id): Path<String>,
    headers: HeaderMap,
    RawQuery(query): RawQuery,
) -> Response {
    if !state.is_ready() {
        return respond::unavailable_response(HISTORY_NAME);
    }
    let session = match authenticate(&state, &headers).await {
        Ok(session) => session,
        Err(response) => return response,
    };
    if !session.has_scope(SCOPE_STATE_READ) {
        return respond::scope_denied(None, HISTORY_NAME, SCOPE_STATE_READ);
    }
    if validate_cursor_query(query.as_deref()).is_err() {
        let payload = respond::reason_payload(
            ErrorTag::InvalidRequest,
            INVALID_CURSOR_MESSAGE,
            respond::REASON_INVALID_CURSOR,
        );
        return respond::error_response(None, HISTORY_NAME, payload);
    }
    let payload = respond::reason_payload(
        ErrorTag::NotFound,
        UNKNOWN_THREAD_MESSAGE,
        respond::REASON_UNKNOWN_THREAD,
    );
    respond::error_response(None, HISTORY_NAME, payload)
}

async fn authenticate(state: &HttpState, headers: &HeaderMap) -> Result<SessionAccess, Response> {
    let Some(token) = respond::bearer_token(headers) else {
        return Err(respond::unauthenticated_response(
            None,
            HISTORY_NAME,
            UNAUTHENTICATED_SESSION,
        ));
    };
    let now = match state.clock.now() {
        Ok(now) => now,
        Err(_) => return Err(state.failed("clock-error", None, HISTORY_NAME)),
    };
    match state.sessions.authenticate(&token, now.unix_seconds).await {
        Some(session) => Ok(session),
        None => Err(respond::unauthenticated_response(
            None,
            HISTORY_NAME,
            UNAUTHENTICATED_SESSION,
        )),
    }
}

fn validate_cursor_query(query: Option<&str>) -> Result<(), ()> {
    let Some(query) = query else {
        return Ok(());
    };
    for pair in query.split('&') {
        let Some(value) = pair.strip_prefix(CURSOR_QUERY_PREFIX) else {
            continue;
        };
        let valid_shape = !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit());
        if !valid_shape || value.parse::<u64>().is_err() {
            return Err(());
        }
    }
    Ok(())
}
