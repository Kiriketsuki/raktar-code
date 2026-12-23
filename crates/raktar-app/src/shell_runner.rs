//! Background worker that keeps the blocking shell calls off the frame path.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use raktar_client::{ClientError, CreateProjectInput};

use crate::add_step_model::{ProjectCreateCall, ProjectCreateRequest, ProjectCreateResult};
use crate::environment_data::EnvironmentViewData;
use crate::launcher::MigrationReport;
use crate::local_connection::LocalConnectionView;
use crate::route_view::{CatalogData, ThreadData};
use crate::shell_connection::{LocalConnectionShell, ShellConnectionError, StreamNotice};
use crate::supervision::SupervisionEffect;

pub const SHELL_POLL_INTERVAL: Duration = Duration::from_millis(50);
const WORKER_THREAD_NAME: &str = "shell-worker";
const PROJECT_CREATE_CLOSED_MESSAGE: &str = "the shell worker is not running";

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
    Error(ShellConnectionError),
}

enum ShellCommand {
    Sync,
    Retry,
    SetThread(Option<String>),
    CreateProject {
        command_id: String,
        input: CreateProjectInput,
        reply: Sender<ProjectCreateResult>,
    },
    Quit,
}

#[derive(Clone)]
pub(crate) struct ShellProjectCreate {
    commands: Arc<Mutex<Sender<ShellCommand>>>,
}

impl ProjectCreateCall for ShellProjectCreate {
    fn create_project(&self, request: ProjectCreateRequest) -> ProjectCreateResult {
        let input = CreateProjectInput {
            project_id: request.project_id,
            title: request.title,
            workspace_root: request.folder,
            create_folder: request.create_missing,
        };
        let (reply_sender, reply_receiver) = mpsc::channel();
        let sent = match self.commands.lock() {
            Ok(commands) => commands
                .send(ShellCommand::CreateProject {
                    command_id: request.command_id,
                    input,
                    reply: reply_sender,
                })
                .is_ok(),
            Err(_) => false,
        };
        if !sent {
            return project_create_failed(PROJECT_CREATE_CLOSED_MESSAGE);
        }
        reply_receiver
            .recv()
            .unwrap_or_else(|_| project_create_failed(PROJECT_CREATE_CLOSED_MESSAGE))
    }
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

    pub(crate) fn project_create_handle(&self) -> ShellProjectCreate {
        ShellProjectCreate {
            commands: Arc::new(Mutex::new(self.commands.clone())),
        }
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
    let mut keep_stepping = true;
    while keep_stepping {
        match commands.recv_timeout(SHELL_POLL_INTERVAL) {
            Ok(ShellCommand::Quit) => break,
            Ok(ShellCommand::Sync) => {
                shell.resend_notices();
                emit(&events, ShellEvent::Snapshot(snapshot(&shell)));
            }
            Ok(ShellCommand::Retry) => {
                if let Err(error) = shell.retry() {
                    emit(&events, ShellEvent::Error(error));
                }
            }
            Ok(ShellCommand::SetThread(thread_id)) => shell.set_thread(thread_id),
            Ok(ShellCommand::CreateProject {
                command_id,
                input,
                reply,
            }) => {
                let result = match shell.create_project(&command_id, input) {
                    Ok(created) => ProjectCreateResult::created(created.project.project_id),
                    Err(error) => project_create_result(&error),
                };
                // A closed receiver only means the add step no longer waits.
                let _ = reply.send(result);
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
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
                keep_stepping = false;
            }
        }
    }
    match shell.quit(origin.elapsed()) {
        Ok(effects) if !effects.is_empty() => emit(&events, ShellEvent::Effects(effects)),
        Ok(_) => {}
        Err(error) => emit(&events, ShellEvent::Error(error)),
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

fn project_create_failed(message: &str) -> ProjectCreateResult {
    ProjectCreateResult::refused("transport", None, message.to_string())
}

fn project_create_result(error: &ClientError) -> ProjectCreateResult {
    if let Some(refusal) = error.refusal() {
        ProjectCreateResult {
            tag: refusal.tag.as_str().to_string(),
            reason: refusal.reason.map(|reason| reason.as_str().to_string()),
            scope: refusal
                .required_scope
                .map(|scope| scope.as_str().to_string()),
            message: error.message().to_string(),
            project_id: None,
        }
    } else {
        ProjectCreateResult {
            tag: error.tag().to_string(),
            reason: None,
            scope: None,
            message: error.message().to_string(),
            project_id: None,
        }
    }
}
