use serde::{Deserialize, Serialize};

use crate::error::{HostError, HostErrorTag};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ProcessId(pub u64);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnvironmentVariable {
    pub name: String,
    pub value: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum OutputStream {
    StandardOutput,
    StandardError,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartProcess {
    pub program: String,
    pub arguments: Vec<String>,
    pub environment: Vec<EnvironmentVariable>,
    pub working_folder: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
    },
    WaitForExit {
        process_id: ProcessId,
    },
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
