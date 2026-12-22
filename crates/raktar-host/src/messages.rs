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
    pub working_folder: String,
}

impl fmt::Debug for StartProcess {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("StartProcess")
            .field("program", &self.program)
            .field("arguments", &self.arguments)
            .field("environment", &self.environment)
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
