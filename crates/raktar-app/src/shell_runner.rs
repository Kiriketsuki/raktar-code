//! Background worker that keeps the blocking shell calls off the frame path.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use raktar_client::{
    CheckRequestInput, CheckRequestReply, ClientError, CreateProjectInput, LocalAgentSettingsReply,
    LocalAgentSettingsUpdate,
};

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

pub type LocalAgentSettingsOutcome = Result<LocalAgentSettingsReply, ClientError>;
pub type CheckRequestOutcome = Result<CheckRequestReply, ClientError>;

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
    LocalAgentSettingsUpdate {
        command_id: String,
        result: LocalAgentSettingsOutcome,
    },
    CheckRequest {
        command_id: String,
        result: CheckRequestOutcome,
    },
    Error(ShellConnectionError),
}

enum ShellCommand {
    Sync,
    Retry,
    SetThread(Option<String>),
    CreateProject {
        command_id: String,
        input: CreateProjectInput,
    },
    UpdateLocalAgentSettings {
        command_id: String,
        input: LocalAgentSettingsUpdate,
    },
    CheckRequest {
        command_id: String,
        input: CheckRequestInput,
    },
    Quit,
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
    let mut project_calls: CommandRunner<ProjectCreateOutcome> = CommandRunner::new();
    let mut save_calls: CommandRunner<LocalAgentSettingsOutcome> = CommandRunner::new();
    let mut check_calls: CommandRunner<CheckRequestOutcome> = CommandRunner::new();
    let mut keep_stepping = true;
    while keep_stepping {
        match commands.recv_timeout(SHELL_POLL_INTERVAL) {
            Ok(ShellCommand::Quit) => {
                project_calls.clear();
                save_calls.clear();
                check_calls.clear();
                break;
            }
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
            Ok(ShellCommand::CreateProject { command_id, input }) => {
                if let Some(client) = shell.client() {
                    let call_id = command_id.clone();
                    project_calls.start(command_id, async move {
                        match client.create_project(&call_id, input).await {
                            Ok(reply) => Ok(reply.project.project_id),
                            Err(error) => Err(error),
                        }
                    });
                } else {
                    emit(
                        &events,
                        ShellEvent::ProjectCreate {
                            command_id,
                            result: Err(ClientError::runtime(CLIENT_UNAVAILABLE_MESSAGE)),
                        },
                    );
                }
            }
            Ok(ShellCommand::UpdateLocalAgentSettings { command_id, input }) => {
                start_local_agent_settings_update(
                    &mut save_calls,
                    &shell,
                    &events,
                    command_id,
                    input,
                );
            }
            Ok(ShellCommand::CheckRequest { command_id, input }) => {
                start_check_request(&mut check_calls, &shell, &events, command_id, input);
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        for (command_id, result) in project_calls.poll_ready() {
            emit(&events, ShellEvent::ProjectCreate { command_id, result });
        }
        for (command_id, result) in save_calls.poll_ready() {
            emit(
                &events,
                ShellEvent::LocalAgentSettingsUpdate { command_id, result },
            );
        }
        for (command_id, result) in check_calls.poll_ready() {
            emit(&events, ShellEvent::CheckRequest { command_id, result });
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
    project_calls.clear();
    save_calls.clear();
    check_calls.clear();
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
