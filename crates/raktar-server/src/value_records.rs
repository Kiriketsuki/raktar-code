//! Sensitive value records stored as one file per value under the state home.
//!
//! Spec 15 B189 and B190: each sensitive value lives in one value record.
//! Spec 15 B195: a save changes the settings and the value records together.
//! Spec 15 E27: an absent record is not an error, an unreadable record is.

use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use raktar_core::{is_valid_environment_name, is_valid_provider_id};
use uuid::Uuid;

pub const VALUE_RECORDS_FOLDER: &str = "sensitive-values";
const VALUE_FILE_SUFFIX: &str = ".value";
const TEMP_FILE_PREFIX: &str = ".tmp-";
#[cfg(unix)]
const VALUE_FOLDER_MODE: u32 = 0o700;
#[cfg(unix)]
const VALUE_FILE_MODE: u32 = 0o600;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueRecordError {
    InvalidKey,
    Unreadable,
    WriteFailed,
    DeleteFailed,
}

impl ValueRecordError {
    pub fn tag(self) -> &'static str {
        match self {
            Self::InvalidKey => "value-record-key-invalid",
            Self::Unreadable => "value-record-unreadable",
            Self::WriteFailed => "value-record-write-failed",
            Self::DeleteFailed => "value-record-delete-failed",
        }
    }

    pub fn message(self) -> &'static str {
        match self {
            Self::InvalidKey => "value record key is invalid",
            Self::Unreadable => "value record could not be read",
            Self::WriteFailed => "value record could not be written",
            Self::DeleteFailed => "value record could not be deleted",
        }
    }
}

/// Path of one value record under the state home.
pub fn value_record_path(state_home: &Path, provider_id: &str, variable: &str) -> PathBuf {
    state_home
        .join(VALUE_RECORDS_FOLDER)
        .join(provider_id)
        .join(format!("{variable}{VALUE_FILE_SUFFIX}"))
}

/// Read one value record. An absent record returns `Ok(None)`.
pub fn read_value_record(
    state_home: &Path,
    provider_id: &str,
    variable: &str,
) -> Result<Option<String>, ValueRecordError> {
    validate_key(provider_id, variable)?;
    let path = value_record_path(state_home, provider_id, variable);
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(ValueRecordError::Unreadable),
    };
    String::from_utf8(bytes)
        .map(Some)
        .map_err(|_| ValueRecordError::Unreadable)
}

/// Write one value record in place of any earlier record.
pub fn write_value_record(
    state_home: &Path,
    provider_id: &str,
    variable: &str,
    value: &str,
) -> Result<(), ValueRecordError> {
    validate_key(provider_id, variable)?;
    let path = value_record_path(state_home, provider_id, variable);
    let temp = prepare_temp_file(&path, value)?;
    replace_temp_file(&temp, &path)
}

/// Delete one value record. An absent record is no error.
pub fn delete_value_record(
    state_home: &Path,
    provider_id: &str,
    variable: &str,
) -> Result<(), ValueRecordError> {
    validate_key(provider_id, variable)?;
    let path = value_record_path(state_home, provider_id, variable);
    delete_path(&path)
}

/// Delete every value record under the state home.
pub fn delete_all_value_records(state_home: &Path) -> Result<usize, ValueRecordError> {
    let root = state_home.join(VALUE_RECORDS_FOLDER);
    let mut deleted = 0;
    let providers = match fs::read_dir(&root) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(0),
        Err(_) => return Err(ValueRecordError::DeleteFailed),
    };
    for provider in providers {
        let provider = provider.map_err(|_| ValueRecordError::DeleteFailed)?;
        let folder = provider.path();
        if !folder.is_dir() {
            continue;
        }
        let files = fs::read_dir(&folder).map_err(|_| ValueRecordError::DeleteFailed)?;
        for file in files {
            let file = file.map_err(|_| ValueRecordError::DeleteFailed)?;
            let path = file.path();
            if path.is_file() {
                fs::remove_file(&path).map_err(|_| ValueRecordError::DeleteFailed)?;
                deleted += 1;
            }
        }
        let _ = fs::remove_dir(&folder);
    }
    let _ = fs::remove_dir(&root);
    Ok(deleted)
}

pub(crate) struct PreparedValueChanges {
    puts: Option<Vec<(PathBuf, PathBuf)>>,
    deletes: Vec<PathBuf>,
}

impl PreparedValueChanges {
    pub(crate) fn apply(mut self) -> Result<(), ValueRecordError> {
        let puts = self.puts.take().unwrap_or_default();
        let mut puts = puts.into_iter();
        while let Some((temp, path)) = puts.next() {
            if let Err(error) = replace_temp_file(&temp, &path) {
                for (leftover, _) in puts {
                    let _ = fs::remove_file(leftover);
                }
                return Err(error);
            }
        }
        for path in self.deletes.drain(..) {
            delete_path(&path)?;
        }
        Ok(())
    }
}

impl Drop for PreparedValueChanges {
    fn drop(&mut self) {
        if let Some(puts) = self.puts.take() {
            for (temp, _) in puts {
                let _ = fs::remove_file(temp);
            }
        }
    }
}

pub(crate) fn prepare_value_changes(
    state_home: &Path,
    changes: &[raktar_core::ValueRecordChange],
) -> Result<PreparedValueChanges, ValueRecordError> {
    let mut puts = Vec::new();
    let mut deletes = Vec::new();
    for change in changes {
        match change {
            raktar_core::ValueRecordChange::Put {
                provider_id,
                variable,
                value,
            } => {
                validate_key(provider_id, variable)?;
                let path = value_record_path(state_home, provider_id, variable);
                match prepare_temp_file(&path, value) {
                    Ok(temp) => puts.push((temp, path)),
                    Err(error) => {
                        for (temp, _) in puts {
                            let _ = fs::remove_file(temp);
                        }
                        return Err(error);
                    }
                }
            }
            raktar_core::ValueRecordChange::Delete {
                provider_id,
                variable,
            } => {
                validate_key(provider_id, variable)?;
                deletes.push(value_record_path(state_home, provider_id, variable));
            }
        }
    }
    Ok(PreparedValueChanges {
        puts: Some(puts),
        deletes,
    })
}

fn validate_key(provider_id: &str, variable: &str) -> Result<(), ValueRecordError> {
    if is_valid_provider_id(provider_id) && is_valid_environment_name(variable) {
        Ok(())
    } else {
        Err(ValueRecordError::InvalidKey)
    }
}

fn prepare_temp_file(path: &Path, value: &str) -> Result<PathBuf, ValueRecordError> {
    let parent = path.parent().ok_or(ValueRecordError::WriteFailed)?;
    ensure_value_folder(parent)?;
    let temp = parent.join(format!("{TEMP_FILE_PREFIX}{}", Uuid::new_v4()));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(VALUE_FILE_MODE);
    }
    let mut file: File = options
        .open(&temp)
        .map_err(|_| ValueRecordError::WriteFailed)?;
    if file.write_all(value.as_bytes()).is_err() || file.sync_all().is_err() {
        drop(file);
        let _ = fs::remove_file(&temp);
        return Err(ValueRecordError::WriteFailed);
    }
    #[cfg(unix)]
    set_unix_mode(&temp, VALUE_FILE_MODE);
    Ok(temp)
}

fn ensure_value_folder(parent: &Path) -> Result<(), ValueRecordError> {
    let root = parent.parent().ok_or(ValueRecordError::WriteFailed)?;
    create_dir(root)?;
    create_dir(parent)?;
    #[cfg(unix)]
    {
        set_unix_mode(root, VALUE_FOLDER_MODE);
        set_unix_mode(parent, VALUE_FOLDER_MODE);
    }
    Ok(())
}

fn create_dir(path: &Path) -> Result<(), ValueRecordError> {
    let mut builder = DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(VALUE_FOLDER_MODE);
    }
    match builder.create(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists && path.is_dir() => Ok(()),
        Err(_) => Err(ValueRecordError::WriteFailed),
    }
}

fn replace_temp_file(temp: &Path, path: &Path) -> Result<(), ValueRecordError> {
    #[cfg(windows)]
    if path.exists() && fs::remove_file(path).is_err() {
        let _ = fs::remove_file(temp);
        return Err(ValueRecordError::WriteFailed);
    }
    if fs::rename(temp, path).is_err() {
        let _ = fs::remove_file(temp);
        return Err(ValueRecordError::WriteFailed);
    }
    #[cfg(unix)]
    set_unix_mode(path, VALUE_FILE_MODE);
    Ok(())
}

fn delete_path(path: &Path) -> Result<(), ValueRecordError> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err(ValueRecordError::DeleteFailed),
    }
}

#[cfg(unix)]
fn set_unix_mode(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(mode));
}
