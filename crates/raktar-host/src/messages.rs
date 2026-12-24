use std::fmt;

use serde::{Deserialize, Serialize};

use crate::error::{HostError, HostErrorTag};

const REDACTED: &str = "[redacted]";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ProcessId(pub u64);

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnvironmentVariable {
    pub name: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepositoryStateRequest {
    pub folder: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangedFile {
    pub path: String,
    pub added_lines: u64,
    pub removed_lines: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepositoryState {
    pub is_repository: bool,
    pub repository_root: Option<String>,
    pub branch_name: Option<String>,
    pub has_working_tree_changes: bool,
    pub changed_files: Vec<ChangedFile>,
    pub added_lines: u64,
    pub removed_lines: u64,
}

impl RepositoryState {
    pub fn not_a_repository() -> Self {
        Self {
            is_repository: false,
            repository_root: None,
            branch_name: None,
            has_working_tree_changes: false,
            changed_files: Vec::new(),
            added_lines: 0,
            removed_lines: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileDiffRequest {
    pub folder: String,
    pub file_path: String,
    #[serde(default)]
    pub previous_path: Option<String>,
    #[serde(default)]
    pub ignore_white_space: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FileChangeKind {
    Added,
    Deleted,
    Changed,
    Renamed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileChange {
    pub path: String,
    pub previous_path: Option<String>,
    pub change_kind: FileChangeKind,
    pub added_lines: u64,
    pub removed_lines: u64,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileDiff {
    pub file_change: Option<FileChange>,
    pub patch: String,
    pub is_truncated: bool,
}

impl FileDiff {
    pub fn no_change() -> Self {
        Self {
            file_change: None,
            patch: String::new(),
            is_truncated: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileContentRequest {
    pub path: String,
    pub max_bytes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FileIdentity {
    pub device: u64,
    pub file_id: u64,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileContent {
    pub size_in_bytes: u64,
    pub identity: FileIdentity,
    pub bytes: Vec<u8>,
}

impl fmt::Debug for FileDiff {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("FileDiff")
            .field("file_change", &self.file_change)
            .field("patch_bytes", &self.patch.len())
            .field("is_truncated", &self.is_truncated)
            .finish()
    }
}

impl fmt::Debug for FileContent {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("FileContent")
            .field("size_in_bytes", &self.size_in_bytes)
            .field("identity", &self.identity)
            .field("byte_count", &self.bytes.len())
            .finish()
    }
}

impl fmt::Debug for EnvironmentVariable {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("EnvironmentVariable")
            .field("name", &self.name)
            .field("value", &REDACTED)
            .finish()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum OutputStream {
    StandardOutput,
    StandardError,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartProcess {
    pub program: String,
    pub arguments: Vec<String>,
    pub environment: Vec<EnvironmentVariable>,
    #[serde(default)]
    pub remove_environment: Vec<String>,
    pub working_folder: String,
}

impl fmt::Debug for StartProcess {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("StartProcess")
            .field("program", &self.program)
            .field("arguments", &self.arguments)
            .field("environment", &self.environment)
            .field("remove_environment", &self.remove_environment)
            .field("working_folder", &self.working_folder)
            .finish()
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "call", rename_all = "kebab-case")]
pub enum HostCall {
    StartProcess(StartProcess),
    WriteInput {
        process_id: ProcessId,
        bytes: Vec<u8>,
    },
    CloseInput {
        process_id: ProcessId,
    },
    StopProcess {
        process_id: ProcessId,
        grace_ms: u64,
    },
    WaitForExit {
        process_id: ProcessId,
    },
    ReadRepositoryState(RepositoryStateRequest),
    ReadFileDiff(FileDiffRequest),
    ReadFileContent(FileContentRequest),
}

impl fmt::Debug for HostCall {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::StartProcess(request) => formatter
                .debug_tuple("StartProcess")
                .field(request)
                .finish(),
            Self::WriteInput { process_id, .. } => formatter
                .debug_struct("WriteInput")
                .field("process_id", process_id)
                .field("bytes", &REDACTED)
                .finish(),
            Self::CloseInput { process_id } => formatter
                .debug_struct("CloseInput")
                .field("process_id", process_id)
                .finish(),
            Self::StopProcess {
                process_id,
                grace_ms,
            } => formatter
                .debug_struct("StopProcess")
                .field("process_id", process_id)
                .field("grace_ms", grace_ms)
                .finish(),
            Self::WaitForExit { process_id } => formatter
                .debug_struct("WaitForExit")
                .field("process_id", process_id)
                .finish(),
            Self::ReadRepositoryState(request) => formatter
                .debug_tuple("ReadRepositoryState")
                .field(request)
                .finish(),
            Self::ReadFileDiff(request) => formatter
                .debug_tuple("ReadFileDiff")
                .field(request)
                .finish(),
            Self::ReadFileContent(request) => formatter
                .debug_tuple("ReadFileContent")
                .field(request)
                .finish(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "reply", rename_all = "kebab-case")]
pub enum HostReply {
    ProcessStarted { process_id: ProcessId },
    InputWritten,
    InputClosed,
    ProcessStopped,
    ProcessExited { exit_code: Option<i32> },
    RepositoryState { state: RepositoryState },
    FileDiff { diff: FileDiff },
    FileContent { content: FileContent },
    Error { error: HostError },
}

impl HostReply {
    pub fn error(tag: HostErrorTag) -> Self {
        Self::Error {
            error: HostError::new(tag),
        }
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "kebab-case")]
pub enum HostEvent {
    Output {
        process_id: ProcessId,
        stream: OutputStream,
        bytes: Vec<u8>,
    },
    Exited {
        process_id: ProcessId,
        exit_code: Option<i32>,
    },
}

impl fmt::Debug for HostEvent {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Output {
                process_id,
                stream,
                bytes,
            } => formatter
                .debug_struct("Output")
                .field("process_id", process_id)
                .field("stream", stream)
                .field("byte_count", &bytes.len())
                .finish(),
            Self::Exited {
                process_id,
                exit_code,
            } => formatter
                .debug_struct("Exited")
                .field("process_id", process_id)
                .field("exit_code", exit_code)
                .finish(),
        }
    }
}
