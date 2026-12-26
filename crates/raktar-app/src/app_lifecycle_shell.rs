//! Shell command dispatch and event polling helpers for `AppRuntime`.

use gpui::App;
use raktar_client::{
    AnswerApprovalRequestInput, CheckRequestInput, CreateProjectInput, CreateThreadInput,
    DeleteThreadInput, EditQueuedMessageInput, EmergencyStopInput, LocalAgentSettingsUpdate,
    RemoveQueuedMessageInput, RenameThreadInput, SendMessageInput, SetThreadPermissionModeInput,
    StopThreadInput, VisitThreadInput,
};

use crate::app_lifecycle::AppRuntime;
use crate::shell_runner::{ShellEvent, ShellHandle};
use crate::shell_targeted::TargetedShellHandle;

/// Return the live connection state and identity without draining shell events.
#[cfg(any(test, feature = "test-support"))]
pub fn shell_live_connection(cx: &App) -> Option<(raktar_client::ConnectionState, Option<String>)> {
    let runtime = cx.try_global::<AppRuntime>()?;
    runtime.shell.as_ref().map(ShellHandle::live_connection)
}

pub(crate) fn snapshot_error(cx: &App) -> Option<String> {
    let runtime = cx.try_global::<AppRuntime>()?;
    if runtime.window_replacement_pending {
        return None;
    }
    let shell = runtime.shell.as_ref()?;
    shell
        .request_snapshot()
        .err()
        .map(|error| error.message().to_string())
}

pub(crate) fn drain_shell_events(cx: &App) -> Vec<ShellEvent> {
    cx.try_global::<AppRuntime>()
        .and_then(|runtime| runtime.shell.as_ref())
        .map_or_else(Vec::new, ShellHandle::drain_events)
}

pub(crate) fn retry_shell(cx: &App) -> Option<String> {
    let runtime = cx.try_global::<AppRuntime>()?;
    if runtime.window_replacement_pending {
        return None;
    }
    let shell = runtime.shell.as_ref()?;
    shell
        .request_retry()
        .err()
        .map(|error| error.message().to_string())
}

pub(crate) fn set_shell_thread(cx: &App, route: Option<String>) -> Option<String> {
    active_shell(cx)?
        .set_thread(route)
        .err()
        .map(|e| e.message().to_string())
}

fn active_shell(cx: &App) -> Option<TargetedShellHandle<'_>> {
    let rt = cx.try_global::<AppRuntime>()?;
    if rt.window_replacement_pending {
        return None;
    }
    Some(
        rt.shell
            .as_ref()?
            .for_identity(rt.last_environment_identity.clone()),
    )
}

pub(crate) fn start_project_create(
    cx: &App,
    command_id: String,
    input: CreateProjectInput,
) -> bool {
    with_shell(cx, |shell| shell.start_project_create(command_id, input))
}

pub(crate) fn start_file_content_read(
    cx: &App,
    read_id: u64,
    folder: String,
    file_path: String,
) -> bool {
    with_shell(cx, |s| {
        s.start_file_content_read(read_id, folder, file_path)
    })
}

pub(crate) fn start_file_diff_read(
    cx: &App,
    read_id: u64,
    folder: String,
    file_path: String,
    previous_path: Option<String>,
    ignore_white_space: bool,
) -> bool {
    with_shell(cx, |s| {
        s.start_file_diff_read(
            read_id,
            folder,
            file_path,
            previous_path,
            ignore_white_space,
        )
    })
}

pub(crate) fn start_history_page_read(
    cx: &App,
    request_id: u64,
    thread_id: String,
    token: String,
) -> bool {
    with_shell(cx, |s| {
        s.start_history_page_read(request_id, thread_id, token)
    })
}

pub(crate) fn start_send_message(cx: &App, command_id: String, input: SendMessageInput) -> bool {
    with_shell(cx, |s| s.start_send_message(command_id, input))
}

pub(crate) fn start_set_thread_permission_mode(
    cx: &App,
    command_id: String,
    input: SetThreadPermissionModeInput,
) -> bool {
    with_shell(cx, |s| {
        s.start_set_thread_permission_mode(command_id, input)
    })
}

pub(crate) fn start_edit_queued_message(
    cx: &App,
    command_id: String,
    attempt_id: u64,
    input: EditQueuedMessageInput,
) -> bool {
    with_shell(cx, |s| {
        s.start_edit_queued_message(command_id, attempt_id, input)
    })
}

pub(crate) fn start_remove_queued_message(
    cx: &App,
    command_id: String,
    input: RemoveQueuedMessageInput,
) -> bool {
    with_shell(cx, |s| s.start_remove_queued_message(command_id, input))
}

pub(crate) fn start_create_thread(cx: &App, command_id: String, input: CreateThreadInput) -> bool {
    with_shell(cx, |s| s.start_create_thread(command_id, input))
}

pub(crate) fn with_shell(
    cx: &App,
    run: impl FnOnce(TargetedShellHandle<'_>) -> Result<(), crate::shell_runner::ShellWorkerError>,
) -> bool {
    active_shell(cx).is_some_and(|s| run(s).is_ok())
}

pub(crate) fn start_thread_visit(cx: &App, command_id: String, input: VisitThreadInput) -> bool {
    with_shell(cx, |shell| shell.start_thread_visit(command_id, input))
}

pub(crate) fn start_stop_thread(cx: &App, command_id: String, input: StopThreadInput) -> bool {
    with_shell(cx, |shell| shell.start_stop_thread(command_id, input))
}

pub(crate) fn start_rename_thread(cx: &App, command_id: String, input: RenameThreadInput) -> bool {
    with_shell(cx, |shell| shell.start_rename_thread(command_id, input))
}

pub(crate) fn start_delete_thread(cx: &App, command_id: String, input: DeleteThreadInput) -> bool {
    with_shell(cx, |shell| shell.start_delete_thread(command_id, input))
}

pub(crate) fn start_emergency_stop(
    cx: &App,
    command_id: String,
    input: EmergencyStopInput,
) -> bool {
    with_shell(cx, |shell| shell.start_emergency_stop(command_id, input))
}

pub(crate) fn start_thread_lookup(
    cx: &App,
    thread_id: String,
    first_message_id: Option<String>,
) -> bool {
    with_shell(cx, |shell| shell.lookup_thread(thread_id, first_message_id))
}

pub(crate) fn start_approval_answer(
    cx: &App,
    command_id: String,
    input: AnswerApprovalRequestInput,
) -> bool {
    with_shell(cx, |shell| shell.start_approval_answer(command_id, input))
}

pub(crate) fn start_local_agent_settings_update(
    cx: &App,
    command_id: String,
    input: LocalAgentSettingsUpdate,
) -> bool {
    with_shell(cx, |shell| {
        shell.start_local_agent_settings_update(command_id, input)
    })
}

pub(crate) fn start_server_settings_reset(cx: &App, command_id: String) -> bool {
    with_shell(cx, |shell| shell.start_server_settings_reset(command_id))
}

pub(crate) fn request_check(cx: &App, command_id: String, input: CheckRequestInput) -> bool {
    with_shell(cx, |shell| shell.request_check(command_id, input))
}
