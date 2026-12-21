use std::fs::{File, OpenOptions, TryLockError};
use std::io;
use std::path::{Path, PathBuf};

use crate::state_home;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LockFileStatus {
    Held,
    Missing,
    Changed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LockError {
    Owned,
    CreateStateHome,
    Open,
    Lock,
}

impl LockError {
    pub fn tag(&self) -> &'static str {
        match self {
            Self::Owned => "owned-state-home",
            Self::CreateStateHome => "state-home-create-failed",
            Self::Open => "state-home-lock-open-failed",
            Self::Lock => "state-home-lock-failed",
        }
    }

    pub fn message(&self) -> &'static str {
        match self {
            Self::Owned => "state home is owned by another server",
            Self::CreateStateHome => "could not create the state home",
            Self::Open => "could not open the state home lock file",
            Self::Lock => "could not lock the state home",
        }
    }
}

pub struct StateHomeLock {
    _file: File,
    path: PathBuf,
}

impl StateHomeLock {
    pub fn check_lock_file(&self) -> LockFileStatus {
        let current = match OpenOptions::new().read(true).write(true).open(&self.path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return LockFileStatus::Missing;
            }
            Err(_) => return LockFileStatus::Changed,
        };
        match current.try_lock() {
            Ok(()) => LockFileStatus::Changed,
            Err(TryLockError::WouldBlock) => LockFileStatus::Held,
            Err(TryLockError::Error(_)) => LockFileStatus::Changed,
        }
    }
}

pub fn acquire_state_home_lock(state_home: &Path) -> Result<StateHomeLock, LockError> {
    state_home::ensure_state_home(state_home).map_err(|_| LockError::CreateStateHome)?;
    let path = state_home::lock_file_path(state_home);
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .map_err(|_| LockError::Open)?;
    match file.try_lock() {
        Ok(()) => Ok(StateHomeLock { _file: file, path }),
        Err(TryLockError::WouldBlock) => Err(LockError::Owned),
        Err(TryLockError::Error(_)) => Err(LockError::Lock),
    }
}
