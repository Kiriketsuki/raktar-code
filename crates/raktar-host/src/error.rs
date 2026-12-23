use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HostErrorTag {
    InvalidProgram,
    InvalidArgument,
    InvalidEnvironment,
    InvalidWorkingFolder,
    HostUnavailable,
    ProcessNotFound,
    ProcessStartFailed,
    ProcessInputClosed,
    ProcessInputQueueFull,
    ProcessInputWriteFailed,
    ProcessStopFailed,
    ProcessWaitFailed,
    ProcessWaitTimeout,
    ExecutableEmpty,
    ExecutableNotFound,
    ExecutableNotRunnable,
    BatchFileUnsupported,
    ExecutableCheckFailed,
    IndexLocked,
    GitError,
    NotAFile,
    FileReadFailed,
}

impl HostErrorTag {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidProgram => "invalid-program",
            Self::InvalidArgument => "invalid-argument",
            Self::InvalidEnvironment => "invalid-environment",
            Self::InvalidWorkingFolder => "invalid-working-folder",
            Self::HostUnavailable => "host-unavailable",
            Self::ProcessNotFound => "process-not-found",
            Self::ProcessStartFailed => "process-start-failed",
            Self::ProcessInputClosed => "process-input-closed",
            Self::ProcessInputQueueFull => "process-input-queue-full",
            Self::ProcessInputWriteFailed => "process-input-write-failed",
            Self::ProcessStopFailed => "process-stop-failed",
            Self::ProcessWaitFailed => "process-wait-failed",
            Self::ProcessWaitTimeout => "process-wait-timeout",
            Self::ExecutableEmpty => "executable-empty",
            Self::ExecutableNotFound => "executable-not-found",
            Self::ExecutableNotRunnable => "executable-not-runnable",
            Self::BatchFileUnsupported => "batch-file-unsupported",
            Self::ExecutableCheckFailed => "executable-check-failed",
            Self::IndexLocked => "index-locked",
            Self::GitError => "git-error",
            Self::NotAFile => "not-a-file",
            Self::FileReadFailed => "file-read-failed",
        }
    }

    pub const fn message(self) -> &'static str {
        match self {
            Self::InvalidProgram => "program is not valid",
            Self::InvalidArgument => "argument is not valid",
            Self::InvalidEnvironment => "environment variable is not valid",
            Self::InvalidWorkingFolder => "working folder is not valid",
            Self::HostUnavailable => "host task is unavailable",
            Self::ProcessNotFound => "process was not found",
            Self::ProcessStartFailed => "process could not start",
            Self::ProcessInputClosed => "process input is closed",
            Self::ProcessInputQueueFull => "process input queue is full",
            Self::ProcessInputWriteFailed => "process input write failed",
            Self::ProcessStopFailed => "process could not stop",
            Self::ProcessWaitFailed => "process exit could not be read",
            Self::ProcessWaitTimeout => "process exit timed out",
            Self::ExecutableEmpty => "executable value is empty",
            Self::ExecutableNotFound => "executable is not available on the PATH",
            Self::ExecutableNotRunnable => "executable file is not runnable",
            Self::BatchFileUnsupported => {
                "batch file is not supported. Use the underlying executable"
            }
            Self::ExecutableCheckFailed => "executable file check failed",
            Self::IndexLocked => "git index is locked",
            Self::GitError => "git query failed",
            Self::NotAFile => "the path is not a regular file",
            Self::FileReadFailed => "the file could not be read",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostError {
    pub tag: HostErrorTag,
    pub message: String,
}

impl HostError {
    pub fn new(tag: HostErrorTag) -> Self {
        Self {
            tag,
            message: tag.message().to_string(),
        }
    }

    pub const fn tag(&self) -> HostErrorTag {
        self.tag
    }

    pub fn message(&self) -> &str {
        &self.message
    }
}
