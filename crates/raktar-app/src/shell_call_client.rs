//! Wrapper that binds shell worker client calls to an expected environment identity.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::mpsc::Sender;

use raktar_client::{
    AnswerApprovalRequestInput, AnswerApprovalRequestReply, CheckRequestInput, CheckRequestReply,
    ClientError, ConnectionClient, CreateProjectInput, CreateProjectReply, CreateThreadInput,
    CreateThreadReply, DeleteThreadInput, DeleteThreadReply, EditQueuedMessageInput,
    EditQueuedMessageReply, EmergencyStopInput, EmergencyStopReply, FileContentResult,
    FileDiffResult, HistoryPageReply, IdentityClient, LocalAgentSettingsReply,
    LocalAgentSettingsUpdate, RemoveQueuedMessageInput, RemoveQueuedMessageReply,
    RenameThreadInput, RenameThreadReply, SendMessageInput, SendMessageReply,
    ServerSettingsResetReply, SetThreadPermissionModeInput, SetThreadPermissionModeReply,
    StopThreadInput, StopThreadReply, VisitThreadInput, VisitThreadReply,
};
use serde_json::Value;

use crate::command_runner::CommandRunner;
use crate::shell_call_helpers::{
    CLIENT_UNAVAILABLE_MESSAGE, DiffCalls, FileDiffReadRequest, HistoryCalls, PendingHistoryReads,
};
use crate::shell_connection::LocalConnectionShell;
use crate::shell_runner::{FileContentReply, FileDiffReply, HistoryPageResult, ShellEvent};

/// Client handle that forwards an optional expected identity to `ConnectionClient`.
#[derive(Clone)]
pub(crate) enum ShellCallClient {
    Any(Arc<ConnectionClient>),
    Bound(IdentityClient),
}

macro_rules! forward_id_input {
    ($($name:ident($input:ty) -> $reply:ty),+ $(,)?) => {
        $(pub(crate) async fn $name(
            &self,
            command_id: &str,
            input: $input,
        ) -> Result<$reply, ClientError> {
            match self {
                Self::Any(client) => client.$name(command_id, input).await,
                Self::Bound(client) => client.$name(command_id, input).await,
            }
        })+
    };
}

impl ShellCallClient {
    pub(crate) fn new(client: Arc<ConnectionClient>, expected_identity: Option<String>) -> Self {
        match expected_identity {
            Some(identity) => Self::Bound(client.for_identity(identity)),
            None => Self::Any(client),
        }
    }

    pub(crate) async fn command(
        &self,
        command_id: &str,
        name: &str,
        payload: Value,
    ) -> Result<Value, ClientError> {
        match self {
            Self::Any(client) => client.command(command_id, name, payload).await,
            Self::Bound(client) => client.command(command_id, name, payload).await,
        }
    }

    pub(crate) async fn reset_server_settings(
        &self,
        command_id: &str,
    ) -> Result<ServerSettingsResetReply, ClientError> {
        match self {
            Self::Any(client) => client.reset_server_settings(command_id).await,
            Self::Bound(client) => client.reset_server_settings(command_id).await,
        }
    }

    pub(crate) async fn read_file_content(
        &self,
        folder: &str,
        file_path: &str,
    ) -> Result<FileContentResult, ClientError> {
        match self {
            Self::Any(client) => client.read_file_content(folder, file_path).await,
            Self::Bound(client) => client.read_file_content(folder, file_path).await,
        }
    }

    pub(crate) async fn read_file_diff(
        &self,
        folder: &str,
        file_path: &str,
        previous_path: Option<&str>,
        ignore_white_space: bool,
    ) -> Result<FileDiffResult, ClientError> {
        match self {
            Self::Any(client) => {
                client
                    .read_file_diff(folder, file_path, previous_path, ignore_white_space)
                    .await
            }
            Self::Bound(client) => {
                client
                    .read_file_diff(folder, file_path, previous_path, ignore_white_space)
                    .await
            }
        }
    }

    pub(crate) async fn read_history_page(
        &self,
        thread_id: &str,
        cursor: Option<&str>,
    ) -> Result<HistoryPageReply, ClientError> {
        match self {
            Self::Any(client) => client.read_history_page(thread_id, cursor).await,
            Self::Bound(client) => client.read_history_page(thread_id, cursor).await,
        }
    }

    forward_id_input! {
        create_project(CreateProjectInput) -> CreateProjectReply,
        create_thread(CreateThreadInput) -> CreateThreadReply,
        send_message(SendMessageInput) -> SendMessageReply,
        stop_thread(StopThreadInput) -> StopThreadReply,
        emergency_stop(EmergencyStopInput) -> EmergencyStopReply,
        set_thread_permission_mode(SetThreadPermissionModeInput) -> SetThreadPermissionModeReply,
        visit_thread(VisitThreadInput) -> VisitThreadReply,
        answer_approval_request(AnswerApprovalRequestInput) -> AnswerApprovalRequestReply,
        update_local_agent_settings(LocalAgentSettingsUpdate) -> LocalAgentSettingsReply,
        check_request(CheckRequestInput) -> CheckRequestReply,
        rename_thread(RenameThreadInput) -> RenameThreadReply,
        delete_thread(DeleteThreadInput) -> DeleteThreadReply,
        edit_queued_message(EditQueuedMessageInput) -> EditQueuedMessageReply,
        remove_queued_message(RemoveQueuedMessageInput) -> RemoveQueuedMessageReply,
    }
}

fn emit(events: &Sender<ShellEvent>, event: ShellEvent) {
    let _ = events.send(event);
}

pub(crate) struct FileReadRequest {
    pub(crate) read_id: u64,
    pub(crate) folder: String,
    pub(crate) file_path: String,
}

pub(crate) fn start_file_call(
    shell: &LocalConnectionShell,
    expected_identity: Option<String>,
    request: FileReadRequest,
    file_calls: &mut CommandRunner<(u64, Result<FileContentResult, ClientError>)>,
    pending_file_reads: &mut BTreeSet<u64>,
    events: &Sender<ShellEvent>,
) {
    let Some(client) = shell.call_client(expected_identity) else {
        emit(
            events,
            ShellEvent::FileContent {
                read_id: request.read_id,
                result: FileContentReply(Err(ClientError::runtime(CLIENT_UNAVAILABLE_MESSAGE))),
            },
        );
        return;
    };
    let read_id = request.read_id;
    pending_file_reads.insert(read_id);
    file_calls.start(read_id.to_string(), async move {
        let result = client
            .read_file_content(&request.folder, &request.file_path)
            .await;
        (read_id, result)
    });
}

pub(crate) fn fail_pending_file_reads(pending: &mut BTreeSet<u64>, events: &Sender<ShellEvent>) {
    let read_ids: Vec<u64> = pending.iter().copied().collect();
    pending.clear();
    for read_id in read_ids {
        emit(
            events,
            ShellEvent::FileContent {
                read_id,
                result: FileContentReply(Err(ClientError::runtime(CLIENT_UNAVAILABLE_MESSAGE))),
            },
        );
    }
}

pub(crate) fn start_file_diff_call(
    shell: &LocalConnectionShell,
    expected_identity: Option<String>,
    request: FileDiffReadRequest,
    diff_calls: &mut DiffCalls,
    pending_file_diff_reads: &mut BTreeSet<u64>,
    events: &Sender<ShellEvent>,
) {
    let Some(client) = shell.call_client(expected_identity) else {
        emit(
            events,
            ShellEvent::FileDiff {
                read_id: request.read_id,
                result: FileDiffReply(Err(ClientError::runtime(CLIENT_UNAVAILABLE_MESSAGE))),
            },
        );
        return;
    };
    let read_id = request.read_id;
    pending_file_diff_reads.insert(read_id);
    diff_calls.start(read_id.to_string(), async move {
        let result = client
            .read_file_diff(
                &request.folder,
                &request.file_path,
                request.previous_path.as_deref(),
                request.ignore_white_space,
            )
            .await;
        (read_id, result)
    });
}

pub(crate) fn fail_pending_file_diff_reads(
    pending: &mut BTreeSet<u64>,
    events: &Sender<ShellEvent>,
) {
    let read_ids: Vec<u64> = pending.iter().copied().collect();
    pending.clear();
    for read_id in read_ids {
        emit(
            events,
            ShellEvent::FileDiff {
                read_id,
                result: FileDiffReply(Err(ClientError::runtime(CLIENT_UNAVAILABLE_MESSAGE))),
            },
        );
    }
}

pub(crate) struct HistoryReadRequest {
    pub(crate) request_id: u64,
    pub(crate) thread_id: String,
    pub(crate) token: String,
}

pub(crate) fn start_history_page_call(
    shell: &LocalConnectionShell,
    expected_identity: Option<String>,
    request: HistoryReadRequest,
    history_calls: &mut HistoryCalls,
    pending_history_reads: &mut PendingHistoryReads,
    events: &Sender<ShellEvent>,
) {
    let HistoryReadRequest {
        request_id,
        thread_id,
        token,
    } = request;
    let environment_id = shell.view().identity.clone();
    let Some(client) = shell.call_client(expected_identity) else {
        emit(
            events,
            ShellEvent::HistoryPage {
                environment_id,
                request_id,
                thread_id,
                token,
                result: HistoryPageResult(Err(ClientError::runtime(CLIENT_UNAVAILABLE_MESSAGE))),
            },
        );
        return;
    };
    pending_history_reads.insert(
        request_id,
        (environment_id.clone(), thread_id.clone(), token.clone()),
    );
    history_calls.start(request_id.to_string(), async move {
        let result = client.read_history_page(&thread_id, Some(&token)).await;
        (environment_id, request_id, thread_id, token, result)
    });
}

pub(crate) fn fail_pending_history_reads(
    pending: &mut PendingHistoryReads,
    events: &Sender<ShellEvent>,
) {
    let entries: Vec<_> = std::mem::take(pending).into_iter().collect();
    for (request_id, (environment_id, thread_id, token)) in entries {
        emit(
            events,
            ShellEvent::HistoryPage {
                environment_id,
                request_id,
                thread_id,
                token,
                result: HistoryPageResult(Err(ClientError::runtime(CLIENT_UNAVAILABLE_MESSAGE))),
            },
        );
    }
}
