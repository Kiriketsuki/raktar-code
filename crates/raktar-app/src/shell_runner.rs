//! Background worker that keeps the blocking shell calls off the frame path.

use std::collections::BTreeSet;
use std::fmt;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use raktar_client::{
    AnswerApprovalRequestInput, AnswerApprovalRequestReply, CheckRequestInput, CheckRequestReply,
    ClientError, ConnectionClient, CreateProjectInput, CreateThreadInput, CreateThreadReply,
    EmergencyStopInput, EmergencyStopReply, FileContentResult, LocalAgentSettingsReply,
    LocalAgentSettingsUpdate, SendMessageInput, SendMessageReply, StopThreadInput, StopThreadReply,
    VisitThreadInput, VisitThreadReply,
};

use crate::add_step_model::ProjectCreateOutcome;
use crate::command_runner::CommandRunner;
use crate::environment_data::EnvironmentViewData;
use crate::launcher::MigrationReport;
use crate::local_connection::LocalConnectionView;
use crate::promoting_draft_recovery::PromotingAnswer;
use crate::route_view::{CatalogData, ThreadData};
use crate::shell_connection::{LocalConnectionShell, ShellConnectionError, StreamNotice};
use crate::supervision::SupervisionEffect;

pub const SHELL_POLL_INTERVAL: Duration = Duration::from_millis(50);
const WORKER_THREAD_NAME: &str = "shell-worker";
const CLIENT_UNAVAILABLE_MESSAGE: &str = "the connection client is not running";

pub type LocalAgentSettingsOutcome = Result<LocalAgentSettingsReply, ClientError>;
pub type CheckRequestOutcome = Result<CheckRequestReply, ClientError>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellSnapshot {
    pub view: LocalConnectionView,
    pub server_ready: bool,
    pub readiness_seen: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ShellEvent {
    Migration(MigrationReport),
    ProcessEnded,
    Effects(Vec<SupervisionEffect>),
    Snapshot(ShellSnapshot),
    Catalog(CatalogData),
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
    CheckRequest {
        command_id: String,
        result: CheckRequestOutcome,
    },
    StopThread {
        command_id: String,
        result: Result<StopThreadReply, ClientError>,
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
    RetryStarted,
}

/// Reply of one File content read without file text or path in Debug output.
#[derive(Clone, PartialEq, Eq)]
pub struct FileContentReply(pub Result<FileContentResult, ClientError>);

impl fmt::Debug for FileContentReply {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("FileContentReply(<redacted>)")
    }
}

enum ShellCommand {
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
    CheckRequest {
        command_id: String,
        input: CheckRequestInput,
    },
    StopThread {
        command_id: String,
        input: StopThreadInput,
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
}

/// Error from the shell worker thread handle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellWorkerError {
    ThreadFailed,
    ShutdownFailed,
    Closed,
}

impl ShellWorkerError {
    pub const fn tag(self) -> &'static str {
        match self {
            Self::ThreadFailed => "shell-thread-failed",
            Self::ShutdownFailed => "shell-shutdown-failed",
            Self::Closed => "shell-worker-closed",
        }
    }

    pub const fn message(self) -> &'static str {
        match self {
            Self::ThreadFailed => "could not start the shell worker thread",
            Self::ShutdownFailed => "the shell worker thread stopped unexpectedly",
            Self::Closed => "the shell worker is not running",
        }
    }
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

    pub fn request_check(
        &self,
        command_id: String,
        input: CheckRequestInput,
    ) -> Result<(), ShellWorkerError> {
        self.send_command(ShellCommand::CheckRequest { command_id, input })
    }

    pub fn start_stop_thread(
        &self,
        command_id: String,
        input: StopThreadInput,
    ) -> Result<(), ShellWorkerError> {
        self.send_command(ShellCommand::StopThread { command_id, input })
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

    fn send_command(&self, command: ShellCommand) -> Result<(), ShellWorkerError> {
        self.commands
            .send(command)
            .map_err(|_| ShellWorkerError::Closed)
    }

    /// Stop the local server and the client thread, and wait for the worker.
    pub fn shutdown(mut self) -> Result<(), ShellWorkerError> {
        self.quit_sent = true;
        // A closed receiver only means the worker already ended.
        let _ = self.commands.send(ShellCommand::Quit);
        match self.join.take() {
            Some(join) => join.join().map_err(|_| ShellWorkerError::ShutdownFailed),
            None => Ok(()),
        }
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
    quit_shell(&mut shell, origin, &events);
}

fn quit_shell(shell: &mut LocalConnectionShell, origin: Instant, events: &Sender<ShellEvent>) {
    match shell.quit(origin.elapsed()) {
        Ok(effects) if !effects.is_empty() => emit(events, ShellEvent::Effects(effects)),
        Ok(_) => {}
        Err(error) => emit(events, ShellEvent::Error(error)),
    }
}

type ProjectCalls = CommandRunner<ProjectCreateOutcome>;
type AnswerCalls = CommandRunner<Result<AnswerApprovalRequestReply, ClientError>>;
type FileCalls = CommandRunner<(u64, Result<FileContentResult, ClientError>)>;
type SendCalls = CommandRunner<Result<SendMessageReply, ClientError>>;
type CreateCalls = CommandRunner<Result<CreateThreadReply, ClientError>>;
type VisitCalls = CommandRunner<Result<VisitThreadReply, ClientError>>;
type SettingsCalls = CommandRunner<LocalAgentSettingsOutcome>;
type CheckCalls = CommandRunner<CheckRequestOutcome>;
type StopCalls = CommandRunner<Result<StopThreadReply, ClientError>>;
type EmergencyCalls = CommandRunner<(EmergencyStopInput, Result<EmergencyStopReply, ClientError>)>;

struct ShellCalls {
    project: ProjectCalls,
    answer: AnswerCalls,
    send: SendCalls,
    create: CreateCalls,
    visit: VisitCalls,
    settings: SettingsCalls,
    check: CheckCalls,
    stop: StopCalls,
    emergency: EmergencyCalls,
    file: FileCalls,
    pending_file_reads: BTreeSet<u64>,
}

impl ShellCalls {
    fn new() -> Self {
        Self {
            project: CommandRunner::new(),
            answer: CommandRunner::new(),
            send: CommandRunner::new(),
            create: CommandRunner::new(),
            visit: CommandRunner::new(),
            settings: CommandRunner::new(),
            check: CommandRunner::new(),
            stop: CommandRunner::new(),
            emergency: CommandRunner::new(),
            file: CommandRunner::new(),
            pending_file_reads: BTreeSet::new(),
        }
    }

    fn clear(&mut self) {
        self.project.clear();
        self.answer.clear();
        self.send.clear();
        self.create.clear();
        self.visit.clear();
        self.settings.clear();
        self.check.clear();
        self.stop.clear();
        self.emergency.clear();
        self.file.clear();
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
        ShellCommand::LookupThread {
            thread_id,
            first_message_id,
        } => shell.lookup_thread(thread_id, first_message_id),
        ShellCommand::UpdateLocalAgentSettings { command_id, input } => {
            start_local_agent_settings_update(
                &mut calls.settings,
                shell,
                events,
                command_id,
                input,
            );
        }
        ShellCommand::CheckRequest { command_id, input } => {
            start_check_request(&mut calls.check, shell, events, command_id, input);
        }
        ShellCommand::StopThread { command_id, input } => {
            start_stop_call(shell, command_id, input, &mut calls.stop, events);
        }
        ShellCommand::EmergencyStop { command_id, input } => {
            start_emergency_call(shell, command_id, input, &mut calls.emergency, events);
        }
        ShellCommand::ReadFile {
            read_id,
            folder,
            file_path,
        } => {
            start_file_call(
                shell,
                read_id,
                folder,
                file_path,
                &mut calls.file,
                &mut calls.pending_file_reads,
                events,
            );
        }
    }
    true
}

fn start_file_call(
    shell: &LocalConnectionShell,
    read_id: u64,
    folder: String,
    file_path: String,
    file_calls: &mut FileCalls,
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

fn start_project_call(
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

fn start_answer_call(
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

fn poll_calls(calls: &mut ShellCalls, events: &Sender<ShellEvent>) {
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
    for (command_id, result) in calls.settings.poll_ready() {
        emit(
            events,
            ShellEvent::LocalAgentSettingsUpdate { command_id, result },
        );
    }
    for (command_id, result) in calls.check.poll_ready() {
        emit(events, ShellEvent::CheckRequest { command_id, result });
    }
    for (command_id, result) in calls.stop.poll_ready() {
        emit(events, ShellEvent::StopThread { command_id, result });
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
}

async fn read_file_content(
    client: Arc<ConnectionClient>,
    folder: String,
    file_path: String,
) -> Result<FileContentResult, ClientError> {
    client.read_file_content(&folder, &file_path).await
}

fn fail_pending_file_reads(pending: &mut BTreeSet<u64>, events: &Sender<ShellEvent>) {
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
fn start_send_call(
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

fn start_create_thread_call(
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

fn start_visit_call(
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

fn start_stop_call(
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

fn start_emergency_call(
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

fn start_local_agent_settings_update(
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

fn start_check_request(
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
