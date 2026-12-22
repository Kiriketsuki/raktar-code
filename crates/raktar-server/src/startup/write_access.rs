use std::fs::{self, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

use uuid::Uuid;

use crate::state_home;

const WRITE_ACCESS_TAG: &str = "state-not-writable";
const WRITE_PROBE_PREFIX: &str = ".raktar-write-probe-";

pub(super) struct WriteAccessError {
    blocked: Vec<PathBuf>,
}

impl WriteAccessError {
    pub(super) fn tag(&self) -> &'static str {
        WRITE_ACCESS_TAG
    }

    pub(super) fn message(&self) -> String {
        let names: Vec<String> = self
            .blocked
            .iter()
            .map(|path| path.display().to_string())
            .collect();
        // B44: the error names the file and the fix, never a file to remove.
        format!(
            "no write access to {}. Make each path writable.",
            names.join(", ")
        )
    }
}

pub(super) fn check_state_write_access(state_home: &Path) -> Result<(), WriteAccessError> {
    let mut targets = vec![state_home::database_path(state_home)];
    targets.extend(state_home::database_journal_paths(state_home));
    targets.push(state_home.to_path_buf());
    let mut blocked = Vec::new();
    for path in targets {
        if !has_write_access(&path) {
            blocked.push(path);
        }
    }
    if blocked.is_empty() {
        Ok(())
    } else {
        Err(WriteAccessError { blocked })
    }
}

fn has_write_access(path: &Path) -> bool {
    let metadata = match fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return true,
        Err(_) => return false,
    };
    if metadata.is_dir() {
        return directory_has_write_access(path);
    }
    OpenOptions::new().write(true).open(path).is_ok()
}

fn directory_has_write_access(path: &Path) -> bool {
    let probe_path = path.join(format!("{WRITE_PROBE_PREFIX}{}", Uuid::new_v4()));
    let created = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe_path);
    match created {
        Ok(file) => {
            drop(file);
            fs::remove_file(&probe_path).is_ok()
        }
        Err(_) => false,
    }
}
