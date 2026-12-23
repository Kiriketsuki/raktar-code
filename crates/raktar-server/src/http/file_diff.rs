//! File diff read route of spec 19 B10 to B15 and B48.

use std::path::{Component, Path, PathBuf};

use axum::body::Body;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::Response;
use raktar_host::{
    FileDiff, FileDiffRequest, HostCall, HostErrorTag, HostHandle, HostReply,
    RepositoryStateRequest,
};
use raktar_wire::{EnvelopeKind, ErrorTag, FILE_DIFF_READ};
use serde_json::Value;

use super::id_limit::{ID_TOO_LONG_MESSAGE, id_within_limit};
use super::respond;
use super::routes;
use super::session::SCOPE_FILES_READ;
use super::state::HttpState;
use crate::environment_parts;
use crate::store_task::StoreHandle;
use crate::workspace_folders::{
    AllowedWorkspaceFolders, FOLDER_NOT_ALLOWED_MESSAGE, FOLDER_NOT_ALLOWED_REASON,
    PathResolveError, WorkspaceFolderError, load_local_session_folders, resolve_path_links,
};

const INVALID_ENVELOPE_MESSAGE: &str = "the request envelope is not valid";
const INVALID_PAYLOAD_MESSAGE: &str = "the request payload is not valid";
const UNKNOWN_OPERATION_MESSAGE: &str = "unknown read operation";
const FOLDER_FIELD: &str = "folder";
const FILE_PATH_FIELD: &str = "file_path";
const PREVIOUS_PATH_FIELD: &str = "previous_path";
const IGNORE_WHITE_SPACE_FIELD: &str = "ignore_white_space";
const GIT_ERROR_REASON: &str = "git-error";
const GIT_ERROR_MESSAGE: &str = "the git query failed";
const PATH_OUTSIDE_REPOSITORY_REASON: &str = "path-outside-repository";
const PATH_OUTSIDE_REPOSITORY_MESSAGE: &str = "the file path is outside the repository";
const ENCODE_FAILED_TAG: &str = "file-diff-encode-failed";
const COMMAND_TASK_UNAVAILABLE_TAG: &str = "command-task-unavailable";
const START_FOLDER_UNAVAILABLE_TAG: &str = "file-diff-start-folder-unavailable";
const FOLDER_LOAD_FAILED_TAG: &str = "file-diff-folder-load-failed";
const FOLDER_CHECK_FAILED_TAG: &str = "file-diff-folder-check-failed";
const FOLDER_STAT_FAILED_TAG: &str = "file-diff-folder-stat-failed";
const PATH_RESOLVE_FAILED_TAG: &str = "file-diff-path-resolve-failed";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SessionKind {
    LocalDesktop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FileDiffFailure {
    FolderNotAllowed,
    PathOutsideRepository,
    GitError,
    InvalidRequest,
}

impl FileDiffFailure {
    const fn reason(self) -> &'static str {
        match self {
            Self::FolderNotAllowed => FOLDER_NOT_ALLOWED_REASON,
            Self::PathOutsideRepository => PATH_OUTSIDE_REPOSITORY_REASON,
            Self::GitError => GIT_ERROR_REASON,
            Self::InvalidRequest => "invalid-request",
        }
    }

    const fn message(self) -> &'static str {
        match self {
            Self::FolderNotAllowed => FOLDER_NOT_ALLOWED_MESSAGE,
            Self::PathOutsideRepository => PATH_OUTSIDE_REPOSITORY_MESSAGE,
            Self::GitError => GIT_ERROR_MESSAGE,
            Self::InvalidRequest => INVALID_PAYLOAD_MESSAGE,
        }
    }
}

enum ReadError {
    Failure(FileDiffFailure),
    Internal(&'static str),
}

enum FolderCheckError {
    NotAllowed,
    Internal(&'static str),
}

struct ParsedEnvelope {
    id: Option<String>,
    name: String,
    payload: Value,
}

struct DiffRequest {
    folder: String,
    file_path: String,
    previous_path: Option<String>,
    ignore_white_space: bool,
}

pub(super) async fn file_diff_route(
    State(state): State<HttpState>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    if !state.is_ready() {
        return respond::unavailable_response(FILE_DIFF_READ);
    }
    let envelope = match read_envelope_and_session(&state, &headers, body).await {
        Ok(envelope) => envelope,
        Err(response) => return response,
    };
    let request = match parse_request(&envelope.payload) {
        Ok(request) => request,
        Err(()) => {
            return respond::invalid_request(envelope.id, &envelope.name, INVALID_PAYLOAD_MESSAGE);
        }
    };
    if let Err(response) = check_folder_allowed(&state, &envelope, &request.folder).await {
        return response;
    }
    let folder_is_dir = match folder_is_directory(&request.folder).await {
        Ok(is_dir) => is_dir,
        Err(tag) => return state.failed(tag, envelope.id, &envelope.name),
    };
    if !folder_is_dir {
        return success_response(&state, envelope.id, &envelope.name, FileDiff::no_change());
    }
    let host = state.host_handle();
    match read_diff(&host, &request).await {
        Ok(diff) => success_response(&state, envelope.id, &envelope.name, diff),
        Err(ReadError::Failure(failure)) => failure_response(envelope.id, &envelope.name, failure),
        Err(ReadError::Internal(tag)) => state.failed(tag, envelope.id, &envelope.name),
    }
}

async fn read_envelope_and_session(
    state: &HttpState,
    headers: &HeaderMap,
    body: Body,
) -> Result<ParsedEnvelope, Response> {
    let envelope = routes::read_envelope(headers, body, FILE_DIFF_READ).await?;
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
    if name != FILE_DIFF_READ {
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

async fn check_folder_allowed(
    state: &HttpState,
    envelope: &ParsedEnvelope,
    folder_text: &str,
) -> Result<(), Response> {
    let Some(commands) = state.command_handle() else {
        let id = envelope.id.clone();
        let name = envelope.name.as_str();
        return Err(state.failed(COMMAND_TASK_UNAVAILABLE_TAG, id, name));
    };
    let store = commands.store_handle();
    match check_folder(&store, folder_text).await {
        Ok(()) => Ok(()),
        Err(FolderCheckError::NotAllowed) => Err(failure_response(
            envelope.id.clone(),
            &envelope.name,
            FileDiffFailure::FolderNotAllowed,
        )),
        Err(FolderCheckError::Internal(tag)) => {
            Err(state.failed(tag, envelope.id.clone(), &envelope.name))
        }
    }
}

async fn check_folder(store: &StoreHandle, folder_text: &str) -> Result<(), FolderCheckError> {
    let start = start_folder(store).await?;
    let folders = load_local_session_folders(store, &start)
        .await
        .map_err(|error| map_workspace_error(error, FOLDER_LOAD_FAILED_TAG))?;
    let folder = PathBuf::from(folder_text);
    let checked = tokio::task::spawn_blocking(move || {
        check_folder_with_kind(SessionKind::LocalDesktop, &folders, &folder)
    })
    .await
    .map_err(|_| FolderCheckError::Internal(FOLDER_CHECK_FAILED_TAG))?;
    checked.map_err(|error| map_workspace_error(error, FOLDER_CHECK_FAILED_TAG))
}

#[allow(clippy::match_single_binding)]
fn check_folder_with_kind(
    kind: SessionKind,
    folders: &AllowedWorkspaceFolders,
    folder: &Path,
) -> Result<(), WorkspaceFolderError> {
    match kind {
        SessionKind::LocalDesktop => folders.require_folder(folder).map(|_| ()),
    }
}

fn map_workspace_error(error: WorkspaceFolderError, tag: &'static str) -> FolderCheckError {
    match error {
        WorkspaceFolderError::NotAllowed => FolderCheckError::NotAllowed,
        _ => FolderCheckError::Internal(tag),
    }
}

async fn start_folder(store: &StoreHandle) -> Result<PathBuf, FolderCheckError> {
    match environment_parts::startup_report(store).await {
        Ok(Some(view)) => Ok(PathBuf::from(view.start_folder)),
        Ok(None) => std::env::current_dir()
            .map_err(|_| FolderCheckError::Internal(START_FOLDER_UNAVAILABLE_TAG)),
        Err(_) => Err(FolderCheckError::Internal(START_FOLDER_UNAVAILABLE_TAG)),
    }
}

async fn folder_is_directory(folder_text: &str) -> Result<bool, &'static str> {
    let folder = PathBuf::from(folder_text);
    tokio::task::spawn_blocking(move || folder.is_dir())
        .await
        .map_err(|_| FOLDER_STAT_FAILED_TAG)
}

fn parse_request(payload: &Value) -> Result<DiffRequest, ()> {
    let object = payload.as_object().ok_or(())?;
    let folder = required_string(object, FOLDER_FIELD)?;
    let file_path = required_string(object, FILE_PATH_FIELD)?;
    let previous_path = optional_string(object, PREVIOUS_PATH_FIELD)?;
    let ignore_white_space = optional_bool(object, IGNORE_WHITE_SPACE_FIELD)?.unwrap_or(false);
    if !Path::new(&folder).is_absolute() {
        return Err(());
    }
    Ok(DiffRequest {
        folder,
        file_path,
        previous_path,
        ignore_white_space,
    })
}

fn required_string(object: &serde_json::Map<String, Value>, field: &str) -> Result<String, ()> {
    match object.get(field) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(()),
    }
}

fn optional_string(
    object: &serde_json::Map<String, Value>,
    field: &str,
) -> Result<Option<String>, ()> {
    match object.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        _ => Err(()),
    }
}

fn optional_bool(object: &serde_json::Map<String, Value>, field: &str) -> Result<Option<bool>, ()> {
    match object.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(value)) => Ok(Some(*value)),
        _ => Err(()),
    }
}

async fn read_diff(host: &HostHandle, request: &DiffRequest) -> Result<FileDiff, ReadError> {
    if Path::new(&request.file_path).is_absolute() {
        return read_absolute_diff(host, request).await;
    }
    let host_request = host_request(request, request.file_path.clone());
    send_file_diff(host, host_request).await
}

async fn read_absolute_diff(
    host: &HostHandle,
    request: &DiffRequest,
) -> Result<FileDiff, ReadError> {
    let state_request = RepositoryStateRequest {
        folder: request.folder.clone(),
    };
    match host
        .call(HostCall::ReadRepositoryState(state_request))
        .await
    {
        HostReply::RepositoryState { state } => {
            if !state.is_repository {
                return Ok(FileDiff::no_change());
            }
            let Some(root_text) = state.repository_root else {
                return Ok(FileDiff::no_change());
            };
            let relative = resolve_relative_path(root_text, request.file_path.clone()).await?;
            let host_request = host_request(request, relative);
            send_file_diff(host, host_request).await
        }
        HostReply::Error { error } => match error.tag() {
            HostErrorTag::GitError => {
                let probe = host_request(request, request.file_path.clone());
                send_file_diff(host, probe).await
            }
            _ => Err(ReadError::Failure(FileDiffFailure::GitError)),
        },
        _ => Err(ReadError::Failure(FileDiffFailure::GitError)),
    }
}

fn host_request(request: &DiffRequest, file_path: String) -> FileDiffRequest {
    FileDiffRequest {
        folder: request.folder.clone(),
        file_path,
        previous_path: request.previous_path.clone(),
        ignore_white_space: request.ignore_white_space,
    }
}

async fn resolve_relative_path(root_text: String, file_path: String) -> Result<String, ReadError> {
    let root = PathBuf::from(root_text);
    let target = PathBuf::from(file_path);
    let resolved = tokio::task::spawn_blocking(move || resolve_relative_blocking(&root, &target))
        .await
        .map_err(|_| ReadError::Internal(PATH_RESOLVE_FAILED_TAG))?;
    resolved.ok_or(ReadError::Failure(FileDiffFailure::PathOutsideRepository))
}

fn resolve_relative_blocking(root: &Path, target: &Path) -> Option<String> {
    let resolved_root = resolve_links(root).ok()?;
    let resolved_target = resolve_links(target).ok()?;
    relative_path_from_root(&resolved_root, &resolved_target)
}

fn resolve_links(path: &Path) -> Result<PathBuf, PathResolveError> {
    // Spec 19 B69 can replace link resolution in this one function.
    resolve_path_links(path)
}

fn relative_path_from_root(root: &Path, target: &Path) -> Option<String> {
    let root_parts = comparable_parts(root)?;
    let target_parts = comparable_parts(target)?;
    if target_parts.len() < root_parts.len() {
        return None;
    }
    if !root_parts
        .iter()
        .zip(target_parts.iter())
        .all(|(left, right)| left.0 == right.0)
    {
        return None;
    }
    let names: Vec<&str> = target_parts
        .iter()
        .skip(root_parts.len())
        .map(|(_, raw)| raw.as_str())
        .collect();
    Some(names.join("/"))
}

fn comparable_parts(path: &Path) -> Option<Vec<(String, String)>> {
    let mut parts = Vec::new();
    for component in path.components() {
        match component {
            Component::Prefix(prefix) => {
                let raw = prefix.as_os_str().to_string_lossy().into_owned();
                parts.push((normalized_component(&raw), raw));
            }
            Component::RootDir => parts.push(("root".to_string(), "/".to_string())),
            Component::Normal(name) => {
                let raw = name.to_string_lossy().into_owned();
                parts.push((normalized_component(&raw), raw));
            }
            Component::CurDir => {}
            Component::ParentDir => return None,
        }
    }
    Some(parts)
}

fn normalized_component(text: &str) -> String {
    if cfg!(windows) {
        text.replace('/', "\\").to_lowercase()
    } else {
        text.to_string()
    }
}

async fn send_file_diff(
    host: &HostHandle,
    request: FileDiffRequest,
) -> Result<FileDiff, ReadError> {
    match host.call(HostCall::ReadFileDiff(request)).await {
        HostReply::FileDiff { diff } => Ok(diff),
        HostReply::Error { error } => Err(host_error(error.tag())),
        _ => Err(ReadError::Failure(FileDiffFailure::GitError)),
    }
}

fn host_error(tag: HostErrorTag) -> ReadError {
    match tag {
        HostErrorTag::InvalidArgument | HostErrorTag::InvalidWorkingFolder => {
            ReadError::Failure(FileDiffFailure::InvalidRequest)
        }
        _ => ReadError::Failure(FileDiffFailure::GitError),
    }
}

fn success_response(state: &HttpState, id: Option<String>, name: &str, diff: FileDiff) -> Response {
    match serde_json::to_value(&diff) {
        Ok(payload) => respond::reply_response(id, name, payload),
        Err(_) => state.failed(ENCODE_FAILED_TAG, id, name),
    }
}

fn failure_response(id: Option<String>, name: &str, failure: FileDiffFailure) -> Response {
    if failure == FileDiffFailure::InvalidRequest {
        return respond::invalid_request(id, name, INVALID_PAYLOAD_MESSAGE);
    }
    let payload = respond::reason_payload(
        ErrorTag::InvalidRequest,
        failure.message(),
        failure.reason(),
    );
    respond::error_response(id, name, payload)
}
