//! Helpers for shell worker calls that keep the worker module small.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::mpsc::Sender;

use raktar_client::{
    AnswerApprovalRequestInput, AnswerApprovalRequestReply, CheckRequestInput, ClientError,
    ConnectionClient, CreateProjectInput, CreateThreadInput, CreateThreadReply, DeleteThreadInput,
    DeleteThreadReply, EditQueuedMessageInput, EditQueuedMessageReply, EmergencyStopInput,
    EmergencyStopReply, FileContentResult, FileDiffResult, HistoryPageReply,
    LocalAgentSettingsUpdate, RemoveQueuedMessageInput, RemoveQueuedMessageReply,
    RenameThreadInput, RenameThreadReply, SendMessageInput, SendMessageReply,
    ServerSettingsResetReply, SetThreadPermissionModeInput, SetThreadPermissionModeReply,
    StopThreadInput, StopThreadReply, VisitThreadInput, VisitThreadReply,
};

use crate::add_step_model::ProjectCreateOutcome;
use crate::binding_shell_calls::{BindingResetCalls, BindingSaveCalls, poll_binding_calls};
use crate::command_runner::CommandRunner;
use crate::shell_connection::LocalConnectionShell;
use crate::shell_runner::{
    CheckRequestOutcome, FileContentReply, FileDiffReply, HistoryPageResult,
    LocalAgentSettingsOutcome, ShellEvent,
};

const CLIENT_UNAVAILABLE_MESSAGE: &str = "the connection client is not running";

pub(crate) type ProjectCalls = CommandRunner<ProjectCreateOutcome>;
pub(crate) type AnswerCalls = CommandRunner<Result<AnswerApprovalRequestReply, ClientError>>;
pub(crate) type FileCalls = CommandRunner<(u64, Result<FileContentResult, ClientError>)>;
pub(crate) type DiffCalls = CommandRunner<(u64, Result<FileDiffResult, ClientError>)>;
pub(crate) type HistoryCalls = CommandRunner<(
    Option<String>,
    u64,
    String,
    String,
    Result<HistoryPageReply, ClientError>,
)>;
pub(crate) type PendingHistoryReads = BTreeMap<u64, (Option<String>, String, String)>;
pub(crate) type SendCalls = CommandRunner<Result<SendMessageReply, ClientError>>;
pub(crate) type CreateCalls = CommandRunner<Result<CreateThreadReply, ClientError>>;
pub(crate) type VisitCalls = CommandRunner<Result<VisitThreadReply, ClientError>>;
pub(crate) type SettingsCalls = CommandRunner<LocalAgentSettingsOutcome>;
pub(crate) type ResetSettingsCalls = CommandRunner<Result<ServerSettingsResetReply, ClientError>>;
pub(crate) type CheckCalls = CommandRunner<CheckRequestOutcome>;
pub(crate) type ModeCalls = CommandRunner<Result<SetThreadPermissionModeReply, ClientError>>;
pub(crate) type EditQueueCalls = CommandRunner<(u64, Result<EditQueuedMessageReply, ClientError>)>;
pub(crate) type RemoveQueueCalls = CommandRunner<Result<RemoveQueuedMessageReply, ClientError>>;
pub(crate) type StopCalls = CommandRunner<Result<StopThreadReply, ClientError>>;
pub(crate) type RenameCalls = CommandRunner<Result<RenameThreadReply, ClientError>>;
pub(crate) type DeleteCalls = CommandRunner<Result<DeleteThreadReply, ClientError>>;
pub(crate) type EmergencyCalls =
    CommandRunner<(EmergencyStopInput, Result<EmergencyStopReply, ClientError>)>;

pub(crate) struct ShellCalls {
    pub(crate) project: ProjectCalls,
    pub(crate) answer: AnswerCalls,
    pub(crate) send: SendCalls,
    pub(crate) create: CreateCalls,
    pub(crate) visit: VisitCalls,
    pub(crate) settings: SettingsCalls,
    pub(crate) reset_settings: ResetSettingsCalls,
    pub(crate) check: CheckCalls,
    pub(crate) binding_save: BindingSaveCalls,
    pub(crate) binding_reset: BindingResetCalls,
    pub(crate) stop: StopCalls,
    pub(crate) rename: RenameCalls,
    pub(crate) delete: DeleteCalls,
    pub(crate) emergency: EmergencyCalls,
    pub(crate) file: FileCalls,
    pub(crate) diff: DiffCalls,
    pub(crate) history: HistoryCalls,
    pub(crate) mode: ModeCalls,
    pub(crate) edit_queue: EditQueueCalls,
    pub(crate) remove_queue: RemoveQueueCalls,
    pub(crate) pending_file_reads: BTreeSet<u64>,
    pub(crate) pending_file_diff_reads: BTreeSet<u64>,
    pub(crate) pending_history_reads: PendingHistoryReads,
}

impl ShellCalls {
    pub(crate) fn new() -> Self {
        Self {
            project: CommandRunner::new(),
            answer: CommandRunner::new(),
            send: CommandRunner::new(),
            create: CommandRunner::new(),
            visit: CommandRunner::new(),
            settings: CommandRunner::new(),
            reset_settings: CommandRunner::new(),
            check: CommandRunner::new(),
            binding_save: CommandRunner::new(),
            binding_reset: CommandRunner::new(),
            stop: CommandRunner::new(),
            rename: CommandRunner::new(),
            delete: CommandRunner::new(),
            emergency: CommandRunner::new(),
            file: CommandRunner::new(),
            diff: CommandRunner::new(),
            history: CommandRunner::new(),
            mode: CommandRunner::new(),
            edit_queue: CommandRunner::new(),
            remove_queue: CommandRunner::new(),
            pending_file_reads: BTreeSet::new(),
            pending_file_diff_reads: BTreeSet::new(),
            pending_history_reads: BTreeMap::new(),
        }
    }

    pub(crate) fn clear(&mut self) {
        self.project.clear();
        self.answer.clear();
        self.send.clear();
        self.create.clear();
        self.visit.clear();
        self.settings.clear();
        self.reset_settings.clear();
        self.check.clear();
        self.binding_save.clear();
        self.binding_reset.clear();
        self.stop.clear();
        self.rename.clear();
        self.delete.clear();
        self.emergency.clear();
        self.file.clear();
        self.diff.clear();
        self.history.clear();
        self.mode.clear();
        self.edit_queue.clear();
        self.remove_queue.clear();
    }

    pub(crate) fn clear_for_identity_change(&mut self) {
        self.clear();
        self.pending_file_reads.clear();
        self.pending_file_diff_reads.clear();
        self.pending_history_reads.clear();
    }
}

pub(crate) fn poll_calls(calls: &mut ShellCalls, events: &Sender<ShellEvent>) {
    poll_command_calls(calls, events);
    poll_read_calls(calls, events);
    poll_mode_and_queue_calls(calls, events);
    poll_binding_calls(&mut calls.binding_save, &mut calls.binding_reset, events);
}

fn poll_command_calls(calls: &mut ShellCalls, events: &Sender<ShellEvent>) {
    for (command_id, result) in calls.project.poll_ready() {
        emit(events, ShellEvent::ProjectCreate { command_id, result });
    }
    for (command_id, result) in calls.answer.poll_ready() {
        emit(events, ShellEvent::ApprovalAnswer { command_id, result });
    }
    for (command_id, result) in calls.send.poll_ready() {
        emit(events, ShellEvent::SendMessage { command_id, result });
    }
    for (command_id, result) in calls.create.poll_ready() {
        emit(events, ShellEvent::CreateThread { command_id, result });
    }
    for (command_id, result) in calls.visit.poll_ready() {
        emit(events, ShellEvent::VisitThread { command_id, result });
    }
    poll_settings_and_thread_calls(calls, events);
}

fn poll_settings_and_thread_calls(calls: &mut ShellCalls, events: &Sender<ShellEvent>) {
    for (command_id, result) in calls.settings.poll_ready() {
        emit(
            events,
            ShellEvent::LocalAgentSettingsUpdate { command_id, result },
        );
    }
    for (command_id, result) in calls.reset_settings.poll_ready() {
        emit(
            events,
            ShellEvent::ServerSettingsReset { command_id, result },
        );
    }
    for (command_id, result) in calls.check.poll_ready() {
        emit(events, ShellEvent::CheckRequest { command_id, result });
    }
    for (command_id, result) in calls.stop.poll_ready() {
        emit(events, ShellEvent::StopThread { command_id, result });
    }
    for (command_id, result) in calls.rename.poll_ready() {
        emit(events, ShellEvent::RenameThread { command_id, result });
    }
    for (command_id, result) in calls.delete.poll_ready() {
        emit(events, ShellEvent::DeleteThread { command_id, result });
    }
    for (command_id, (input, result)) in calls.emergency.poll_ready() {
        emit(
            events,
            ShellEvent::EmergencyStop {
                command_id,
                input,
                result,
            },
        );
    }
}

fn poll_read_calls(calls: &mut ShellCalls, events: &Sender<ShellEvent>) {
    for (_command_id, (read_id, result)) in calls.file.poll_ready() {
        calls.pending_file_reads.remove(&read_id);
        emit(
            events,
            ShellEvent::FileContent {
                read_id,
                result: FileContentReply(result),
            },
        );
    }
    for (_command_id, (read_id, result)) in calls.diff.poll_ready() {
        calls.pending_file_diff_reads.remove(&read_id);
        emit(
            events,
            ShellEvent::FileDiff {
                read_id,
                result: FileDiffReply(result),
            },
        );
    }
    for (_command_id, (environment_id, request_id, thread_id, token, result)) in
        calls.history.poll_ready()
    {
        calls.pending_history_reads.remove(&request_id);
        emit(
            events,
            ShellEvent::HistoryPage {
                environment_id,
                request_id,
                thread_id,
                token,
                result: HistoryPageResult(result),
            },
        );
    }
}

fn poll_mode_and_queue_calls(calls: &mut ShellCalls, events: &Sender<ShellEvent>) {
    for (command_id, result) in calls.mode.poll_ready() {
        emit(
            events,
            ShellEvent::SetThreadPermissionMode { command_id, result },
        );
    }
    for (command_id, (attempt_id, result)) in calls.edit_queue.poll_ready() {
        emit(
            events,
            ShellEvent::EditQueuedMessage {
                command_id,
                attempt_id,
                result,
            },
        );
    }
    for (command_id, result) in calls.remove_queue.poll_ready() {
        emit(
            events,
            ShellEvent::RemoveQueuedMessage { command_id, result },
        );
    }
}

pub(crate) struct FileDiffReadRequest {
    pub(crate) read_id: u64,
    pub(crate) folder: String,
    pub(crate) file_path: String,
    pub(crate) previous_path: Option<String>,
    pub(crate) ignore_white_space: bool,
}

fn emit(events: &Sender<ShellEvent>, event: ShellEvent) {
    let _ = events.send(event);
}

pub(crate) fn start_file_call(
    shell: &LocalConnectionShell,
    read_id: u64,
    folder: String,
    file_path: String,
    file_calls: &mut CommandRunner<(u64, Result<FileContentResult, ClientError>)>,
    pending_file_reads: &mut BTreeSet<u64>,
    events: &Sender<ShellEvent>,
) {
    let Some(client) = shell.client() else {
        emit(
            events,
            ShellEvent::FileContent {
                read_id,
                result: FileContentReply(Err(ClientError::runtime(CLIENT_UNAVAILABLE_MESSAGE))),
            },
        );
        return;
    };
    pending_file_reads.insert(read_id);
    let call_id = read_id.to_string();
    file_calls.start(call_id, async move {
        let result = read_file_content(client, folder, file_path).await;
        (read_id, result)
    });
}

async fn read_file_content(
    client: std::sync::Arc<ConnectionClient>,
    folder: String,
    file_path: String,
) -> Result<FileContentResult, ClientError> {
    client.read_file_content(&folder, &file_path).await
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
    request: FileDiffReadRequest,
    diff_calls: &mut DiffCalls,
    pending_file_diff_reads: &mut BTreeSet<u64>,
    events: &Sender<ShellEvent>,
) {
    let Some(client) = shell.client() else {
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
    let call_id = read_id.to_string();
    diff_calls.start(
        call_id,
        async move { read_file_diff(client, request).await },
    );
}

async fn read_file_diff(
    client: Arc<ConnectionClient>,
    request: FileDiffReadRequest,
) -> (u64, Result<FileDiffResult, ClientError>) {
    let result = client
        .read_file_diff(
            &request.folder,
            &request.file_path,
            request.previous_path.as_deref(),
            request.ignore_white_space,
        )
        .await;
    (request.read_id, result)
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

pub(crate) fn start_history_page_call(
    shell: &LocalConnectionShell,
    request_id: u64,
    thread_id: String,
    token: String,
    history_calls: &mut HistoryCalls,
    pending_history_reads: &mut PendingHistoryReads,
    events: &Sender<ShellEvent>,
) {
    let environment_id = shell.view().identity.clone();
    let Some(client) = shell.client() else {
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
    let call_id = request_id.to_string();
    history_calls.start(call_id, async move {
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

pub(crate) fn start_project_call(
    shell: &LocalConnectionShell,
    command_id: String,
    input: CreateProjectInput,
    project_calls: &mut ProjectCalls,
    events: &Sender<ShellEvent>,
) {
    let Some(client) = shell.client() else {
        emit(
            events,
            ShellEvent::ProjectCreate {
                command_id,
                result: Err(ClientError::runtime(CLIENT_UNAVAILABLE_MESSAGE)),
            },
        );
        return;
    };
    let call_id = command_id.clone();
    project_calls.start(command_id, async move {
        match client.create_project(&call_id, input).await {
            Ok(reply) => Ok(reply.project.project_id),
            Err(error) => Err(error),
        }
    });
}

pub(crate) fn start_answer_call(
    shell: &LocalConnectionShell,
    command_id: String,
    input: AnswerApprovalRequestInput,
    answer_calls: &mut AnswerCalls,
    events: &Sender<ShellEvent>,
) {
    let Some(client) = shell.client() else {
        emit(
            events,
            ShellEvent::ApprovalAnswer {
                command_id,
                result: Err(ClientError::runtime(CLIENT_UNAVAILABLE_MESSAGE)),
            },
        );
        return;
    };
    let call_id = command_id.clone();
    answer_calls.start(command_id, async move {
        client.answer_approval_request(&call_id, input).await
    });
}

pub(crate) fn start_send_call(
    shell: &LocalConnectionShell,
    command_id: String,
    input: SendMessageInput,
    send_calls: &mut SendCalls,
    events: &Sender<ShellEvent>,
) {
    let Some(client) = shell.client() else {
        emit(
            events,
            ShellEvent::SendMessage {
                command_id,
                result: Err(ClientError::runtime(CLIENT_UNAVAILABLE_MESSAGE)),
            },
        );
        return;
    };
    let call_id = command_id.clone();
    send_calls.start(command_id, async move {
        client.send_message(&call_id, input).await
    });
}

pub(crate) fn start_create_thread_call(
    shell: &LocalConnectionShell,
    command_id: String,
    input: CreateThreadInput,
    create_calls: &mut CreateCalls,
    events: &Sender<ShellEvent>,
) {
    let Some(client) = shell.client() else {
        emit(
            events,
            ShellEvent::CreateThread {
                command_id,
                result: Err(ClientError::runtime(CLIENT_UNAVAILABLE_MESSAGE)),
            },
        );
        return;
    };
    let call_id = command_id.clone();
    create_calls.start(command_id, async move {
        client.create_thread(&call_id, input).await
    });
}

pub(crate) fn start_visit_call(
    shell: &LocalConnectionShell,
    command_id: String,
    input: VisitThreadInput,
    visit_calls: &mut VisitCalls,
    events: &Sender<ShellEvent>,
) {
    let Some(client) = shell.client() else {
        emit(
            events,
            ShellEvent::VisitThread {
                command_id,
                result: Err(ClientError::runtime(CLIENT_UNAVAILABLE_MESSAGE)),
            },
        );
        return;
    };
    let call_id = command_id.clone();
    visit_calls.start(command_id, async move {
        client.visit_thread(&call_id, input).await
    });
}

pub(crate) fn start_stop_call(
    shell: &LocalConnectionShell,
    command_id: String,
    input: StopThreadInput,
    stop_calls: &mut StopCalls,
    events: &Sender<ShellEvent>,
) {
    let Some(client) = shell.client() else {
        emit(
            events,
            ShellEvent::StopThread {
                command_id,
                result: Err(ClientError::runtime(CLIENT_UNAVAILABLE_MESSAGE)),
            },
        );
        return;
    };
    let call_id = command_id.clone();
    stop_calls.start(command_id, async move {
        client.stop_thread(&call_id, input).await
    });
}

pub(crate) fn start_rename_call(
    shell: &LocalConnectionShell,
    command_id: String,
    input: RenameThreadInput,
    rename_calls: &mut RenameCalls,
    events: &Sender<ShellEvent>,
) {
    let Some(client) = shell.client() else {
        emit(
            events,
            ShellEvent::RenameThread {
                command_id,
                result: Err(ClientError::runtime(CLIENT_UNAVAILABLE_MESSAGE)),
            },
        );
        return;
    };
    let call_id = command_id.clone();
    rename_calls.start(command_id, async move {
        client.rename_thread(&call_id, input).await
    });
}

pub(crate) fn start_delete_call(
    shell: &LocalConnectionShell,
    command_id: String,
    input: DeleteThreadInput,
    delete_calls: &mut DeleteCalls,
    events: &Sender<ShellEvent>,
) {
    let Some(client) = shell.client() else {
        emit(
            events,
            ShellEvent::DeleteThread {
                command_id,
                result: Err(ClientError::runtime(CLIENT_UNAVAILABLE_MESSAGE)),
            },
        );
        return;
    };
    let call_id = command_id.clone();
    delete_calls.start(command_id, async move {
        client.delete_thread(&call_id, input).await
    });
}

pub(crate) fn start_emergency_call(
    shell: &LocalConnectionShell,
    command_id: String,
    input: EmergencyStopInput,
    emergency_calls: &mut EmergencyCalls,
    events: &Sender<ShellEvent>,
) {
    let Some(client) = shell.client() else {
        emit(
            events,
            ShellEvent::EmergencyStop {
                command_id,
                input,
                result: Err(ClientError::runtime(CLIENT_UNAVAILABLE_MESSAGE)),
            },
        );
        return;
    };
    let call_id = command_id.clone();
    let event_input = input.clone();
    emergency_calls.start(command_id, async move {
        (event_input, client.emergency_stop(&call_id, input).await)
    });
}

pub(crate) fn start_local_agent_settings_update(
    calls: &mut CommandRunner<LocalAgentSettingsOutcome>,
    shell: &LocalConnectionShell,
    events: &Sender<ShellEvent>,
    command_id: String,
    input: LocalAgentSettingsUpdate,
) {
    if let Some(client) = shell.client() {
        let call_id = command_id.clone();
        calls.start(command_id, async move {
            client.update_local_agent_settings(&call_id, input).await
        });
    } else {
        emit(
            events,
            ShellEvent::LocalAgentSettingsUpdate {
                command_id,
                result: Err(ClientError::runtime(CLIENT_UNAVAILABLE_MESSAGE)),
            },
        );
    }
}

pub(crate) fn start_server_settings_reset_call(
    calls: &mut ResetSettingsCalls,
    shell: &LocalConnectionShell,
    events: &Sender<ShellEvent>,
    command_id: String,
) {
    if let Some(client) = shell.client() {
        let call_id = command_id.clone();
        calls.start(command_id, async move {
            client.reset_server_settings(&call_id).await
        });
    } else {
        emit(
            events,
            ShellEvent::ServerSettingsReset {
                command_id,
                result: Err(ClientError::runtime(CLIENT_UNAVAILABLE_MESSAGE)),
            },
        );
    }
}

pub(crate) fn start_check_request(
    calls: &mut CommandRunner<CheckRequestOutcome>,
    shell: &LocalConnectionShell,
    events: &Sender<ShellEvent>,
    command_id: String,
    input: CheckRequestInput,
) {
    if let Some(client) = shell.client() {
        let call_id = command_id.clone();
        calls.start(command_id, async move {
            client.check_request(&call_id, input).await
        });
    } else {
        emit(
            events,
            ShellEvent::CheckRequest {
                command_id,
                result: Err(ClientError::runtime(CLIENT_UNAVAILABLE_MESSAGE)),
            },
        );
    }
}

pub(crate) fn start_mode_call(
    calls: &mut CommandRunner<Result<SetThreadPermissionModeReply, ClientError>>,
    shell: &LocalConnectionShell,
    events: &Sender<ShellEvent>,
    command_id: String,
    input: SetThreadPermissionModeInput,
) {
    if let Some(client) = shell.client() {
        let call_id = command_id.clone();
        calls.start(command_id, async move {
            client.set_thread_permission_mode(&call_id, input).await
        });
    } else {
        emit(
            events,
            ShellEvent::SetThreadPermissionMode {
                command_id,
                result: Err(ClientError::runtime(CLIENT_UNAVAILABLE_MESSAGE)),
            },
        );
    }
}

pub(crate) fn start_edit_queued_message_call(
    calls: &mut EditQueueCalls,
    shell: &LocalConnectionShell,
    events: &Sender<ShellEvent>,
    command_id: String,
    attempt_id: u64,
    input: EditQueuedMessageInput,
) {
    if let Some(client) = shell.client() {
        let call_id = command_id.clone();
        calls.start(command_id, async move {
            (
                attempt_id,
                client.edit_queued_message(&call_id, input).await,
            )
        });
    } else {
        emit(
            events,
            ShellEvent::EditQueuedMessage {
                command_id,
                attempt_id,
                result: Err(ClientError::runtime(CLIENT_UNAVAILABLE_MESSAGE)),
            },
        );
    }
}

pub(crate) fn start_remove_queued_message_call(
    calls: &mut RemoveQueueCalls,
    shell: &LocalConnectionShell,
    events: &Sender<ShellEvent>,
    command_id: String,
    input: RemoveQueuedMessageInput,
) {
    if let Some(client) = shell.client() {
        let call_id = command_id.clone();
        calls.start(command_id, async move {
            client.remove_queued_message(&call_id, input).await
        });
    } else {
        emit(
            events,
            ShellEvent::RemoveQueuedMessage {
                command_id,
                result: Err(ClientError::runtime(CLIENT_UNAVAILABLE_MESSAGE)),
            },
        );
    }
}
