use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::Path;

use uuid::Uuid;

use crate::state_home;

const MAX_IDENTITY_LENGTH: usize = 128;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdentityError {
    Missing,
    Unreadable,
    CreateFailed,
}

impl IdentityError {
    pub fn tag(&self) -> &'static str {
        match self {
            Self::Missing => "identity-missing",
            Self::Unreadable => "identity-unreadable",
            Self::CreateFailed => "identity-create-failed",
        }
    }

    pub fn message(&self) -> &'static str {
        match self {
            Self::Missing => "environment identity is missing",
            Self::Unreadable => "environment identity is unreadable",
            Self::CreateFailed => "could not create the environment identity",
        }
    }
}

pub fn read_environment_identity(state_home: &Path) -> Result<String, IdentityError> {
    let path = state_home::identity_path(state_home);
    match fs::read_to_string(&path) {
        Ok(text) => parse_identity(&text),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Err(IdentityError::Missing),
        Err(_) => Err(IdentityError::Unreadable),
    }
}

pub fn load_or_create_environment_identity(state_home: &Path) -> Result<String, IdentityError> {
    match read_environment_identity(state_home) {
        Ok(identity) => Ok(identity),
        Err(IdentityError::Missing) => create_identity(state_home),
        Err(error) => Err(error),
    }
}

fn create_identity(state_home: &Path) -> Result<String, IdentityError> {
    let identity = Uuid::new_v4().to_string();
    let temp_path = state_home.join(format!(
        ".{}.{}.tmp",
        state_home::IDENTITY_FILE_NAME,
        Uuid::new_v4()
    ));
    if write_temp_identity(&temp_path, &identity).is_err() {
        cleanup_temp(&temp_path)?;
        return Err(IdentityError::CreateFailed);
    }
    let link_result = fs::hard_link(&temp_path, state_home::identity_path(state_home));
    cleanup_temp(&temp_path)?;
    match link_result {
        Ok(()) => Ok(identity),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            read_environment_identity(state_home)
        }
        Err(_) => Err(IdentityError::CreateFailed),
    }
}

fn cleanup_temp(path: &Path) -> Result<(), IdentityError> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err(IdentityError::CreateFailed),
    }
}

fn write_temp_identity(path: &Path, identity: &str) -> io::Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    file.write_all(identity.as_bytes())?;
    file.write_all(b"\n")?;
    file.sync_all()
}

fn parse_identity(text: &str) -> Result<String, IdentityError> {
    let identity = text.trim();
    let valid = !identity.is_empty()
        && identity.len() <= MAX_IDENTITY_LENGTH
        && !identity
            .chars()
            .any(|ch| ch.is_control() || ch.is_whitespace());
    if valid {
        Ok(identity.to_string())
    } else {
        Err(IdentityError::Unreadable)
    }
}
