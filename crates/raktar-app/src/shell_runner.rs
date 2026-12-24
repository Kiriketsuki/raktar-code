//! Background worker that keeps the blocking shell calls off the frame path.

use std::collections::BTreeSet;
use std::fmt;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use raktar_client::{
    AnswerApprovalRequestInput, AnswerApprovalRequestReply, ClientError, ConnectionClient,
    CreateProjectInput, FileContentResult, SendMessageInput, SendMessageReply,
};
use raktar_wire::FILE_CONTENT_READ;

use crate::add_step_model::ProjectCreateOutcome;
use crate::command_runner::CommandRunner;
use crate::environment_data::EnvironmentViewData;
use crate::launcher::MigrationReport;
use crate::local_connection::LocalConnectionView;
use crate::route_view::{CatalogData, ThreadData};
use crate::shell_connection::{LocalConnectionShell, ShellConnectionError, StreamNotice};
use crate::supervision::SupervisionEffect;

pub const SHELL_POLL_INTERVAL: Duration = Duration::from_millis(50);
const WORKER_THREAD_NAME: &str = "shell-worker";
const CLIENT_UNAVAILABLE_MESSAGE: &str = "the connection client is not running";
const FILE_CONTENT_BAD_REPLY_MESSAGE: &str = "the file content reply is not valid";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellSnapshot {
    pub view: LocalConnectionView,
    pub server_ready: bool,
    pub readiness_seen: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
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
    FileContent {
        read_id: u64,
        result: FileContentReply,
    },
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
    let mut project_calls: ProjectCalls = CommandRunner::new();
    let mut answer_calls: AnswerCalls = CommandRunner::new();
    let mut file_calls: FileCalls = CommandRunner::new();
    let mut pending_file_reads = BTreeSet::new();
    let mut send_calls: SendCalls = CommandRunner::new();
    loop {
        match commands.recv_timeout(SHELL_POLL_INTERVAL) {
            Ok(command) => {
                let keep = handle_shell_command(
                    &mut shell,
                    command,
                    &mut project_calls,
                    &mut answer_calls,
                    &mut file_calls,
                    &mut pending_file_reads,
                    &mut send_calls,
                    &events,
                );
                if !keep {
                    break;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        poll_calls(
            &mut project_calls,
            &mut answer_calls,
            &mut file_calls,
            &mut pending_file_reads,
            &mut send_calls,
            &events,
        );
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
    project_calls.clear();
    answer_calls.clear();
    file_calls.clear();
    fail_pending_file_reads(&mut pending_file_reads, &events);
    send_calls.clear();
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

fn handle_shell_command(
    shell: &mut LocalConnectionShell,
    command: ShellCommand,
    project_calls: &mut ProjectCalls,
    answer_calls: &mut AnswerCalls,
    file_calls: &mut FileCalls,
    pending_file_reads: &mut BTreeSet<u64>,
    send_calls: &mut SendCalls,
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
        }
        ShellCommand::SetThread(thread_id) => shell.set_thread(thread_id),
        ShellCommand::CreateProject { command_id, input } => {
            start_project_call(shell, command_id, input, project_calls, events);
        }
        ShellCommand::AnswerApproval { command_id, input } => {
            start_answer_call(shell, command_id, input, answer_calls, events);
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
                file_calls,
                pending_file_reads,
                events,
            );
        }
        ShellCommand::SendMessage { command_id, input } => {
            start_send_call(shell, command_id, input, send_calls, events);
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
    file_calls.start(call_id.clone(), async move {
        let result = read_file_content(client, &call_id, folder, file_path).await;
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

fn poll_calls(
    project_calls: &mut ProjectCalls,
    answer_calls: &mut AnswerCalls,
    file_calls: &mut FileCalls,
    pending_file_reads: &mut BTreeSet<u64>,
    send_calls: &mut SendCalls,
    events: &Sender<ShellEvent>,
) {
    for (command_id, result) in project_calls.poll_ready() {
        emit(events, ShellEvent::ProjectCreate { command_id, result });
    }
    for (command_id, result) in answer_calls.poll_ready() {
        emit(events, ShellEvent::ApprovalAnswer { command_id, result });
    }
    for (_command_id, (read_id, result)) in file_calls.poll_ready() {
        pending_file_reads.remove(&read_id);
        emit(
            events,
            ShellEvent::FileContent {
                read_id,
                result: FileContentReply(result),
            },
        );
    }
    for (command_id, result) in send_calls.poll_ready() {
        emit(events, ShellEvent::SendMessage { command_id, result });
    }
}

async fn read_file_content(
    client: Arc<ConnectionClient>,
    call_id: &str,
    folder: String,
    file_path: String,
) -> Result<FileContentResult, ClientError> {
    let payload = serde_json::json!({
        "folder": folder,
        "file_path": file_path,
    });
    let reply = client.command(call_id, FILE_CONTENT_READ, payload).await?;
    serde_json::from_value(reply).map_err(|_| ClientError::protocol(FILE_CONTENT_BAD_REPLY_MESSAGE))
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
    for notice in shell.take_stream_notices() {
        match notice {
            StreamNotice::Catalog(data) => emit(events, ShellEvent::Catalog(data)),
            StreamNotice::Thread(data) => emit(events, ShellEvent::Thread(data)),
            StreamNotice::Environment(data) => emit(events, ShellEvent::Environment(data)),
        }
    }
    let next = snapshot(shell);
    if next != *last_snapshot {
        emit(events, ShellEvent::Snapshot(next.clone()));
        *last_snapshot = next;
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
