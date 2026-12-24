//! Helpers for shell worker calls that keep the worker module small.

use std::collections::BTreeSet;
use std::sync::mpsc::Sender;

use raktar_client::{
    CheckRequestInput, ClientError, ConnectionClient, FileContentResult, LocalAgentSettingsUpdate,
    SetThreadPermissionModeInput, SetThreadPermissionModeReply,
};

use crate::command_runner::CommandRunner;
use crate::shell_connection::LocalConnectionShell;
use crate::shell_runner::{
    CheckRequestOutcome, FileContentReply, LocalAgentSettingsOutcome, ShellEvent,
};

const CLIENT_UNAVAILABLE_MESSAGE: &str = "the connection client is not running";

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
