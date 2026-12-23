//! File content read route of spec 16 B24 to B29.

use std::path::{Path, PathBuf};
use std::time::Duration;

use axum::body::Body;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::Response;
use raktar_host::{
    FileContent, FileContentRequest, FileIdentity, HostCall, HostErrorTag, HostHandle, HostReply,
    file_identity,
};
use raktar_launch::home_folder_from_env;
use raktar_wire::{EnvelopeKind, ErrorPayload, ErrorTag, FILE_CONTENT_READ};
use serde::Serialize;
use serde_json::{Map, Value};
use tokio::task::JoinError;

use super::id_limit::{ID_TOO_LONG_MESSAGE, id_within_limit};
use super::respond;
use super::routes;
use super::session::SCOPE_FILES_READ;
use super::state::HttpState;
use crate::logging::COMPONENT;
use crate::value_records::VALUE_RECORDS_FOLDER;
use crate::workspace_folders::{PathResolveError, resolve_path_links};

mod rules;
#[cfg(test)]
mod tests;

use rules::{
    CONTENT_LIMIT_BYTES, FileReadFailure, FileReadReason, PathPlan, RelativeResolution, SessionKind,
};

const INVALID_ENVELOPE_MESSAGE: &str = "the request envelope is not valid";
const INVALID_PAYLOAD_MESSAGE: &str = "the request payload is not valid";
const UNKNOWN_OPERATION_MESSAGE: &str = "unknown read operation";
const FILE_PATH_TOO_LONG_MESSAGE: &str = "the file path is over the length limit";
const FOLDER_FIELD: &str = "folder";
const FILE_PATH_FIELD: &str = "file_path";
const REASON_FIELD: &str = "reason";
const RESOLVED_PATH_FIELD: &str = "resolved_path";
const FILE_READ_TIME_LIMIT: Duration = Duration::from_secs(10);
const ENCODE_FAILED_TAG: &str = "file-content-encode-failed";
const FILE_READ_EVENT: &str = "file_content_read_failure";
const JOIN_CANCELLED_TAG: &str = "join-cancelled";
const JOIN_PANIC_TAG: &str = "join-panic";
const UNEXPECTED_HOST_REPLY_TAG: &str = "unexpected-host-reply";
const PATH_NOT_UTF8_TAG: &str = "path-not-utf8";
const POST_OPEN_PROTECTED_TAG: &str = "post-open-protected";
const POST_OPEN_MISMATCH_TAG: &str = "post-open-mismatch";

struct ParsedEnvelope {
    id: Option<String>,
    name: String,
    payload: Value,
}

struct ContentRequest {
    folder: String,
    file_path: Option<String>,
}

enum RequestParseError {
    InvalidPayload,
    FilePathTooLong,
}

struct ResolvedPaths {
    target: PathBuf,
    folder: Option<PathBuf>,
    state_home: PathBuf,
    sensitive: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct ContentReply {
    file_path: String,
    contents: String,
    size_in_bytes: u64,
    is_truncated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    is_read_only: Option<bool>,
}

pub(super) async fn file_content_route(
    State(state): State<HttpState>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    if !state.is_ready() {
        return respond::unavailable_response(FILE_CONTENT_READ);
    }
    let envelope = match read_envelope_and_session(&state, &headers, body).await {
        Ok(envelope) => envelope,
        Err(response) => return response,
    };
    let request = match parse_request(&envelope.payload) {
        Ok(request) => request,
        Err(RequestParseError::InvalidPayload) => {
            return respond::invalid_request(envelope.id, &envelope.name, INVALID_PAYLOAD_MESSAGE);
        }
        Err(RequestParseError::FilePathTooLong) => {
            return respond::invalid_request(
                envelope.id,
                &envelope.name,
                FILE_PATH_TOO_LONG_MESSAGE,
            );
        }
    };
    let Some(file_path) = request.file_path else {
        return failure_response(
            envelope.id,
            &envelope.name,
            FileReadFailure::new(FileReadReason::FileAccessFailed),
        );
    };
    let read = read_request(&state, &request.folder, &file_path);
    match tokio::time::timeout(FILE_READ_TIME_LIMIT, read).await {
        Ok(Ok(reply)) => success_response(&state, envelope.id, &envelope.name, reply),
        Ok(Err(failure)) => failure_response(envelope.id, &envelope.name, failure),
        Err(_) => failure_response(
            envelope.id,
            &envelope.name,
            FileReadFailure::new(FileReadReason::FileAccessFailed),
        ),
    }
}

async fn read_envelope_and_session(
    state: &HttpState,
    headers: &HeaderMap,
    body: Body,
) -> Result<ParsedEnvelope, Response> {
    let envelope = routes::read_envelope(headers, body, FILE_CONTENT_READ).await?;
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
    if name != FILE_CONTENT_READ {
        return Err(respond::invalid_request(
            id,
            &name,
            UNKNOWN_OPERATION_MESSAGE,
        ));
    }
    if !session.has_scope(SCOPE_FILES_READ) {
        return Err(respond::scope_denied(id, &name, SCOPE_FILES_READ));
    }
    Ok(ParsedEnvelope {
        id,
        name,
        payload: envelope.payload,
    })
}

fn parse_request(payload: &Value) -> Result<ContentRequest, RequestParseError> {
    let object = payload
        .as_object()
        .ok_or(RequestParseError::InvalidPayload)?;
    let folder = object
        .get(FOLDER_FIELD)
        .and_then(Value::as_str)
        .ok_or(RequestParseError::InvalidPayload)?
        .to_string();
    let file_path = match object.get(FILE_PATH_FIELD) {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => Some(text.clone()),
        Some(_) => return Err(RequestParseError::InvalidPayload),
    };
    if let Some(text) = &file_path
        && !rules::file_path_within_limit(text)
    {
        return Err(RequestParseError::FilePathTooLong);
    }
    Ok(ContentRequest { folder, file_path })
}

async fn read_request(
    state: &HttpState,
    folder_text: &str,
    file_path: &str,
) -> Result<ContentReply, FileReadFailure> {
    let home_folder = match home_folder_from_env(|name| std::env::var_os(name)) {
        Ok(path) => Some(path),
        Err(error) => {
            debug_failure(error.tag(), error.message());
            None
        }
    };
    rules::check_folder(SessionKind::LocalDesktop, Path::new(folder_text), None)?;
    let plan = rules::plan_request_paths(folder_text, file_path, home_folder.as_deref())?;
    let resolved = resolve_paths(&plan, state.home_path.as_path()).await?;
    let is_read_only = check_resolved_path(&plan, &resolved)?;
    if rules::is_protected_server_file(
        &resolved.target,
        &plan.target,
        &resolved.state_home,
        &resolved.sensitive,
    ) {
        return Err(FileReadFailure::new(FileReadReason::PathOutsideFolder));
    }
    let content = read_bytes(&state.host_handle(), &resolved.target).await?;
    verify_post_open(
        &plan,
        state.home_path.as_path(),
        &resolved,
        content.identity,
    )
    .await?;
    let decoded = rules::decode_text(&content.bytes, content.size_in_bytes, CONTENT_LIMIT_BYTES)?;
    Ok(ContentReply {
        file_path: plan.reply_path,
        contents: decoded.contents,
        size_in_bytes: content.size_in_bytes,
        is_truncated: decoded.is_truncated,
        is_read_only,
    })
}

async fn resolve_paths(
    plan: &PathPlan,
    state_home_path: &Path,
) -> Result<ResolvedPaths, FileReadFailure> {
    let target = plan.target.clone();
    let folder = plan.folder.clone();
    let state_home = state_home_path.to_path_buf();
    let is_relative = plan.is_relative;
    let joined = tokio::task::spawn_blocking(move || {
        resolve_blocking(&target, &folder, &state_home, is_relative)
    })
    .await
    .map_err(join_failure)?;
    joined.map_err(resolve_failure)
}

fn resolve_blocking(
    target: &Path,
    folder: &Path,
    state_home: &Path,
    is_relative: bool,
) -> Result<ResolvedPaths, PathResolveError> {
    let resolved_target = resolve_links(target)?;
    let resolved_folder = if is_relative {
        Some(resolve_links(folder)?)
    } else {
        None
    };
    let resolved_state_home = resolve_links(state_home)?;
    let resolved_sensitive = resolve_links(&resolved_state_home.join(VALUE_RECORDS_FOLDER))?;
    Ok(ResolvedPaths {
        target: resolved_target,
        folder: resolved_folder,
        state_home: resolved_state_home,
        sensitive: resolved_sensitive,
    })
}

fn resolve_links(path: &Path) -> Result<PathBuf, PathResolveError> {
    // Spec 16 B69 can replace link resolution in this one function.
    resolve_path_links(path)
}

fn join_failure(error: JoinError) -> FileReadFailure {
    debug_failure(join_error_tag(&error), "blocking file task failed");
    FileReadFailure::new(FileReadReason::FileAccessFailed)
}

fn resolve_failure(error: PathResolveError) -> FileReadFailure {
    debug_failure(error.tag(), error.message());
    FileReadFailure::new(FileReadReason::FileAccessFailed)
}

async fn verify_post_open(
    plan: &PathPlan,
    state_home_path: &Path,
    first: &ResolvedPaths,
    identity: FileIdentity,
) -> Result<(), FileReadFailure> {
    let target = plan.target.clone();
    let folder = plan.folder.clone();
    let is_relative = plan.is_relative;
    let state_home = state_home_path.to_path_buf();
    let first_target = first.target.clone();
    let joined = tokio::task::spawn_blocking(move || {
        verify_post_open_blocking(
            &target,
            &folder,
            is_relative,
            &state_home,
            &first_target,
            identity,
        )
    })
    .await;
    match joined {
        Ok(result) => result,
        Err(error) => {
            debug_failure(join_error_tag(&error), "post-open blocking task failed");
            Err(FileReadFailure::new(FileReadReason::PathOutsideFolder))
        }
    }
}

fn verify_post_open_blocking(
    target: &Path,
    folder: &Path,
    is_relative: bool,
    state_home: &Path,
    first_target: &Path,
    identity: FileIdentity,
) -> Result<(), FileReadFailure> {
    let second = resolve_blocking(target, folder, state_home, is_relative).map_err(|error| {
        debug_failure(error.tag(), error.message());
        FileReadFailure::new(FileReadReason::PathOutsideFolder)
    })?;
    if rules::is_protected_server_file(
        &second.target,
        target,
        &second.state_home,
        &second.sensitive,
    ) {
        debug_failure(POST_OPEN_PROTECTED_TAG, "post-open protected check failed");
        return Err(FileReadFailure::new(FileReadReason::PathOutsideFolder));
    }
    let second_identity = file_identity(&second.target).map_err(|error| {
        debug_failure(error.tag().as_str(), "post-open identity read failed");
        FileReadFailure::new(FileReadReason::PathOutsideFolder)
    })?;
    let comparison =
        rules::compare_post_open(first_target, identity, &second.target, second_identity);
    if comparison == rules::PostOpenComparison::Different {
        debug_failure(POST_OPEN_MISMATCH_TAG, "post-open path or identity changed");
        return Err(FileReadFailure::new(FileReadReason::PathOutsideFolder));
    }
    Ok(())
}

fn check_resolved_path(
    plan: &PathPlan,
    resolved: &ResolvedPaths,
) -> Result<Option<bool>, FileReadFailure> {
    if !plan.is_relative {
        return Ok(None);
    }
    let Some(folder) = &resolved.folder else {
        return Ok(None);
    };
    match rules::classify_relative_resolution(&resolved.target, folder) {
        RelativeResolution::Inside => Ok(None),
        RelativeResolution::OutsideLocal => Ok(Some(true)),
        RelativeResolution::OutsideNetwork => Err(FileReadFailure::with_resolved_path(
            FileReadReason::PathResolvesOutsideFolder,
            &resolved.target,
        )),
    }
}

async fn read_bytes(host: &HostHandle, path: &Path) -> Result<FileContent, FileReadFailure> {
    let Some(path_text) = path.to_str() else {
        debug_failure(PATH_NOT_UTF8_TAG, "the file path is not UTF-8");
        return Err(FileReadFailure::new(FileReadReason::FileAccessFailed));
    };
    let request = FileContentRequest {
        path: path_text.to_string(),
        max_bytes: CONTENT_LIMIT_BYTES as u64,
    };
    match host.call(HostCall::ReadFileContent(request)).await {
        HostReply::FileContent { content } => Ok(content),
        HostReply::Error { error } => Err(host_failure(error.tag())),
        _ => {
            debug_failure(UNEXPECTED_HOST_REPLY_TAG, "host returned another reply");
            Err(FileReadFailure::new(FileReadReason::FileAccessFailed))
        }
    }
}

fn host_failure(tag: HostErrorTag) -> FileReadFailure {
    debug_failure(tag.as_str(), "host file read failed");
    let reason = match tag {
        HostErrorTag::NotAFile => FileReadReason::NotAFile,
        _ => FileReadReason::FileAccessFailed,
    };
    FileReadFailure::new(reason)
}

fn join_error_tag(error: &JoinError) -> &'static str {
    if error.is_cancelled() {
        JOIN_CANCELLED_TAG
    } else {
        JOIN_PANIC_TAG
    }
}

fn debug_failure(error_tag: &'static str, message: &'static str) {
    tracing::debug!(
        component = COMPONENT,
        event = FILE_READ_EVENT,
        error_tag = error_tag,
        message = message
    );
}

fn success_response(
    state: &HttpState,
    id: Option<String>,
    name: &str,
    reply: ContentReply,
) -> Response {
    match serde_json::to_value(&reply) {
        Ok(payload) => respond::reply_response(id, name, payload),
        Err(_) => state.failed(ENCODE_FAILED_TAG, id, name),
    }
}

fn failure_response(id: Option<String>, name: &str, failure: FileReadFailure) -> Response {
    let mut details = Map::new();
    details.insert(
        REASON_FIELD.to_string(),
        Value::String(failure.reason.as_str().to_string()),
    );
    if let Some(path) = failure.resolved_path {
        details.insert(RESOLVED_PATH_FIELD.to_string(), Value::String(path));
    }
    let payload =
        ErrorPayload::new(ErrorTag::InvalidRequest, failure.reason.message()).with_details(details);
    respond::error_response(id, name, payload)
}
