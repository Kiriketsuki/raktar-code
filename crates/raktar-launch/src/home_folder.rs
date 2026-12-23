//! Home folder lookup for the local server start.

use std::ffi::OsString;
use std::path::PathBuf;

#[cfg(windows)]
const WINDOWS_HOME_VAR: &str = "USERPROFILE";
#[cfg(windows)]
const WINDOWS_DRIVE_VAR: &str = "HOMEDRIVE";
#[cfg(windows)]
const WINDOWS_PATH_VAR: &str = "HOMEPATH";
#[cfg(not(windows))]
const UNIX_HOME_VAR: &str = "HOME";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HomeFolderError {
    Unavailable,
    NotFolder,
}

impl HomeFolderError {
    pub fn tag(self) -> &'static str {
        match self {
            Self::Unavailable => "home-folder-unavailable",
            Self::NotFolder => "home-folder-not-a-folder",
        }
    }

    pub fn message(self) -> &'static str {
        match self {
            Self::Unavailable => "the home folder of the person is unavailable",
            Self::NotFolder => "the home folder of the person is not a folder",
        }
    }
}

/// Find the home folder from an environment lookup.
#[cfg(windows)]
pub fn home_folder_from_env<F>(env: F) -> Result<PathBuf, HomeFolderError>
where
    F: Fn(&str) -> Option<OsString>,
{
    if let Some(home) = non_empty(env(WINDOWS_HOME_VAR)) {
        return Ok(PathBuf::from(home));
    }
    match (
        non_empty(env(WINDOWS_DRIVE_VAR)),
        non_empty(env(WINDOWS_PATH_VAR)),
    ) {
        (Some(drive), Some(path)) => {
            let mut home = drive;
            home.push(path);
            Ok(PathBuf::from(home))
        }
        _ => Err(HomeFolderError::Unavailable),
    }
}

/// Find the home folder from an environment lookup.
#[cfg(not(windows))]
pub fn home_folder_from_env<F>(env: F) -> Result<PathBuf, HomeFolderError>
where
    F: Fn(&str) -> Option<OsString>,
{
    non_empty(env(UNIX_HOME_VAR))
        .map(PathBuf::from)
        .ok_or(HomeFolderError::Unavailable)
}

fn non_empty(value: Option<OsString>) -> Option<OsString> {
    value.filter(|item| !item.is_empty())
}

/// Find the home folder of the person from the process environment.
pub fn home_folder() -> Result<PathBuf, HomeFolderError> {
    home_folder_from_env(|name| std::env::var_os(name))
}
