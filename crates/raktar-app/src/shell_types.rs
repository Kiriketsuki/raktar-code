//! Small public types of the shell worker.

use std::fmt;

use raktar_client::{ClientError, FileContentResult, FileDiffResult, HistoryPageReply};

use crate::local_connection::LocalConnectionView;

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
