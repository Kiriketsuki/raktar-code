//! Small public types of the shell worker.

use std::fmt;
use std::sync::mpsc::Sender;

use raktar_client::{ClientError, FileContentResult, FileDiffResult, HistoryPageReply};

use crate::local_connection::LocalConnectionView;
use crate::shell_connection::{LocalConnectionShell, StreamNotice};
use crate::shell_runner::ShellEvent;
use crate::supervision::SupervisionEffect;

/// Plain connection facts of one shell poll.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellSnapshot {
    pub view: LocalConnectionView,
    pub server_ready: bool,
    pub readiness_seen: bool,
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

/// Reply of one File content read without file text or path in Debug output.
#[derive(Clone, PartialEq, Eq)]
pub struct FileContentReply(pub Result<FileContentResult, ClientError>);

impl fmt::Debug for FileContentReply {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("FileContentReply(<redacted>)")
    }
}

/// Reply of one File diff read without file text or path in Debug output.
#[derive(Clone, PartialEq, Eq)]
pub struct FileDiffReply(pub Result<FileDiffResult, ClientError>);

impl fmt::Debug for FileDiffReply {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("FileDiffReply(<redacted>)")
    }
}

/// Reply of one thread history page read without item text in Debug output.
#[derive(Clone, PartialEq)]
pub struct HistoryPageResult(pub Result<HistoryPageReply, ClientError>);

impl fmt::Debug for HistoryPageResult {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("HistoryPageResult(<redacted>)")
    }
}

pub(crate) fn emit_step_outcome(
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
    emit_snapshot_and_notices(shell, last_snapshot, false, events);
}

/// Emit the connection snapshot before any stream notices in one shared order.
pub(crate) fn emit_snapshot_and_notices(
    shell: &mut LocalConnectionShell,
    last_snapshot: &mut ShellSnapshot,
    force_snapshot: bool,
    events: &Sender<ShellEvent>,
) {
    let next = snapshot(shell);
    if force_snapshot || next != *last_snapshot {
        emit(events, ShellEvent::Snapshot(next.clone()));
        *last_snapshot = next;
    }
    emit_stream_notices(shell, events);
}

pub(crate) fn emit_stream_notices(shell: &mut LocalConnectionShell, events: &Sender<ShellEvent>) {
    for notice in shell.take_stream_notices() {
        match notice {
            StreamNotice::Catalog {
                environment_id,
                data,
            } => emit(
                events,
                ShellEvent::Catalog {
                    environment_id,
                    data,
                },
            ),
            StreamNotice::ThreadsDeleted {
                environment_id,
                thread_ids,
            } => emit(
                events,
                ShellEvent::ThreadsDeleted {
                    environment_id,
                    thread_ids,
                },
            ),
            StreamNotice::Thread(data) => emit(events, ShellEvent::Thread(data)),
            StreamNotice::Environment(data) => emit(events, ShellEvent::Environment(data)),
            StreamNotice::ThreadLookup {
                environment_id,
                thread_id,
                answer,
            } => emit(
                events,
                ShellEvent::ThreadLookup {
                    environment_id,
                    thread_id,
                    answer,
                },
            ),
        }
    }
}

pub(crate) fn snapshot(shell: &LocalConnectionShell) -> ShellSnapshot {
    ShellSnapshot {
        view: shell.view().clone(),
        server_ready: shell.launcher().readiness_report().is_some(),
        readiness_seen: shell.readiness_seen(),
    }
}

pub(crate) fn emit(events: &Sender<ShellEvent>, event: ShellEvent) {
    // A closed receiver only means the app dropped its handle.
    let _ = events.send(event);
}
