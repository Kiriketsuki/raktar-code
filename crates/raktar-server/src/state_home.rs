use std::fs::DirBuilder;
use std::io;
use std::path::{Path, PathBuf};

pub const IDENTITY_FILE_NAME: &str = "environment-identity";
pub const LOCK_FILE_NAME: &str = "state-home.lock";
pub const OWNER_RUNTIME_FILE_NAME: &str = "owner-runtime.json";
pub const STATE_DB_FILE_NAME: &str = "state.db";
pub const DEFAULT_STATE_HOME_FOLDER: &str = "raktar-code";
const JOURNAL_WAL_SUFFIX: &str = "-wal";
const JOURNAL_SHM_SUFFIX: &str = "-shm";

pub fn identity_path(state_home: &Path) -> PathBuf {
    state_home.join(IDENTITY_FILE_NAME)
}

pub fn lock_file_path(state_home: &Path) -> PathBuf {
    state_home.join(LOCK_FILE_NAME)
}

pub fn owner_runtime_path(state_home: &Path) -> PathBuf {
    state_home.join(OWNER_RUNTIME_FILE_NAME)
}

pub fn database_path(state_home: &Path) -> PathBuf {
    state_home.join(STATE_DB_FILE_NAME)
}

pub fn database_journal_paths(state_home: &Path) -> [PathBuf; 2] {
    let database = database_path(state_home);
    [
        suffixed_path(&database, JOURNAL_WAL_SUFFIX),
        suffixed_path(&database, JOURNAL_SHM_SUFFIX),
    ]
}

fn suffixed_path(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(suffix);
    PathBuf::from(name)
}

pub(crate) fn ensure_state_home(path: &Path) -> io::Result<()> {
    let mut builder = DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    match builder.create(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists && path.is_dir() => Ok(()),
        Err(error) => Err(error),
    }
}

pub fn default_state_home() -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(base) = env_path("LOCALAPPDATA") {
            return base.join(DEFAULT_STATE_HOME_FOLDER);
        }
        if let Some(base) = env_path("USERPROFILE") {
            return base
                .join("AppData")
                .join("Local")
                .join(DEFAULT_STATE_HOME_FOLDER);
        }
    }
    #[cfg(not(windows))]
    {
        if let Some(base) = env_path("XDG_DATA_HOME") {
            return base.join(DEFAULT_STATE_HOME_FOLDER);
        }
        if let Some(base) = env_path("HOME") {
            return base
                .join(".local")
                .join("share")
                .join(DEFAULT_STATE_HOME_FOLDER);
        }
    }
    std::env::temp_dir().join(DEFAULT_STATE_HOME_FOLDER)
}

fn env_path(name: &str) -> Option<PathBuf> {
    match std::env::var(name) {
        Ok(value) if !value.trim().is_empty() => Some(PathBuf::from(value)),
        _ => None,
    }
}
