use std::fs::{self, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

use crate::state_home;

const WRITE_ACCESS_TAG: &str = "state-not-writable";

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
    let mut targets = vec![
        state_home.to_path_buf(),
        state_home::database_path(state_home),
    ];
    targets.extend(state_home::database_journal_paths(state_home));
    let mut blocked = Vec::new();
    for path in targets {
        match has_write_access(&path) {
            Ok(true) => {}
            Ok(false) | Err(_) => blocked.push(path),
        }
    }
    if blocked.is_empty() {
        Ok(())
    } else {
        Err(WriteAccessError { blocked })
    }
}

fn has_write_access(path: &Path) -> io::Result<bool> {
    let metadata = match fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(true),
        Err(error) => return Err(error),
    };
    if metadata.permissions().readonly() {
        return Ok(false);
    }
    if metadata.is_dir() {
        return Ok(true);
    }
    Ok(OpenOptions::new().write(true).open(path).is_ok())
}
