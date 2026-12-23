//! Thread history page route of the wire protocol.

use axum::extract::{Path, RawQuery, State};
use axum::http::HeaderMap;
use axum::response::Response;
use raktar_core::DEFAULT_THREAD_PAGE_SIZE;
use raktar_wire::{ErrorTag, HISTORY_PAGE};

use super::id_limit::{ID_TOO_LONG_MESSAGE, id_within_limit};
use super::respond;
use super::session::{SCOPE_STATE_READ, SessionAccess};
use super::state::HttpState;
use crate::thread_parts::{HistoryPage, PageToken, ThreadPartsError, thread_history_page};

const UNAUTHENTICATED_SESSION: &str = "the session token is not valid";
const UNKNOWN_THREAD_MESSAGE: &str = "the thread was not found";
const INVALID_CURSOR_MESSAGE: &str = "the cursor is not valid";
const CURSOR_QUERY_PREFIX: &str = "cursor=";

pub(super) async fn history_route(
    State(state): State<HttpState>,
    Path(thread_id): Path<String>,
    headers: HeaderMap,
    RawQuery(query): RawQuery,
) -> Response {
    if !state.is_ready() {
        return respond::unavailable_response(HISTORY_PAGE);
    }
    let session = match authenticate(&state, &headers).await {
        Ok(session) => session,
        Err(response) => return response,
    };
    if !session.has_scope(SCOPE_STATE_READ) {
        return respond::scope_denied(None, HISTORY_PAGE, SCOPE_STATE_READ);
    }
    if !id_within_limit(&thread_id) {
        return respond::invalid_request(None, HISTORY_PAGE, ID_TOO_LONG_MESSAGE);
    }
    let cursor = match cursor_from_query(query.as_deref()) {
        Ok(cursor) => cursor,
        Err(()) => return invalid_cursor_response(),
    };
    let Some(commands) = state.command_handle() else {
        return state.failed("command-task-unavailable", None, HISTORY_PAGE);
    };
    let store = commands.store_handle();
    let page = thread_history_page(
        &store,
        &thread_id,
        cursor.as_ref(),
        DEFAULT_THREAD_PAGE_SIZE,
    )
    .await;
    history_page_response(&state, page)
}

fn history_page_response(
    state: &HttpState,
    page: Result<HistoryPage, ThreadPartsError>,
) -> Response {
    match page {
        Ok(page) => match serde_json::to_value(&page) {
            Ok(payload) => respond::reply_response(None, HISTORY_PAGE, payload),
            Err(_) => state.failed("history-page-encode-failed", None, HISTORY_PAGE),
        },
        Err(ThreadPartsError::UnknownThread) => {
            let payload = respond::reason_payload(
                ErrorTag::NotFound,
                UNKNOWN_THREAD_MESSAGE,
                respond::REASON_UNKNOWN_THREAD,
            );
            respond::error_response(None, HISTORY_PAGE, payload)
        }
        Err(ThreadPartsError::InvalidPageToken) => invalid_cursor_response(),
        Err(error) => state.failed(error.tag(), None, HISTORY_PAGE),
    }
}

fn invalid_cursor_response() -> Response {
    let payload = respond::reason_payload(
        ErrorTag::InvalidRequest,
        INVALID_CURSOR_MESSAGE,
        respond::REASON_INVALID_CURSOR,
    );
    respond::error_response(None, HISTORY_PAGE, payload)
}

async fn authenticate(state: &HttpState, headers: &HeaderMap) -> Result<SessionAccess, Response> {
    let Some(token) = respond::bearer_token(headers) else {
        return Err(respond::unauthenticated_response(
            None,
            HISTORY_PAGE,
            UNAUTHENTICATED_SESSION,
        ));
    };
    let now = match state.clock.now() {
        Ok(now) => now,
        Err(_) => return Err(state.failed("clock-error", None, HISTORY_PAGE)),
    };
    match state.sessions.authenticate(&token, now.unix_seconds).await {
        Some(session) => Ok(session),
        None => Err(respond::unauthenticated_response(
            None,
            HISTORY_PAGE,
            UNAUTHENTICATED_SESSION,
        )),
    }
}

fn cursor_from_query(query: Option<&str>) -> Result<Option<PageToken>, ()> {
    let Some(query) = query else {
        return Ok(None);
    };
    let mut cursor = None;
    for pair in query.split('&') {
        let Some(value) = pair.strip_prefix(CURSOR_QUERY_PREFIX) else {
            continue;
        };
        cursor = Some(PageToken::from_text(value).map_err(|_| ())?);
    }
    Ok(cursor)
}
