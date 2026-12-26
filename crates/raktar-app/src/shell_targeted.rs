//! Identity-scoped commands, dispatch, and rejection helpers for the shell worker.

use std::sync::mpsc::Sender;

use raktar_client::{
    AnswerApprovalRequestInput, CheckRequestInput, ClientError, CreateProjectInput,
    CreateThreadInput, DeleteThreadInput, EditQueuedMessageInput, EmergencyStopInput,
    FailureReason, LocalAgentSettingsUpdate, RemoveQueuedMessageInput, RenameThreadInput,
    SendMessageInput, SetThreadPermissionModeInput, StopThreadInput, VisitThreadInput,
};

use crate::binding_shell_calls::{BindingShellCommand, run_binding_shell_command};
use crate::promoting_draft_recovery::PromotingAnswer;
use crate::shell_call_helpers::{
    FileDiffReadRequest, FileReadRequest, HistoryReadRequest, ShellCalls, start_answer_call,
    start_check_request, start_create_thread_call, start_delete_call,
    start_edit_queued_message_call, start_emergency_call, start_file_call, start_file_diff_call,
    start_history_page_call, start_local_agent_settings_update, start_mode_call,
    start_project_call, start_remove_queued_message_call, start_rename_call, start_send_call,
    start_server_settings_reset_call, start_stop_call, start_visit_call,
};
use crate::shell_connection::LocalConnectionShell;
use crate::shell_runner::{ShellCommand, ShellEvent, ShellHandle, ShellWorkerError};
use crate::shell_types::{FileContentReply, FileDiffReply, HistoryPageResult, emit};

const IDENTITY_MISMATCH_MESSAGE: &str = "the server identity changed before the command ran";

pub(crate) enum ExpectedIdentity {
    #[cfg(any(test, feature = "test-support"))]
    Any,
    Exact(Option<String>),
}

pub(crate) enum TargetedShellCommand {
    SetThread(Option<String>),
    LookupThread {
        thread_id: String,
        first_message_id: Option<String>,
    },
    CreateProject(String, CreateProjectInput),
    AnswerApproval(String, AnswerApprovalRequestInput),
    SendMessage(String, SendMessageInput),
    CreateThread(String, CreateThreadInput),
    VisitThread(String, VisitThreadInput),
    UpdateLocalAgentSettings(String, LocalAgentSettingsUpdate),
    ResetServerSettings(String),
    CheckRequest(String, CheckRequestInput),
    KeyboardBinding(BindingShellCommand),
    StopThread(String, StopThreadInput),
    RenameThread(String, RenameThreadInput),
    DeleteThread(String, DeleteThreadInput),
    EmergencyStop(String, EmergencyStopInput),
    ReadFile {
        read_id: u64,
        folder: String,
        file_path: String,
    },
    ReadFileDiff(FileDiffReadRequest),
    ReadHistoryPage {
        request_id: u64,
        thread_id: String,
        token: String,
    },
    SetThreadPermissionMode(String, SetThreadPermissionModeInput),
    EditQueuedMessage(String, u64, EditQueuedMessageInput),
    RemoveQueuedMessage(String, RemoveQueuedMessageInput),
}

macro_rules! cmd_methods {
    ($($name:ident => $variant:ident($input:ty)),+ $(,)?) => {
        $(pub fn $name(&self, command_id: String, input: $input) -> Result<(), ShellWorkerError> {
            self.send_action(TargetedShellCommand::$variant(command_id, input))
        })+
    };
}

macro_rules! reject_arms {
    ($ev:expr, $err:expr, $action:expr, { $($pat:pat => $out:expr),+ $(,)? }, $rest:expr) => {
        match $action {
            $($pat => emit($ev, $out),)+
            other => $rest(other),
        }
    };
}

macro_rules! dispatch_calls {
    ($sh:expr, $id_opt:expr, $calls:expr, $ev:expr, $cmd:expr, { $($var:ident => $f:ident($field:ident)),+ $(,)? }, $rest:expr) => {
        match $cmd {
            $(TargetedShellCommand::$var(id, input) => $f($sh, $id_opt, id, input, &mut $calls.$field, $ev),)+
            other => $rest(other),
        }
    };
}

macro_rules! dispatch_misc {
    ($sh:expr, $id_opt:expr, $calls:expr, $ev:expr, $cmd:expr, { $($var:ident => $f:ident($field:ident)),+ $(,)? }, $rest:expr) => {
        match $cmd {
            $(TargetedShellCommand::$var(id, input) => $f(&mut $calls.$field, $sh, $id_opt, $ev, id, input),)+
            other => $rest(other),
        }
    };
}

/// Shell command handle bound to the environment identity shown by the window.
pub struct TargetedShellHandle<'a> {
    shell: &'a ShellHandle,
    expected_identity: Option<String>,
}

impl<'a> TargetedShellHandle<'a> {
    pub(crate) fn new(shell: &'a ShellHandle, expected_identity: Option<String>) -> Self {
        Self {
            shell,
            expected_identity,
        }
    }
    pub(crate) fn send_action(&self, action: TargetedShellCommand) -> Result<(), ShellWorkerError> {
        let expected_identity = ExpectedIdentity::Exact(self.expected_identity.clone());
        self.shell.send_command(ShellCommand::Targeted {
            expected_identity,
            action: Box::new(action),
        })
    }
    pub fn set_thread(&self, id: Option<String>) -> Result<(), ShellWorkerError> {
        self.send_action(TargetedShellCommand::SetThread(id))
    }
    pub fn lookup_thread(
        &self,
        thread_id: String,
        first_message_id: Option<String>,
    ) -> Result<(), ShellWorkerError> {
        self.send_action(TargetedShellCommand::LookupThread {
            thread_id,
            first_message_id,
        })
    }
    pub fn start_server_settings_reset(&self, command_id: String) -> Result<(), ShellWorkerError> {
        self.send_action(TargetedShellCommand::ResetServerSettings(command_id))
    }
    pub fn start_edit_queued_message(
        &self,
        command_id: String,
        attempt_id: u64,
        input: EditQueuedMessageInput,
    ) -> Result<(), ShellWorkerError> {
        self.send_action(TargetedShellCommand::EditQueuedMessage(
            command_id, attempt_id, input,
        ))
    }
    pub fn start_file_content_read(
        &self,
        read_id: u64,
        folder: String,
        file_path: String,
    ) -> Result<(), ShellWorkerError> {
        self.send_action(TargetedShellCommand::ReadFile {
            read_id,
            folder,
            file_path,
        })
    }
    pub fn start_file_diff_read(
        &self,
        read_id: u64,
        folder: String,
        file_path: String,
        previous_path: Option<String>,
        ignore_white_space: bool,
    ) -> Result<(), ShellWorkerError> {
        let req = FileDiffReadRequest {
            read_id,
            folder,
            file_path,
            previous_path,
            ignore_white_space,
        };
        self.send_action(TargetedShellCommand::ReadFileDiff(req))
    }
    pub fn start_history_page_read(
        &self,
        request_id: u64,
        thread_id: String,
        token: String,
    ) -> Result<(), ShellWorkerError> {
        self.send_action(TargetedShellCommand::ReadHistoryPage {
            request_id,
            thread_id,
            token,
        })
    }
    cmd_methods! {
        start_project_create => CreateProject(CreateProjectInput),
        start_approval_answer => AnswerApproval(AnswerApprovalRequestInput),
        start_send_message => SendMessage(SendMessageInput),
        start_create_thread => CreateThread(CreateThreadInput),
        start_thread_visit => VisitThread(VisitThreadInput),
        start_local_agent_settings_update => UpdateLocalAgentSettings(LocalAgentSettingsUpdate),
        request_check => CheckRequest(CheckRequestInput),
        start_set_thread_permission_mode => SetThreadPermissionMode(SetThreadPermissionModeInput),
        start_remove_queued_message => RemoveQueuedMessage(RemoveQueuedMessageInput),
        start_stop_thread => StopThread(StopThreadInput),
        start_rename_thread => RenameThread(RenameThreadInput),
        start_delete_thread => DeleteThread(DeleteThreadInput),
        start_emergency_stop => EmergencyStop(EmergencyStopInput),
    }
}

pub(crate) fn identity_mismatch_error() -> ClientError {
    ClientError::protocol_with(
        FailureReason::EnvironmentMismatch,
        IDENTITY_MISMATCH_MESSAGE,
    )
}

pub(crate) fn reject_targeted_command(
    expected: Option<String>,
    action: TargetedShellCommand,
    events: &Sender<ShellEvent>,
) {
    use BindingShellCommand as B;
    use ShellEvent as E;
    use TargetedShellCommand as T;
    let err = identity_mismatch_error();
    reject_arms!(events, err, action, {
        T::LookupThread { thread_id, .. } => E::ThreadLookup { environment_id: expected, thread_id, answer: PromotingAnswer::NoAnswerYet },
        T::CreateProject(command_id, _) => E::ProjectCreate { command_id, result: Err(err) },
        T::AnswerApproval(command_id, _) => E::ApprovalAnswer { command_id, result: Err(err) },
        T::SendMessage(command_id, _) => E::SendMessage { command_id, result: Err(err) },
        T::CreateThread(command_id, _) => E::CreateThread { command_id, result: Err(err) },
        T::VisitThread(command_id, _) => E::VisitThread { command_id, result: Err(err) },
        T::UpdateLocalAgentSettings(command_id, _) => E::LocalAgentSettingsUpdate { command_id, result: Err(err) },
        T::ResetServerSettings(command_id) => E::ServerSettingsReset { command_id, result: Err(err) },
        T::CheckRequest(command_id, _) => E::CheckRequest { command_id, result: Err(err) },
        T::KeyboardBinding(B::Save { command_id, .. }) => E::KeyboardBindingSave { command_id, result: Err(err) },
        T::KeyboardBinding(B::Reset { command_id, .. }) => E::KeyboardBindingReset { command_id, result: Err(err) },
        T::StopThread(command_id, _) => E::StopThread { command_id, result: Err(err) },
        T::RenameThread(command_id, _) => E::RenameThread { command_id, result: Err(err) },
        T::DeleteThread(command_id, _) => E::DeleteThread { command_id, result: Err(err) },
        T::SetThreadPermissionMode(command_id, _) => E::SetThreadPermissionMode { command_id, result: Err(err) },
        T::RemoveQueuedMessage(command_id, _) => E::RemoveQueuedMessage { command_id, result: Err(err) },
        T::EmergencyStop(command_id, input) => E::EmergencyStop { command_id, input, result: Err(err) },
        T::EditQueuedMessage(command_id, attempt_id, _) => E::EditQueuedMessage { command_id, attempt_id, result: Err(err) },
        T::ReadFile { read_id, .. } => E::FileContent { read_id, result: FileContentReply(Err(err)) },
        T::ReadFileDiff(req) => E::FileDiff { read_id: req.read_id, result: FileDiffReply(Err(err)) },
        T::ReadHistoryPage { request_id, thread_id, token } => E::HistoryPage { environment_id: expected, request_id, thread_id, token, result: HistoryPageResult(Err(err)) },
    }, |_| {});
}

pub(crate) fn dispatch_targeted_command(
    shell: &mut LocalConnectionShell,
    expected_identity: Option<String>,
    command: TargetedShellCommand,
    calls: &mut ShellCalls,
    events: &Sender<ShellEvent>,
) {
    dispatch_calls!(shell, expected_identity, calls, events, command, {
        CreateProject => start_project_call(project),
        AnswerApproval => start_answer_call(answer),
        SendMessage => start_send_call(send),
        VisitThread => start_visit_call(visit),
        CreateThread => start_create_thread_call(create),
        StopThread => start_stop_call(stop),
        RenameThread => start_rename_call(rename),
        DeleteThread => start_delete_call(delete),
        EmergencyStop => start_emergency_call(emergency),
    }, |other| dispatch_misc_or_read(shell, expected_identity, other, calls, events));
}

fn dispatch_misc_or_read(
    shell: &mut LocalConnectionShell,
    expected_identity: Option<String>,
    command: TargetedShellCommand,
    calls: &mut ShellCalls,
    events: &Sender<ShellEvent>,
) {
    dispatch_misc!(shell, expected_identity, calls, events, command, {
        UpdateLocalAgentSettings => start_local_agent_settings_update(settings),
        CheckRequest => start_check_request(check),
        SetThreadPermissionMode => start_mode_call(mode),
        RemoveQueuedMessage => start_remove_queued_message_call(remove_queue),
    }, |other| dispatch_read_or_binding(shell, expected_identity, other, calls, events));
}

fn dispatch_read_or_binding(
    shell: &mut LocalConnectionShell,
    expected_identity: Option<String>,
    command: TargetedShellCommand,
    calls: &mut ShellCalls,
    events: &Sender<ShellEvent>,
) {
    use TargetedShellCommand as T;
    match command {
        T::SetThread(id) => shell.set_thread(id),
        T::LookupThread {
            thread_id,
            first_message_id,
        } => shell.lookup_thread(thread_id, first_message_id),
        T::ResetServerSettings(command_id) => start_server_settings_reset_call(
            &mut calls.reset_settings,
            shell,
            expected_identity,
            events,
            command_id,
        ),
        T::EditQueuedMessage(command_id, attempt_id, input) => start_edit_queued_message_call(
            &mut calls.edit_queue,
            shell,
            expected_identity,
            events,
            command_id,
            attempt_id,
            input,
        ),
        T::KeyboardBinding(cmd) => run_binding_shell_command(
            cmd,
            &mut calls.binding_save,
            &mut calls.binding_reset,
            shell,
            expected_identity,
            events,
        ),
        other => dispatch_file_or_binding(shell, expected_identity, other, calls, events),
    }
}

fn dispatch_file_or_binding(
    shell: &mut LocalConnectionShell,
    expected_identity: Option<String>,
    command: TargetedShellCommand,
    calls: &mut ShellCalls,
    events: &Sender<ShellEvent>,
) {
    use TargetedShellCommand as T;
    match command {
        T::ReadFile {
            read_id,
            folder,
            file_path,
        } => start_file_call(
            shell,
            expected_identity,
            FileReadRequest {
                read_id,
                folder,
                file_path,
            },
            &mut calls.file,
            &mut calls.pending_file_reads,
            events,
        ),
        T::ReadFileDiff(req) => start_file_diff_call(
            shell,
            expected_identity,
            req,
            &mut calls.diff,
            &mut calls.pending_file_diff_reads,
            events,
        ),
        T::ReadHistoryPage {
            request_id,
            thread_id,
            token,
        } => start_history_page_call(
            shell,
            expected_identity,
            HistoryReadRequest {
                request_id,
                thread_id,
                token,
            },
            &mut calls.history,
            &mut calls.pending_history_reads,
            events,
        ),
        _ => {}
    }
}
