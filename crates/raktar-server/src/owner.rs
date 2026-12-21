use std::fs;
use std::io;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::state_home;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnerRuntimeRecord {
    pub process_id: u32,
    pub port: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server_version: Option<String>,
    pub start_time: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service_manager: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OwnerRecordError {
    Clock,
    ReadFailed,
    WriteFailed,
    RemoveFailed,
}

impl OwnerRecordError {
    pub fn tag(&self) -> &'static str {
        match self {
            Self::Clock => "clock-error",
            Self::ReadFailed => "owner-record-read-failed",
            Self::WriteFailed => "owner-record-write-failed",
            Self::RemoveFailed => "owner-record-remove-failed",
        }
    }

    pub fn message(&self) -> &'static str {
        match self {
            Self::Clock => "system time is before the unix epoch",
            Self::ReadFailed => "could not read the owner runtime record",
            Self::WriteFailed => "could not write the owner runtime record",
            Self::RemoveFailed => "could not remove the owner runtime record",
        }
    }
}

impl OwnerRuntimeRecord {
    pub fn current(process_id: u32, port: u16) -> Result<Self, OwnerRecordError> {
        let start_time = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_secs())
            .map_err(|_| OwnerRecordError::Clock)?;
        Ok(Self {
            process_id,
            port,
            server_version: Some(env!("CARGO_PKG_VERSION").to_string()),
            start_time,
            service_manager: None,
        })
    }
}

pub fn read_owner_runtime_record(
    state_home: &Path,
) -> Result<Option<OwnerRuntimeRecord>, OwnerRecordError> {
    let path = state_home::owner_runtime_path(state_home);
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(OwnerRecordError::ReadFailed),
    };
    serde_json::from_str(&text)
        .map(Some)
        .map_err(|_| OwnerRecordError::ReadFailed)
}

pub fn write_owner_runtime_record(
    state_home: &Path,
    record: &OwnerRuntimeRecord,
) -> Result<(), OwnerRecordError> {
    let bytes = serde_json::to_vec(record).map_err(|_| OwnerRecordError::WriteFailed)?;
    fs::write(state_home::owner_runtime_path(state_home), bytes)
        .map_err(|_| OwnerRecordError::WriteFailed)
}

pub fn remove_owner_runtime_record(state_home: &Path) -> Result<(), OwnerRecordError> {
    match fs::remove_file(state_home::owner_runtime_path(state_home)) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err(OwnerRecordError::RemoveFailed),
    }
}
