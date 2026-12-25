//! Background worker that keeps the blocking shell calls off the frame path.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use raktar_client::{
    AnswerApprovalRequestInput, AnswerApprovalRequestReply, CheckRequestInput, CheckRequestReply,
    ClientError, CreateProjectInput, CreateThreadInput, CreateThreadReply, DeleteThreadInput,
    DeleteThreadReply, EditQueuedMessageInput, EditQueuedMessageReply, EmergencyStopInput,
    EmergencyStopReply, LocalAgentSettingsReply, LocalAgentSettingsUpdate,
    RemoveQueuedMessageInput, RemoveQueuedMessageReply, RenameThreadInput, RenameThreadReply,
    SendMessageInput, SendMessageReply, ServerSettingsResetReply, SetThreadPermissionModeInput,
    SetThreadPermissionModeReply, StopThreadInput, StopThreadReply, VisitThreadInput,
    VisitThreadReply,
};

use crate::add_step_model::ProjectCreateOutcome;
use crate::binding_shell_calls::{
    BindingCallOutcome, BindingShellCommand, run_binding_shell_command,
};
use crate::environment_data::EnvironmentViewData;
use crate::launcher::MigrationReport;
use crate::promoting_draft_recovery::PromotingAnswer;
use crate::route_view::{CatalogData, ThreadData};
use crate::shell_call_helpers::{
    FileDiffReadRequest, ShellCalls, fail_pending_file_diff_reads, fail_pending_file_reads,
    fail_pending_history_reads, poll_calls, start_answer_call, start_check_request,
    start_create_thread_call, start_delete_call, start_edit_queued_message_call,
    start_emergency_call, start_file_call, start_file_diff_call, start_history_page_call,
    start_local_agent_settings_update, start_mode_call, start_project_call,
    start_remove_queued_message_call, start_rename_call, start_send_call,
    start_server_settings_reset_call, start_stop_call, start_visit_call,
};
use crate::shell_connection::{LocalConnectionShell, ShellConnectionError, StreamNotice};
pub use crate::shell_types::{
    FileContentReply, FileDiffReply, HistoryPageResult, ShellSnapshot, ShellWorkerError,
};
use crate::supervision::SupervisionEffect;

pub const SHELL_POLL_INTERVAL: Duration = Duration::from_millis(50);
const WORKER_THREAD_NAME: &str = "shell-worker";

pub type LocalAgentSettingsOutcome = Result<LocalAgentSettingsReply, ClientError>;
pub type CheckRequestOutcome = Result<CheckRequestReply, ClientError>;

#[derive(Debug, Clone, PartialEq)]
pub enum ShellEvent {
    Migration(MigrationReport),
    ProcessEnded,
    Effects(Vec<SupervisionEffect>),
    Snapshot(ShellSnapshot),
    Catalog(CatalogData),
    ThreadsDeleted(Vec<String>),
    Thread(Option<ThreadData>),
    Environment(EnvironmentViewData),
    ProjectCreate {
        command_id: String,
        result: ProjectCreateOutcome,
    },
    Error(ShellConnectionError),
    ApprovalAnswer {
        command_id: String,
        result: Result<AnswerApprovalRequestReply, ClientError>,
    },
    SendMessage {
        command_id: String,
        result: Result<SendMessageReply, ClientError>,
    },
    CreateThread {
        command_id: String,
        result: Result<CreateThreadReply, ClientError>,
    },
    ThreadLookup {
        thread_id: String,
        answer: PromotingAnswer,
    },
    VisitThread {
        command_id: String,
        result: Result<VisitThreadReply, ClientError>,
    },
    LocalAgentSettingsUpdate {
        command_id: String,
        result: LocalAgentSettingsOutcome,
    },
    ServerSettingsReset {
        command_id: String,
        result: Result<ServerSettingsResetReply, ClientError>,
    },
    CheckRequest {
        command_id: String,
        result: CheckRequestOutcome,
    },
    KeyboardBindingSave {
        command_id: String,
        result: BindingCallOutcome,
    },
    KeyboardBindingReset {
        command_id: String,
        result: BindingCallOutcome,
    },
    StopThread {
        command_id: String,
        result: Result<StopThreadReply, ClientError>,
    },
    RenameThread {
        command_id: String,
        result: Result<RenameThreadReply, ClientError>,
    },
    DeleteThread {
        command_id: String,
        result: Result<DeleteThreadReply, ClientError>,
    },
    EmergencyStop {
        command_id: String,
        input: EmergencyStopInput,
        result: Result<EmergencyStopReply, ClientError>,
    },
    FileContent {
        read_id: u64,
        result: FileContentReply,
    },
    FileDiff {
        read_id: u64,
        result: FileDiffReply,
    },
    HistoryPage {
        request_id: u64,
        thread_id: String,
        token: String,
        result: HistoryPageResult,
    },
    SetThreadPermissionMode {
        command_id: String,
        result: Result<SetThreadPermissionModeReply, ClientError>,
    },
    EditQueuedMessage {
        command_id: String,
        attempt_id: u64,
        result: Result<EditQueuedMessageReply, ClientError>,
    },
    RemoveQueuedMessage {
        command_id: String,
        result: Result<RemoveQueuedMessageReply, ClientError>,
    },
    RetryStarted,
}

pub(crate) enum ShellCommand {
    Sync,
    Retry,
    SetThread(Option<String>),
    CreateProject {
        command_id: String,
        input: CreateProjectInput,
    },
    Quit,
    AnswerApproval {
        command_id: String,
        input: AnswerApprovalRequestInput,
    },
    SendMessage {
        command_id: String,
        input: SendMessageInput,
    },
    CreateThread {
        command_id: String,
        input: CreateThreadInput,
    },
    LookupThread {
        thread_id: String,
        first_message_id: Option<String>,
    },
    VisitThread {
        command_id: String,
        input: VisitThreadInput,
    },
    UpdateLocalAgentSettings {
        command_id: String,
        input: LocalAgentSettingsUpdate,
    },
    ResetServerSettings {
        command_id: String,
    },
    CheckRequest {
        command_id: String,
        input: CheckRequestInput,
    },
    KeyboardBinding(BindingShellCommand),
    StopThread {
        command_id: String,
        input: StopThreadInput,
    },
    RenameThread {
        command_id: String,
        input: RenameThreadInput,
    },
    DeleteThread {
        command_id: String,
        input: DeleteThreadInput,
    },
    EmergencyStop {
        command_id: String,
        input: EmergencyStopInput,
    },
    ReadFile {
        read_id: u64,
        folder: String,
        file_path: String,
    },
    ReadFileDiff {
        read_id: u64,
        folder: String,
        file_path: String,
        previous_path: Option<String>,
        ignore_white_space: bool,
    },
    ReadHistoryPage {
        request_id: u64,
        thread_id: String,
        token: String,
    },
    SetThreadPermissionMode {
        command_id: String,
        input: SetThreadPermissionModeInput,
    },
    EditQueuedMessage {
        command_id: String,
        attempt_id: u64,
        input: EditQueuedMessageInput,
    },
    RemoveQueuedMessage {
        command_id: String,
        input: RemoveQueuedMessageInput,
    },
}

/// Handle to the shell worker thread.
pub struct ShellHandle {
    commands: Sender<ShellCommand>,
    events: Receiver<ShellEvent>,
    join: Option<JoinHandle<()>>,
    quit_sent: bool,
}

impl ShellHandle {
    pub fn spawn(shell: LocalConnectionShell, origin: Instant) -> Result<Self, ShellWorkerError> {
        let (command_sender, command_receiver) = mpsc::channel();
        let (event_sender, event_receiver) = mpsc::channel();
        let join = thread::Builder::new()
            .name(WORKER_THREAD_NAME.to_string())
            .spawn(move || run_worker(shell, origin, event_sender, command_receiver))
            .map_err(|_| ShellWorkerError::ThreadFailed)?;
        Ok(Self {
            commands: command_sender,
            events: event_receiver,
            join: Some(join),
            quit_sent: false,
        })
    }

    /// Drain the events received since the previous poll.
    pub fn drain_events(&self) -> Vec<ShellEvent> {
        let mut events = Vec::new();
        while let Ok(event) = self.events.try_recv() {
            events.push(event);
        }
        events
    }

    /// Ask the connection to retry now. Spec 14 B7.
    pub fn request_retry(&self) -> Result<(), ShellWorkerError> {
        self.send_command(ShellCommand::Retry)
    }

    /// Ask the worker to send its current snapshot, for example after a window reopens.
    pub fn request_snapshot(&self) -> Result<(), ShellWorkerError> {
        self.send_command(ShellCommand::Sync)
    }

    /// Ask the worker to open one thread subscription or close the open one.
    pub fn set_thread(&self, thread_id: Option<String>) -> Result<(), ShellWorkerError> {
        self.send_command(ShellCommand::SetThread(thread_id))
    }

    pub fn start_project_create(
        &self,
        command_id: String,
        input: CreateProjectInput,
    ) -> Result<(), ShellWorkerError> {
        self.send_command(ShellCommand::CreateProject { command_id, input })
    }

    pub fn start_approval_answer(
        &self,
        command_id: String,
        input: AnswerApprovalRequestInput,
    ) -> Result<(), ShellWorkerError> {
        self.send_command(ShellCommand::AnswerApproval { command_id, input })
    }

    pub fn start_send_message(
        &self,
        command_id: String,
        input: SendMessageInput,
    ) -> Result<(), ShellWorkerError> {
        self.send_command(ShellCommand::SendMessage { command_id, input })
    }

    pub fn start_create_thread(
        &self,
        command_id: String,
        input: CreateThreadInput,
    ) -> Result<(), ShellWorkerError> {
        self.send_command(ShellCommand::CreateThread { command_id, input })
    }

    pub fn lookup_thread(
        &self,
        thread_id: String,
        first_message_id: Option<String>,
    ) -> Result<(), ShellWorkerError> {
        self.send_command(ShellCommand::LookupThread {
            thread_id,
            first_message_id,
        })
    }

    pub fn start_thread_visit(
        &self,
        command_id: String,
        input: VisitThreadInput,
    ) -> Result<(), ShellWorkerError> {
        self.send_command(ShellCommand::VisitThread { command_id, input })
    }

    pub fn start_local_agent_settings_update(
        &self,
        command_id: String,
        input: LocalAgentSettingsUpdate,
    ) -> Result<(), ShellWorkerError> {
        self.send_command(ShellCommand::UpdateLocalAgentSettings { command_id, input })
    }

    pub fn start_server_settings_reset(&self, command_id: String) -> Result<(), ShellWorkerError> {
        self.send_command(ShellCommand::ResetServerSettings { command_id })
    }

    pub fn request_check(
        &self,
        command_id: String,
        input: CheckRequestInput,
    ) -> Result<(), ShellWorkerError> {
        self.send_command(ShellCommand::CheckRequest { command_id, input })
    }

    pub fn start_set_thread_permission_mode(
        &self,
        command_id: String,
        input: SetThreadPermissionModeInput,
    ) -> Result<(), ShellWorkerError> {
        self.send_command(ShellCommand::SetThreadPermissionMode { command_id, input })
    }

    pub fn start_edit_queued_message(
        &self,
        command_id: String,
        attempt_id: u64,
        input: EditQueuedMessageInput,
    ) -> Result<(), ShellWorkerError> {
        self.send_command(ShellCommand::EditQueuedMessage {
            command_id,
            attempt_id,
            input,
        })
    }

    pub fn start_remove_queued_message(
        &self,
        command_id: String,
        input: RemoveQueuedMessageInput,
    ) -> Result<(), ShellWorkerError> {
        self.send_command(ShellCommand::RemoveQueuedMessage { command_id, input })
    }

    pub fn start_stop_thread(
        &self,
        command_id: String,
        input: StopThreadInput,
    ) -> Result<(), ShellWorkerError> {
        self.send_command(ShellCommand::StopThread { command_id, input })
    }

    pub fn start_rename_thread(
        &self,
        command_id: String,
        input: RenameThreadInput,
    ) -> Result<(), ShellWorkerError> {
        self.send_command(ShellCommand::RenameThread { command_id, input })
    }

    pub fn start_delete_thread(
        &self,
        command_id: String,
        input: DeleteThreadInput,
    ) -> Result<(), ShellWorkerError> {
        self.send_command(ShellCommand::DeleteThread { command_id, input })
    }

    pub fn start_emergency_stop(
        &self,
        command_id: String,
        input: EmergencyStopInput,
    ) -> Result<(), ShellWorkerError> {
        self.send_command(ShellCommand::EmergencyStop { command_id, input })
    }

    /// Start one File content read without blocking the worker loop.
    pub fn start_file_content_read(
        &self,
        read_id: u64,
        folder: String,
        file_path: String,
    ) -> Result<(), ShellWorkerError> {
        self.send_command(ShellCommand::ReadFile {
            read_id,
            folder,
            file_path,
        })
    }

    /// Start one File diff read without blocking the worker loop.
    pub fn start_file_diff_read(
        &self,
        read_id: u64,
        folder: String,
        file_path: String,
        previous_path: Option<String>,
        ignore_white_space: bool,
    ) -> Result<(), ShellWorkerError> {
        self.send_command(ShellCommand::ReadFileDiff {
            read_id,
            folder,
            file_path,
            previous_path,
            ignore_white_space,
        })
    }

    /// Start one thread history page read without blocking the worker loop.
    pub fn start_history_page_read(
        &self,
        request_id: u64,
        thread_id: String,
        token: String,
    ) -> Result<(), ShellWorkerError> {
        self.send_command(ShellCommand::ReadHistoryPage {
            request_id,
            thread_id,
            token,
        })
    }

    pub(crate) fn send_command(&self, command: ShellCommand) -> Result<(), ShellWorkerError> {
        self.commands
            .send(command)
            .map_err(|_| ShellWorkerError::Closed)
    }

    /// Stop the local server and the client thread, and wait for the worker.
    pub fn shutdown(self) -> Result<(), ShellWorkerError> {
        self.shutdown_and_drain().map(|_| ())
    }

    /// Stop the worker and return any events emitted during shutdown.
    pub fn shutdown_and_drain(mut self) -> Result<Vec<ShellEvent>, ShellWorkerError> {
        self.quit_sent = true;
        // A closed receiver only means the worker already ended.
        let _ = self.commands.send(ShellCommand::Quit);
        if let Some(join) = self.join.take() {
            join.join().map_err(|_| ShellWorkerError::ShutdownFailed)?;
        }
        Ok(self.drain_events())
    }
}

impl Drop for ShellHandle {
    fn drop(&mut self) {
        if !self.quit_sent {
            // A closed receiver only means the worker already stopped its cleanup.
            let _ = self.commands.send(ShellCommand::Quit);
        }
        // A drop never blocks. App exit calls shutdown, which joins the worker.
    }
}

fn run_worker(
    mut shell: LocalConnectionShell,
    origin: Instant,
    events: Sender<ShellEvent>,
    commands: Receiver<ShellCommand>,
) {
    let mut last_snapshot = snapshot(&shell);
    emit(&events, ShellEvent::Snapshot(last_snapshot.clone()));
    let mut calls = ShellCalls::new();
    loop {
        match commands.recv_timeout(SHELL_POLL_INTERVAL) {
            Ok(command) => {
                let keep = handle_shell_command(&mut shell, command, &mut calls, &events);
                if !keep {
                    break;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        poll_calls(&mut calls, &events);
        match shell.step(origin.elapsed()) {
            Ok(effects) => {
                let process_ended = shell.take_process_ended();
                emit_step_outcome(
                    &mut shell,
                    &mut last_snapshot,
                    effects,
                    process_ended,
                    &events,
                );
            }
            Err(error) => {
                emit(&events, ShellEvent::Error(error));
                break;
            }
        }
    }
    calls.clear();
    fail_pending_file_reads(&mut calls.pending_file_reads, &events);
    fail_pending_file_diff_reads(&mut calls.pending_file_diff_reads, &events);
    fail_pending_history_reads(&mut calls.pending_history_reads, &events);
    quit_shell(&mut shell, origin, &events);
}

fn quit_shell(shell: &mut LocalConnectionShell, origin: Instant, events: &Sender<ShellEvent>) {
    match shell.quit(origin.elapsed()) {
        Ok(effects) if !effects.is_empty() => emit(events, ShellEvent::Effects(effects)),
        Ok(_) => {}
        Err(error) => emit(events, ShellEvent::Error(error)),
    }
}

fn handle_shell_command(
    shell: &mut LocalConnectionShell,
    command: ShellCommand,
    calls: &mut ShellCalls,
    events: &Sender<ShellEvent>,
) -> bool {
    match command {
        ShellCommand::Quit => return false,
        ShellCommand::Sync => {
            shell.resend_notices();
            emit(events, ShellEvent::Snapshot(snapshot(shell)));
        }
        ShellCommand::Retry => {
            if let Err(error) = shell.retry() {
                emit(events, ShellEvent::Error(error));
            }
            emit_stream_notices(shell, events);
            emit(events, ShellEvent::RetryStarted);
        }
        ShellCommand::SetThread(thread_id) => shell.set_thread(thread_id),
        ShellCommand::LookupThread {
            thread_id,
            first_message_id,
        } => shell.lookup_thread(thread_id, first_message_id),
        command => handle_call_command(shell, command, calls, events),
    }
    true
}

fn handle_call_command(
    shell: &mut LocalConnectionShell,
    command: ShellCommand,
    calls: &mut ShellCalls,
    events: &Sender<ShellEvent>,
) {
    match command {
        ShellCommand::CreateProject { command_id, input } => {
            start_project_call(shell, command_id, input, &mut calls.project, events);
        }
        ShellCommand::AnswerApproval { command_id, input } => {
            start_answer_call(shell, command_id, input, &mut calls.answer, events);
        }
        ShellCommand::SendMessage { command_id, input } => {
            start_send_call(shell, command_id, input, &mut calls.send, events);
        }
        ShellCommand::VisitThread { command_id, input } => {
            start_visit_call(shell, command_id, input, &mut calls.visit, events);
        }
        ShellCommand::CreateThread { command_id, input } => {
            start_create_thread_call(shell, command_id, input, &mut calls.create, events);
        }
        ShellCommand::StopThread { command_id, input } => {
            start_stop_call(shell, command_id, input, &mut calls.stop, events);
        }
        ShellCommand::RenameThread { command_id, input } => {
            start_rename_call(shell, command_id, input, &mut calls.rename, events);
        }
        ShellCommand::DeleteThread { command_id, input } => {
            start_delete_call(shell, command_id, input, &mut calls.delete, events);
        }
        ShellCommand::EmergencyStop { command_id, input } => {
            start_emergency_call(shell, command_id, input, &mut calls.emergency, events);
        }
        command => handle_misc_command(shell, command, calls, events),
    }
}

fn handle_misc_command(
    shell: &mut LocalConnectionShell,
    command: ShellCommand,
    calls: &mut ShellCalls,
    events: &Sender<ShellEvent>,
) {
    match command {
        ShellCommand::UpdateLocalAgentSettings { command_id, input } => {
            start_local_agent_settings_update(
                &mut calls.settings,
                shell,
                events,
                command_id,
                input,
            );
        }
        ShellCommand::ResetServerSettings { command_id } => {
            start_server_settings_reset_call(&mut calls.reset_settings, shell, events, command_id);
        }
        ShellCommand::CheckRequest { command_id, input } => {
            start_check_request(&mut calls.check, shell, events, command_id, input);
        }
        ShellCommand::SetThreadPermissionMode { command_id, input } => {
            start_mode_call(&mut calls.mode, shell, events, command_id, input);
        }
        command => handle_queue_command(shell, command, calls, events),
    }
}

fn handle_queue_command(
    shell: &mut LocalConnectionShell,
    command: ShellCommand,
    calls: &mut ShellCalls,
    events: &Sender<ShellEvent>,
) {
    match command {
        ShellCommand::EditQueuedMessage {
            command_id,
            attempt_id,
            input,
        } => {
            start_edit_queued_message_call(
                &mut calls.edit_queue,
                shell,
                events,
                command_id,
                attempt_id,
                input,
            );
        }
        ShellCommand::RemoveQueuedMessage { command_id, input } => {
            start_remove_queued_message_call(
                &mut calls.remove_queue,
                shell,
                events,
                command_id,
                input,
            );
        }
        command => handle_file_command(shell, command, calls, events),
    }
}

fn handle_file_command(
    shell: &mut LocalConnectionShell,
    command: ShellCommand,
    calls: &mut ShellCalls,
    events: &Sender<ShellEvent>,
) {
    match command {
        ShellCommand::ReadFile {
            read_id,
            folder,
            file_path,
        } => start_file_call(
            shell,
            read_id,
            folder,
            file_path,
            &mut calls.file,
            &mut calls.pending_file_reads,
            events,
        ),
        ShellCommand::ReadFileDiff {
            read_id,
            folder,
            file_path,
            previous_path,
            ignore_white_space,
        } => {
            let request = FileDiffReadRequest {
                read_id,
                folder,
                file_path,
                previous_path,
                ignore_white_space,
            };
            start_file_diff_call(
                shell,
                request,
                &mut calls.diff,
                &mut calls.pending_file_diff_reads,
                events,
            );
        }
        command => handle_history_command(shell, command, calls, events),
    }
}

fn handle_history_command(
    shell: &mut LocalConnectionShell,
    command: ShellCommand,
    calls: &mut ShellCalls,
    events: &Sender<ShellEvent>,
) {
    match command {
        ShellCommand::ReadHistoryPage {
            request_id,
            thread_id,
            token,
        } => start_history_page_call(
            shell,
            request_id,
            thread_id,
            token,
            &mut calls.history,
            &mut calls.pending_history_reads,
            events,
        ),
        ShellCommand::KeyboardBinding(cmd) => run_binding_shell_command(
            cmd,
            &mut calls.binding_save,
            &mut calls.binding_reset,
            shell,
            events,
        ),
        _ => {}
    }
}

fn emit_step_outcome(
    shell: &mut LocalConnectionShell,
    last_snapshot: &mut ShellSnapshot,
    effects: Vec<SupervisionEffect>,
    process_ended: bool,
    events: &Sender<ShellEvent>,
) {
    for report in shell.take_migration_reports() {
        emit(events, ShellEvent::Migration(report));
    }
    if process_ended {
        emit(events, ShellEvent::ProcessEnded);
    }
    if !effects.is_empty() {
        emit(events, ShellEvent::Effects(effects));
    }
    emit_stream_notices(shell, events);
    let next = snapshot(shell);
    if next != *last_snapshot {
        emit(events, ShellEvent::Snapshot(next.clone()));
        *last_snapshot = next;
    }
}

fn emit_stream_notices(shell: &mut LocalConnectionShell, events: &Sender<ShellEvent>) {
    for notice in shell.take_stream_notices() {
        match notice {
            StreamNotice::Catalog(data) => emit(events, ShellEvent::Catalog(data)),
            StreamNotice::ThreadsDeleted(ids) => emit(events, ShellEvent::ThreadsDeleted(ids)),
            StreamNotice::Thread(data) => emit(events, ShellEvent::Thread(data)),
            StreamNotice::Environment(data) => emit(events, ShellEvent::Environment(data)),
            StreamNotice::ThreadLookup { thread_id, answer } => {
                emit(events, ShellEvent::ThreadLookup { thread_id, answer })
            }
        }
    }
}

fn snapshot(shell: &LocalConnectionShell) -> ShellSnapshot {
    ShellSnapshot {
        view: shell.view().clone(),
        server_ready: shell.launcher().readiness_report().is_some(),
        readiness_seen: shell.readiness_seen(),
    }
}

fn emit(events: &Sender<ShellEvent>, event: ShellEvent) {
    // A closed receiver only means the app dropped its handle.
    let _ = events.send(event);
}
