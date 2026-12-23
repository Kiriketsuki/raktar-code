//! HTTP routes of the wire protocol under `/v1/`.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::Router;
use axum::body::Body;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::Response;
use axum::routing::{get, post};
use raktar_wire::{
    COMMANDS_LABEL, CONNECTION_PASS, ConnectionPass, ENVIRONMENT_CARD_REQUEST, Envelope,
    EnvelopeKind, ErrorPayload, ErrorTag, PassReply, SESSION_START, SessionStartReply,
    SessionStartRequest, SessionToken, Timestamp, UNKNOWN_LABEL, decode_http,
};
use serde_json::Value;

use super::commands::{self, CommandOperation};
use super::id_limit::{ID_TOO_LONG_MESSAGE, id_within_limit};
use super::respond;
use super::session::{self, IssuedPass, SessionAccess, SessionError, SessionGrant};
use super::state::HttpState;
use crate::command_task::{CommandError, CommandHandle};
use crate::logging::COMPONENT;
use crate::profile::build_environment_profile_with_display_name;
use crate::timestamp::format_unix_seconds;

const CARD_PATH: &str = "/v1/environment/card";
const SESSION_START_PATH: &str = "/v1/session/start";
const SESSION_PASS_PATH: &str = "/v1/session/pass";
const COMMANDS_PATH: &str = "/v1/commands";
const FILE_CONTENT_PATH: &str = "/v1/files/content";
const SOCKET_PATH: &str = "/v1/socket";
const HISTORY_PATH: &str = "/v1/threads/{thread_id}/history";
const FILE_DIFF_PATH: &str = "/v1/files/diff";
const UNAUTHENTICATED_SESSION: &str = "the session token is not valid";
const UNAUTHENTICATED_STARTUP: &str = "the startup token is not valid";
const INVALID_ENVELOPE_MESSAGE: &str = "the request envelope is not valid";
const TOO_MANY_PASSES_REASON: &str = "too-many-passes";
const TOO_MANY_PASSES_MESSAGE: &str = "the session holds too many live passes";

enum StartupTokenInput {
    Missing,
    Malformed,
}

enum RequestFailure {
    Unauthenticated,
    TooManyPasses,
    Internal,
}

pub(super) fn router(state: HttpState) -> Router {
    Router::new()
        .route(CARD_PATH, get(environment_card))
        .route(SESSION_START_PATH, post(session_start))
        .route(SESSION_PASS_PATH, post(session_pass))
        .route(COMMANDS_PATH, post(commands_route))
        .route(
            FILE_CONTENT_PATH,
            post(super::file_content::file_content_route),
        )
        .route(SOCKET_PATH, get(super::socket::socket_route))
        .route(HISTORY_PATH, get(super::history::history_route))
        .route(FILE_DIFF_PATH, post(super::file_diff::file_diff_route))
        .fallback(not_found)
        .with_state(state)
}

async fn environment_card(State(state): State<HttpState>) -> Response {
    if !state.is_ready() {
        return respond::unavailable_response(ENVIRONMENT_CARD_REQUEST);
    }
    let Some(commands) = state.command_handle() else {
        return state.failed(
            "environment-card-unreadable",
            None,
            ENVIRONMENT_CARD_REQUEST,
        );
    };
    let decision = match commands.decision_state().await {
        Ok(decision) => decision,
        Err(_) => {
            return state.failed(
                "environment-card-unreadable",
                None,
                ENVIRONMENT_CARD_REQUEST,
            );
        }
    };
    let profile = match build_environment_profile_with_display_name(
        state.home_path.as_path(),
        decision.display_name(),
    ) {
        Ok(profile) => profile,
        Err(_) => {
            return state.failed(
                "environment-card-unreadable",
                None,
                ENVIRONMENT_CARD_REQUEST,
            );
        }
    };
    match serde_json::to_value(&profile) {
        Ok(payload) => respond::reply_response(None, ENVIRONMENT_CARD_REQUEST, payload),
        Err(_) => state.failed(
            "environment-card-encode-failed",
            None,
            ENVIRONMENT_CARD_REQUEST,
        ),
    }
}

async fn session_start(State(state): State<HttpState>, headers: HeaderMap, body: Body) -> Response {
    if !state.is_ready() {
        return respond::unavailable_response(SESSION_START);
    }
    let envelope = match read_envelope(&headers, body, SESSION_START).await {
        Ok(envelope) => envelope,
        Err(response) => return response,
    };
    let id = envelope.id.clone();
    let name = envelope.name.clone();
    if id.as_deref().is_some_and(|id| !id_within_limit(id)) {
        return respond::invalid_request(id, &name, ID_TOO_LONG_MESSAGE);
    }
    if envelope.kind != EnvelopeKind::Command || name != SESSION_START {
        return respond::invalid_request(id, &name, INVALID_ENVELOPE_MESSAGE);
    }
    let startup_token = match startup_token_from_payload(&envelope.payload) {
        Ok(token) => token,
        Err(StartupTokenInput::Missing) => {
            return respond::unauthenticated_response(id, &name, UNAUTHENTICATED_STARTUP);
        }
        Err(StartupTokenInput::Malformed) => {
            return respond::invalid_request(id, &name, UNAUTHENTICATED_STARTUP);
        }
    };
    match create_session(&state, &startup_token).await {
        Ok(grant) => {
            tracing::info!(
                component = COMPONENT,
                event = "access_session_opened",
                environment_identity = state.environment_identity.as_ref(),
                message = "local desktop session opened"
            );
            session_start_reply(id, &name, grant)
        }
        Err(RequestFailure::Unauthenticated) => {
            respond::unauthenticated_response(id, &name, UNAUTHENTICATED_STARTUP)
        }
        Err(RequestFailure::Internal) => state.failed("session-start-failed", id, &name),
        Err(RequestFailure::TooManyPasses) => state.failed("session-start-failed", id, &name),
    }
}

async fn session_pass(State(state): State<HttpState>, headers: HeaderMap, body: Body) -> Response {
    if !state.is_ready() {
        return respond::unavailable_response(CONNECTION_PASS);
    }
    let parsed = match read_optional_envelope(&headers, body, CONNECTION_PASS).await {
        Ok(parsed) => parsed,
        Err(response) => return response,
    };
    let (id, name) = match parsed {
        Some(envelope) => {
            let id = envelope.id;
            let name = envelope.name;
            if id.as_deref().is_some_and(|id| !id_within_limit(id)) {
                return respond::invalid_request(id, &name, ID_TOO_LONG_MESSAGE);
            }
            if envelope.kind != EnvelopeKind::Command || name != CONNECTION_PASS {
                return respond::invalid_request(id, &name, INVALID_ENVELOPE_MESSAGE);
            }
            (id, name)
        }
        None => (None, CONNECTION_PASS.to_string()),
    };
    let Some(session_token) = respond::bearer_token(&headers) else {
        return respond::unauthenticated_response(id, &name, UNAUTHENTICATED_SESSION);
    };
    match issue_pass(&state, &session_token).await {
        Ok(issued) => pass_reply(id, &name, issued),
        Err(RequestFailure::Unauthenticated) => {
            respond::unauthenticated_response(id, &name, UNAUTHENTICATED_SESSION)
        }
        Err(RequestFailure::TooManyPasses) => respond::conflict_with_reason(
            id,
            &name,
            TOO_MANY_PASSES_REASON,
            TOO_MANY_PASSES_MESSAGE,
        ),
        Err(RequestFailure::Internal) => state.failed("pass-issue-failed", id, &name),
    }
}

async fn commands_route(
    State(state): State<HttpState>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    if !state.is_ready() {
        return respond::unavailable_response(COMMANDS_LABEL);
    }
    let envelope = match read_envelope(&headers, body, COMMANDS_LABEL).await {
        Ok(envelope) => envelope,
        Err(response) => return response,
    };
    let id = envelope.id.clone();
    let name = envelope.name.clone();
    if id.as_deref().is_some_and(|id| !id_within_limit(id)) {
        return respond::invalid_request(id, &name, ID_TOO_LONG_MESSAGE);
    }
    if envelope.kind != EnvelopeKind::Command {
        return respond::invalid_request(id, &name, INVALID_ENVELOPE_MESSAGE);
    }
    let session = match authenticate_request(&state, &headers, id.clone(), &name).await {
        Ok(session) => session,
        Err(response) => return response,
    };
    let Some(required_scopes) = commands::required_scopes(&name) else {
        return respond::invalid_request(id, &name, "unknown command operation");
    };
    if let Some(missing_scope) = required_scopes
        .iter()
        .find(|scope| !session.has_scope(scope))
    {
        return respond::scope_denied(id, &name, missing_scope);
    }
    let command_id = match id.clone() {
        Some(command_id) if !command_id.is_empty() => command_id,
        _ => return respond::invalid_request(id, &name, "the command id is missing"),
    };
    let operation = match commands::parse_operation(&name, &envelope.payload) {
        Ok(operation) => operation,
        Err(_) => return respond::invalid_request(id, &name, "the command payload is not valid"),
    };
    let Some(commands) = state.commands.lock().ok().and_then(|guard| guard.clone()) else {
        return state.failed("command-task-unavailable", id, &name);
    };
    execute_command(&state, commands, id, &name, &command_id, operation).await
}

pub(super) async fn authenticate_request(
    state: &HttpState,
    headers: &HeaderMap,
    id: Option<String>,
    name: &str,
) -> Result<SessionAccess, Response> {
    let Some(session_token) = respond::bearer_token(headers) else {
        return Err(respond::unauthenticated_response(
            id,
            name,
            UNAUTHENTICATED_SESSION,
        ));
    };
    let now = match state.clock.now() {
        Ok(now) => now,
        Err(_) => {
            return Err(state.failed("clock-error", id, name));
        }
    };
    match state
        .sessions
        .authenticate(&session_token, now.unix_seconds)
        .await
    {
        Some(session) => Ok(session),
        None => Err(respond::unauthenticated_response(
            id,
            name,
            UNAUTHENTICATED_SESSION,
        )),
    }
}

async fn execute_command(
    state: &HttpState,
    commands: CommandHandle,
    id: Option<String>,
    name: &str,
    command_id: &str,
    operation: CommandOperation,
) -> Response {
    let result = match operation {
        CommandOperation::SaveServerSettings { display_name } => {
            commands
                .save_server_settings(command_id, display_name.as_deref())
                .await
        }
        CommandOperation::ResetServerSettings => commands.reset_server_settings(command_id).await,
        CommandOperation::SaveKeyboardBinding {
            binding,
            replaced_binding,
        } => {
            commands
                .save_keyboard_binding(command_id, binding, replaced_binding)
                .await
        }
        CommandOperation::ResetKeyboardBinding {
            default_binding,
            replaced_binding,
        } => {
            commands
                .reset_keyboard_binding(command_id, default_binding, replaced_binding)
                .await
        }
    };
    match result {
        Ok(reply) => commands::outcome_response(id, name, reply.outcome),
        Err(CommandError::Conflict) => commands::conflict_response(id, name),
        Err(error) => state.command_failed(error.tag(), command_id, id, name),
    }
}

async fn not_found(State(state): State<HttpState>) -> Response {
    if !state.is_ready() {
        return respond::unavailable_response(UNKNOWN_LABEL);
    }
    respond::error_response(
        None,
        UNKNOWN_LABEL,
        ErrorPayload::new(ErrorTag::NotFound, "the route was not found"),
    )
}

async fn read_body(headers: &HeaderMap, body: Body, route_name: &str) -> Result<Vec<u8>, Response> {
    match respond::read_limited_body(headers, body).await {
        Ok(bytes) => Ok(bytes),
        Err(failure) => Err(respond::wire_failure_response(failure, None, route_name)),
    }
}

fn decode_envelope(bytes: &[u8], route_name: &str) -> Result<Envelope, Response> {
    match decode_http(bytes) {
        Ok(envelope) => Ok(envelope),
        Err(failure) => Err(respond::wire_failure_response(failure, None, route_name)),
    }
}

pub(super) async fn read_envelope(
    headers: &HeaderMap,
    body: Body,
    route_name: &str,
) -> Result<Envelope, Response> {
    let bytes = read_body(headers, body, route_name).await?;
    decode_envelope(&bytes, route_name)
}

async fn read_optional_envelope(
    headers: &HeaderMap,
    body: Body,
    route_name: &str,
) -> Result<Option<Envelope>, Response> {
    let bytes = read_body(headers, body, route_name).await?;
    if bytes.is_empty() {
        return Ok(None);
    }
    decode_envelope(&bytes, route_name).map(Some)
}

fn startup_token_from_payload(payload: &Value) -> Result<String, StartupTokenInput> {
    match serde_json::from_value::<SessionStartRequest>(payload.clone()) {
        Ok(request) => Ok(request.startup_token.expose().to_string()),
        Err(_) => {
            let missing = payload.get("startup_token").is_none_or(Value::is_null);
            if missing {
                Err(StartupTokenInput::Missing)
            } else {
                Err(StartupTokenInput::Malformed)
            }
        }
    }
}

async fn create_session(
    state: &HttpState,
    startup_token: &str,
) -> Result<SessionGrant, RequestFailure> {
    let now = state.clock.now().map_err(|_| RequestFailure::Internal)?;
    let clock = system_time_from_seconds(now.unix_seconds).ok_or(RequestFailure::Internal)?;
    if !state.runtime.verify_presented_token(startup_token, clock) {
        return Err(RequestFailure::Unauthenticated);
    }
    let token = session::generate_secret_token().map_err(|_| RequestFailure::Internal)?;
    state
        .sessions
        .start_session(token, session::local_desktop_scopes(), now.unix_seconds)
        .await
        .map_err(|_| RequestFailure::Internal)
}

async fn issue_pass(state: &HttpState, session_token: &str) -> Result<IssuedPass, RequestFailure> {
    let now = state.clock.now().map_err(|_| RequestFailure::Internal)?;
    let pass = session::generate_secret_token().map_err(|_| RequestFailure::Internal)?;
    state
        .sessions
        .issue_pass(session_token, pass, now.unix_seconds)
        .await
        .map_err(|error| match error {
            SessionError::Unauthenticated => RequestFailure::Unauthenticated,
            SessionError::TooManyPasses => RequestFailure::TooManyPasses,
            _ => RequestFailure::Internal,
        })
}

fn session_start_reply(id: Option<String>, name: &str, grant: SessionGrant) -> Response {
    let Some(expires_at) = timestamp_from_unix(grant.expires_at) else {
        return respond::internal_error_response(id, name);
    };
    let reply = SessionStartReply {
        session_token: SessionToken::new(grant.token),
        scopes: grant.scopes,
        expires_at,
    };
    reply_response(id, name, &reply)
}

fn pass_reply(id: Option<String>, name: &str, issued: IssuedPass) -> Response {
    let Some(expires_at) = timestamp_from_unix(issued.expires_at) else {
        return respond::internal_error_response(id, name);
    };
    let reply = PassReply {
        pass: ConnectionPass::new(issued.pass),
        expires_at,
    };
    reply_response(id, name, &reply)
}

fn reply_response<T: serde::Serialize>(id: Option<String>, name: &str, reply: &T) -> Response {
    match serde_json::to_value(reply) {
        Ok(payload) => respond::reply_response(id, name, payload),
        Err(_) => respond::internal_error_response(id, name),
    }
}

fn timestamp_from_unix(seconds: i64) -> Option<Timestamp> {
    let text = format_unix_seconds(seconds).ok()?;
    Timestamp::new(text).ok()
}

fn system_time_from_seconds(seconds: i64) -> Option<SystemTime> {
    let seconds = u64::try_from(seconds).ok()?;
    UNIX_EPOCH.checked_add(Duration::from_secs(seconds))
}
