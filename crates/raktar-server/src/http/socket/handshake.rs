//! WebSocket upgrade route and connection pass check.

use axum::extract::ws::WebSocketUpgrade;
use axum::extract::{RawQuery, State};
use axum::response::Response;
use raktar_wire::MAX_SOCKET_FRAME_BYTES;

use super::super::respond;
use super::super::state::HttpState;
use super::connection;
use super::frames::SOCKET_NAME;

const UNAUTHENTICATED_SOCKET: &str = "the connection pass is not valid";
const SOCKET_READ_HEADROOM_FACTOR: usize = 2;
const SOCKET_READ_LIMIT_BYTES: usize = MAX_SOCKET_FRAME_BYTES * SOCKET_READ_HEADROOM_FACTOR;

pub(crate) async fn socket_route(
    State(state): State<HttpState>,
    ws: WebSocketUpgrade,
    RawQuery(query): RawQuery,
) -> Response {
    if !state.is_ready() {
        return respond::unavailable_response(SOCKET_NAME);
    }
    let Some(pass) = pass_from_query(query.as_deref()) else {
        return respond::unauthenticated_response(None, SOCKET_NAME, UNAUTHENTICATED_SOCKET);
    };
    let now = match state.clock.now() {
        Ok(now) => now,
        Err(_) => return state.failed("clock-error", None, SOCKET_NAME),
    };
    let Some(binding) = state.sessions.bind_socket(&pass, now.unix_seconds).await else {
        return respond::unauthenticated_response(None, SOCKET_NAME, UNAUTHENTICATED_SOCKET);
    };
    let Some(commands) = state.command_handle() else {
        state.sessions.release_socket(binding.id).await;
        return state.failed("command-task-unavailable", None, SOCKET_NAME);
    };
    ws.max_message_size(SOCKET_READ_LIMIT_BYTES)
        .max_frame_size(SOCKET_READ_LIMIT_BYTES)
        .on_upgrade(move |socket| connection::run_socket(socket, state, commands, binding))
}

fn pass_from_query(query: Option<&str>) -> Option<String> {
    for pair in query?.split('&') {
        let Some(value) = pair.strip_prefix("pass=") else {
            continue;
        };
        if !value.is_empty() {
            return Some(value.to_string());
        }
    }
    None
}
