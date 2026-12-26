//! Background worker that keeps the blocking shell calls off the frame path.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use raktar_client::ConnectionState;
#[cfg(any(test, feature = "test-support"))]
use raktar_client::{
    AnswerApprovalRequestInput, CheckRequestInput, CreateProjectInput, CreateThreadInput,
    DeleteThreadInput, EditQueuedMessageInput, EmergencyStopInput, LocalAgentSettingsUpdate,
    RemoveQueuedMessageInput, RenameThreadInput, SendMessageInput, SetThreadPermissionModeInput,
    StopThreadInput, VisitThreadInput,
};
use raktar_client::{
    AnswerApprovalRequestReply, CheckRequestReply, ClientError, CreateThreadReply,
    DeleteThreadReply, EditQueuedMessageReply, EmergencyStopInput as EventEmergencyStopInput,
    EmergencyStopReply, LocalAgentSettingsReply, RemoveQueuedMessageReply, RenameThreadReply,
    SendMessageReply, ServerSettingsResetReply, SetThreadPermissionModeReply, StopThreadReply,
    VisitThreadReply,
};

use crate::add_step_model::ProjectCreateOutcome;
use crate::binding_shell_calls::BindingCallOutcome;
use crate::environment_data::EnvironmentViewData;
use crate::launcher::MigrationReport;
use crate::promoting_draft_recovery::PromotingAnswer;
use crate::route_view::{CatalogData, ThreadData};
#[cfg(any(test, feature = "test-support"))]
use crate::shell_call_helpers::FileDiffReadRequest;
use crate::shell_call_helpers::{
    ShellCalls, fail_pending_file_diff_reads, fail_pending_file_reads, fail_pending_history_reads,
    poll_calls,
};
use crate::shell_connection::{LocalConnectionShell, ShellConnectionError};
pub use crate::shell_targeted::TargetedShellHandle;
use crate::shell_targeted::{
    ExpectedIdentity, TargetedShellCommand, dispatch_targeted_command, reject_targeted_command,
};
pub use crate::shell_types::{
    FileContentReply, FileDiffReply, HistoryPageResult, ShellSnapshot, ShellWorkerError,
};
use crate::shell_types::{emit, emit_snapshot_and_notices, emit_step_outcome, snapshot};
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
    Catalog {
        environment_id: Option<String>,
        data: CatalogData,
    },
    ThreadsDeleted {
        environment_id: Option<String>,
        thread_ids: Vec<String>,
    },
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
        environment_id: Option<String>,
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
        input: EventEmergencyStopInput,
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
        environment_id: Option<String>,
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
    Quit,
    Targeted {
        expected_identity: ExpectedIdentity,
        action: Box<TargetedShellCommand>,
    },
}

type LiveConnectionState = Arc<Mutex<(ConnectionState, Option<String>)>>;

/// Handle to the shell worker thread.
pub struct ShellHandle {
    commands: Sender<ShellCommand>,
    events: Receiver<ShellEvent>,
    #[cfg_attr(not(any(test, feature = "test-support")), allow(dead_code))]
    live_state: LiveConnectionState,
    join: Option<JoinHandle<()>>,
    quit_sent: bool,
}

impl ShellHandle {
    pub fn spawn(shell: LocalConnectionShell, origin: Instant) -> Result<Self, ShellWorkerError> {
        let (command_sender, command_receiver) = mpsc::channel();
        let (event_sender, event_receiver) = mpsc::channel();
        let live_state = Arc::new(Mutex::new((
            shell.view().state,
            shell.view().identity.clone(),
        )));
        let worker_live = Arc::clone(&live_state);
        let join = thread::Builder::new()
            .name(WORKER_THREAD_NAME.to_string())
            .spawn(move || run_worker(shell, origin, event_sender, command_receiver, worker_live))
            .map_err(|_| ShellWorkerError::ThreadFailed)?;
        Ok(Self {
            commands: command_sender,
            events: event_receiver,
            live_state,
            join: Some(join),
            quit_sent: false,
        })
    }

    /// Return the latest worker connection state and identity without draining events.
    #[cfg(any(test, feature = "test-support"))]
    pub fn live_connection(&self) -> (ConnectionState, Option<String>) {
        self.live_state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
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

    /// Return a handle that checks one expected environment identity before sending.
    pub fn for_identity(&self, expected_identity: Option<String>) -> TargetedShellHandle<'_> {
        TargetedShellHandle::new(self, expected_identity)
    }

    #[cfg(any(test, feature = "test-support"))]
    fn send_any(&self, action: TargetedShellCommand) -> Result<(), ShellWorkerError> {
        self.send_command(ShellCommand::Targeted {
            expected_identity: ExpectedIdentity::Any,
            action: Box::new(action),
        })
    }

    /// Ask the worker to open one thread subscription or close the open one.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_thread(&self, thread_id: Option<String>) -> Result<(), ShellWorkerError> {
        self.send_any(TargetedShellCommand::SetThread(thread_id))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn start_project_create(
        &self,
        command_id: String,
        input: CreateProjectInput,
    ) -> Result<(), ShellWorkerError> {
        self.send_any(TargetedShellCommand::CreateProject(command_id, input))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn start_approval_answer(
        &self,
        command_id: String,
        input: AnswerApprovalRequestInput,
    ) -> Result<(), ShellWorkerError> {
        self.send_any(TargetedShellCommand::AnswerApproval(command_id, input))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn start_send_message(
        &self,
        command_id: String,
        input: SendMessageInput,
    ) -> Result<(), ShellWorkerError> {
        self.send_any(TargetedShellCommand::SendMessage(command_id, input))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn start_create_thread(
        &self,
        command_id: String,
        input: CreateThreadInput,
    ) -> Result<(), ShellWorkerError> {
        self.send_any(TargetedShellCommand::CreateThread(command_id, input))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn lookup_thread(
        &self,
        thread_id: String,
        first_message_id: Option<String>,
    ) -> Result<(), ShellWorkerError> {
        self.send_any(TargetedShellCommand::LookupThread {
            thread_id,
            first_message_id,
        })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn start_thread_visit(
        &self,
        command_id: String,
        input: VisitThreadInput,
    ) -> Result<(), ShellWorkerError> {
        self.send_any(TargetedShellCommand::VisitThread(command_id, input))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn start_local_agent_settings_update(
        &self,
        command_id: String,
        input: LocalAgentSettingsUpdate,
    ) -> Result<(), ShellWorkerError> {
        self.send_any(TargetedShellCommand::UpdateLocalAgentSettings(
            command_id, input,
        ))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn start_server_settings_reset(&self, command_id: String) -> Result<(), ShellWorkerError> {
        self.send_any(TargetedShellCommand::ResetServerSettings(command_id))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn request_check(
        &self,
        command_id: String,
        input: CheckRequestInput,
    ) -> Result<(), ShellWorkerError> {
        self.send_any(TargetedShellCommand::CheckRequest(command_id, input))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn start_set_thread_permission_mode(
        &self,
        command_id: String,
        input: SetThreadPermissionModeInput,
    ) -> Result<(), ShellWorkerError> {
        self.send_any(TargetedShellCommand::SetThreadPermissionMode(
            command_id, input,
        ))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn start_edit_queued_message(
        &self,
        command_id: String,
        attempt_id: u64,
        input: EditQueuedMessageInput,
    ) -> Result<(), ShellWorkerError> {
        self.send_any(TargetedShellCommand::EditQueuedMessage(
            command_id, attempt_id, input,
        ))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn start_remove_queued_message(
        &self,
        command_id: String,
        input: RemoveQueuedMessageInput,
    ) -> Result<(), ShellWorkerError> {
        self.send_any(TargetedShellCommand::RemoveQueuedMessage(command_id, input))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn start_stop_thread(
        &self,
        command_id: String,
        input: StopThreadInput,
    ) -> Result<(), ShellWorkerError> {
        self.send_any(TargetedShellCommand::StopThread(command_id, input))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn start_rename_thread(
        &self,
        command_id: String,
        input: RenameThreadInput,
    ) -> Result<(), ShellWorkerError> {
        self.send_any(TargetedShellCommand::RenameThread(command_id, input))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn start_delete_thread(
        &self,
        command_id: String,
        input: DeleteThreadInput,
    ) -> Result<(), ShellWorkerError> {
        self.send_any(TargetedShellCommand::DeleteThread(command_id, input))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn start_emergency_stop(
        &self,
        command_id: String,
        input: EmergencyStopInput,
    ) -> Result<(), ShellWorkerError> {
        self.send_any(TargetedShellCommand::EmergencyStop(command_id, input))
    }

    /// Start one File content read without blocking the worker loop.
    #[cfg(any(test, feature = "test-support"))]
    pub fn start_file_content_read(
        &self,
        read_id: u64,
        folder: String,
        file_path: String,
    ) -> Result<(), ShellWorkerError> {
        self.send_any(TargetedShellCommand::ReadFile {
            read_id,
            folder,
            file_path,
        })
    }

    /// Start one File diff read without blocking the worker loop.
    #[cfg(any(test, feature = "test-support"))]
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
        self.send_any(TargetedShellCommand::ReadFileDiff(req))
    }

    /// Start one thread history page read without blocking the worker loop.
    #[cfg(any(test, feature = "test-support"))]
    pub fn start_history_page_read(
        &self,
        request_id: u64,
        thread_id: String,
        token: String,
    ) -> Result<(), ShellWorkerError> {
        self.send_any(TargetedShellCommand::ReadHistoryPage {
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

fn update_live_state(live_state: &LiveConnectionState, last_snapshot: &ShellSnapshot) {
    let mut guard = live_state.lock().unwrap_or_else(PoisonError::into_inner);
    *guard = (
        last_snapshot.view.state,
        last_snapshot.view.identity.clone(),
    );
}

fn run_worker(
    mut shell: LocalConnectionShell,
    origin: Instant,
    events: Sender<ShellEvent>,
    commands: Receiver<ShellCommand>,
    live_state: LiveConnectionState,
) {
    let mut last_snapshot = snapshot(&shell);
    update_live_state(&live_state, &last_snapshot);
    emit(&events, ShellEvent::Snapshot(last_snapshot.clone()));
    let mut calls = ShellCalls::new();
    loop {
        match commands.recv_timeout(SHELL_POLL_INTERVAL) {
            Ok(command) => {
                let keep = handle_shell_command(
                    &mut shell,
                    origin,
                    command,
                    &mut last_snapshot,
                    &mut calls,
                    &events,
                );
                update_live_state(&live_state, &last_snapshot);
                if !keep {
                    break;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        let alive = step_shell(&mut shell, origin, &mut last_snapshot, &mut calls, &events);
        update_live_state(&live_state, &last_snapshot);
        if !alive {
            break;
        }
        poll_calls(&mut calls, &events);
    }
    finish_worker(&mut shell, &mut calls, origin, &events);
}

fn step_shell(
    shell: &mut LocalConnectionShell,
    origin: Instant,
    last_snapshot: &mut ShellSnapshot,
    calls: &mut ShellCalls,
    events: &Sender<ShellEvent>,
) -> bool {
    match shell.step(origin.elapsed()) {
        Ok(effects) => {
            if shell.take_identity_changed() {
                calls.clear_for_identity_change();
            }
            let process_ended = shell.take_process_ended();
            emit_step_outcome(shell, last_snapshot, effects, process_ended, events);
            true
        }
        Err(error) => {
            emit(events, ShellEvent::Error(error));
            false
        }
    }
}

fn finish_worker(
    shell: &mut LocalConnectionShell,
    calls: &mut ShellCalls,
    origin: Instant,
    events: &Sender<ShellEvent>,
) {
    calls.clear();
    fail_pending_file_reads(&mut calls.pending_file_reads, events);
    fail_pending_file_diff_reads(&mut calls.pending_file_diff_reads, events);
    fail_pending_history_reads(&mut calls.pending_history_reads, events);
    quit_shell(shell, origin, events);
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
    origin: Instant,
    command: ShellCommand,
    last_snapshot: &mut ShellSnapshot,
    calls: &mut ShellCalls,
    events: &Sender<ShellEvent>,
) -> bool {
    match command {
        ShellCommand::Quit => return false,
        ShellCommand::Sync => {
            shell.resend_notices();
            emit_snapshot_and_notices(shell, last_snapshot, true, events);
        }
        ShellCommand::Retry => {
            if let Err(error) = shell.retry() {
                emit(events, ShellEvent::Error(error));
            }
            if shell.take_identity_changed() {
                calls.clear_for_identity_change();
            }
            emit_snapshot_and_notices(shell, last_snapshot, false, events);
            emit(events, ShellEvent::RetryStarted);
        }
        ShellCommand::Targeted {
            expected_identity,
            action,
        } => {
            return handle_targeted_command(
                shell,
                origin,
                expected_identity,
                *action,
                last_snapshot,
                calls,
                events,
            );
        }
    }
    true
}

fn handle_targeted_command(
    shell: &mut LocalConnectionShell,
    origin: Instant,
    expected_identity: ExpectedIdentity,
    action: TargetedShellCommand,
    last_snapshot: &mut ShellSnapshot,
    calls: &mut ShellCalls,
    events: &Sender<ShellEvent>,
) -> bool {
    if !step_shell(shell, origin, last_snapshot, calls, events) {
        return false;
    }
    let client_identity = match expected_identity {
        #[cfg(any(test, feature = "test-support"))]
        ExpectedIdentity::Any => None,
        ExpectedIdentity::Exact(expected) => {
            if !matches!(action, TargetedShellCommand::SetThread(None))
                && !shell.identity_matches(expected.as_deref())
            {
                reject_targeted_command(expected, action, events);
                return true;
            }
            expected
        }
    };
    dispatch_targeted_command(shell, client_identity, action, calls, events);
    true
}

#[cfg(test)]
#[path = "shell_runner_tests.rs"]
mod tests;
