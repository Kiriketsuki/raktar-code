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

use crate::logging::COMPONENT;

pub const VALUE_RECORDS_FOLDER: &str = "sensitive-values";
const VALUE_FILE_PREFIX: &str = "v-";
const VALUE_FILE_SUFFIX: &str = ".value";
const TEMP_FILE_PREFIX: &str = ".tmp-";
const DELETE_RETRY_ATTEMPTS: u32 = 3;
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
        .join(value_provider_folder(provider_id))
        .join(value_file_name(variable))
}

pub(crate) fn value_provider_folder(provider_id: &str) -> String {
    format!(
        "{VALUE_FILE_PREFIX}{}",
        base32_lower(provider_id.as_bytes())
    )
}

fn value_file_name(variable: &str) -> String {
    format!(
        "{VALUE_FILE_PREFIX}{}{VALUE_FILE_SUFFIX}",
        base32_lower(variable.as_bytes())
    )
}

fn base32_lower(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";
    let mut out = String::with_capacity((bytes.len() * 8).div_ceil(5));
    let mut buffer: u64 = 0;
    let mut bits: u32 = 0;
    for &byte in bytes {
        buffer = (buffer << 8) | u64::from(byte);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            let index = ((buffer >> bits) & 31) as usize;
            out.push(ALPHABET.get(index).map_or('a', |byte| char::from(*byte)));
        }
    }
    if bits > 0 {
        let index = ((buffer << (5 - bits)) & 31) as usize;
        out.push(ALPHABET.get(index).map_or('a', |byte| char::from(*byte)));
    }
    out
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
    write_value_bytes(&path, value.as_bytes())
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
    let providers = match fs::read_dir(&root) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(0),
        Err(_) => return Err(ValueRecordError::DeleteFailed),
    };
    let mut deleted = 0;
    let mut first_error = None;
    for provider in providers {
        let folder = match provider {
            Ok(provider) => provider.path(),
            Err(_) => {
                record_first_error(&mut first_error, ValueRecordError::DeleteFailed);
                continue;
            }
        };
        if !folder.is_dir() {
            continue;
        }
        match delete_provider_records(&folder) {
            Ok(count) => deleted += count,
            Err(error) => record_first_error(&mut first_error, error),
        }
        let _ = fs::remove_dir(&folder);
    }
    let _ = fs::remove_dir(&root);
    match first_error {
        Some(error) => Err(error),
        None => Ok(deleted),
    }
}

fn delete_provider_records(folder: &Path) -> Result<usize, ValueRecordError> {
    let files = fs::read_dir(folder).map_err(|_| ValueRecordError::DeleteFailed)?;
    let mut deleted = 0;
    let mut first_error = None;
    for file in files {
        let path = match file {
            Ok(file) => file.path(),
            Err(_) => {
                record_first_error(&mut first_error, ValueRecordError::DeleteFailed);
                continue;
            }
        };
        if !path.is_file() {
            continue;
        }
        match delete_path(&path) {
            Ok(()) => deleted += 1,
            Err(error) => record_first_error(&mut first_error, error),
        }
    }
    match first_error {
        Some(error) => Err(error),
        None => Ok(deleted),
    }
}

pub(crate) fn record_first_error(
    first_error: &mut Option<ValueRecordError>,
    error: ValueRecordError,
) {
    if first_error.is_none() {
        *first_error = Some(error);
    }
}

pub(crate) struct PreparedValueChanges {
    backups: Vec<(PathBuf, RecordBackup)>,
    deletes: Vec<PathBuf>,
    value_changed: bool,
}

struct CollectedValueChanges {
    puts: Vec<(PathBuf, Vec<u8>)>,
    deletes: Vec<PathBuf>,
}

enum RecordBackup {
    Absent,
    Bytes(Vec<u8>),
    Moved(PathBuf),
}

impl PreparedValueChanges {
    pub(crate) fn value_changed(&self) -> bool {
        self.value_changed
    }

    pub(crate) fn rollback(mut self) -> Result<(), ValueRecordError> {
        let mut first_error = None;
        for (path, backup) in self.backups.drain(..).rev() {
            if let Err(error) = restore_backup(&path, backup)
                && first_error.is_none()
            {
                first_error = Some(error);
            }
        }
        match first_error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    pub(crate) fn apply_after_commit(mut self) -> Result<(), ValueRecordError> {
        let mut cleanup = Vec::new();
        for (_, backup) in self.backups.drain(..) {
            if let RecordBackup::Moved(path) = backup {
                cleanup.push(path);
            }
        }
        cleanup.append(&mut self.deletes);
        let mut first_error = None;
        for path in cleanup {
            if let Err(error) = delete_path_with_retries(&path) {
                if truncate_value_record(&path).is_err() {
                    tracing::warn!(
                        component = COMPONENT,
                        event = "value_record_orphan_truncate_failed",
                        error_tag = error.tag(),
                        message = error.message()
                    );
                }
                if first_error.is_none() {
                    first_error = Some(error);
                }
            }
        }
        match first_error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }
}

pub(crate) fn prepare_value_changes(
    state_home: &Path,
    changes: &[raktar_core::ValueRecordChange],
) -> Result<PreparedValueChanges, ValueRecordError> {
    let collected = collect_value_changes(state_home, changes)?;
    let mut backups = Vec::with_capacity(collected.puts.len());
    let mut value_changed = false;
    for (path, value) in collected.puts {
        let backup = match backup_existing_record(&path) {
            Ok(backup) => backup,
            Err(error) => {
                rollback_backups(backups);
                return Err(error);
            }
        };
        let unchanged = matches!(
            &backup,
            RecordBackup::Bytes(existing) if existing.as_slice() == value.as_slice()
        );
        if !unchanged {
            value_changed = true;
        }
        backups.push((path.clone(), backup));
        if let Err(error) = write_value_bytes(&path, &value) {
            rollback_backups(backups);
            return Err(error);
        }
    }
    Ok(PreparedValueChanges {
        backups,
        deletes: collected.deletes,
        value_changed,
    })
}

fn collect_value_changes(
    state_home: &Path,
    changes: &[raktar_core::ValueRecordChange],
) -> Result<CollectedValueChanges, ValueRecordError> {
    let mut puts: Vec<(PathBuf, Vec<u8>)> = Vec::new();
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
                puts.push((path, value.as_bytes().to_vec()));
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
    Ok(CollectedValueChanges { puts, deletes })
}

fn validate_key(provider_id: &str, variable: &str) -> Result<(), ValueRecordError> {
    if is_valid_provider_id(provider_id) && is_valid_environment_name(variable) {
        Ok(())
    } else {
        Err(ValueRecordError::InvalidKey)
    }
}

fn write_value_bytes(path: &Path, bytes: &[u8]) -> Result<(), ValueRecordError> {
    let temp = prepare_temp_file(path, bytes)?;
    replace_temp_file(&temp, path)
}

fn backup_existing_record(path: &Path) -> Result<RecordBackup, ValueRecordError> {
    match fs::read(path) {
        Ok(bytes) => Ok(RecordBackup::Bytes(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(RecordBackup::Absent),
        Err(_) => move_unreadable_record(path),
    }
}

fn move_unreadable_record(path: &Path) -> Result<RecordBackup, ValueRecordError> {
    let parent = path.parent().ok_or(ValueRecordError::WriteFailed)?;
    let backup_path = parent.join(format!("{TEMP_FILE_PREFIX}backup-{}", Uuid::new_v4()));
    fs::rename(path, &backup_path).map_err(|_| ValueRecordError::WriteFailed)?;
    Ok(RecordBackup::Moved(backup_path))
}

fn restore_backup(path: &Path, backup: RecordBackup) -> Result<(), ValueRecordError> {
    match backup {
        RecordBackup::Absent => delete_path(path),
        RecordBackup::Bytes(bytes) => write_value_bytes(path, &bytes),
        RecordBackup::Moved(backup_path) => {
            delete_path(path)?;
            fs::rename(&backup_path, path).map_err(|_| ValueRecordError::WriteFailed)
        }
    }
}

fn rollback_backups(backups: Vec<(PathBuf, RecordBackup)>) {
    for (path, backup) in backups.into_iter().rev() {
        if let Err(error) = restore_backup(&path, backup) {
            tracing::warn!(
                component = COMPONENT,
                event = "value_record_rollback_failed",
                error_tag = error.tag(),
                message = error.message()
            );
        }
    }
}

fn prepare_temp_file(path: &Path, bytes: &[u8]) -> Result<PathBuf, ValueRecordError> {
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
    if file.write_all(bytes).is_err() || file.sync_all().is_err() {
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
    if fs::rename(temp, path).is_err() {
        let _ = fs::remove_file(temp);
        return Err(ValueRecordError::WriteFailed);
    }
    #[cfg(unix)]
    set_unix_mode(path, VALUE_FILE_MODE);
    Ok(())
}

fn delete_path(path: &Path) -> Result<(), ValueRecordError> {
    #[cfg(feature = "test-support")]
    if injected_delete_failure(path) {
        return Err(ValueRecordError::DeleteFailed);
    }
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err(ValueRecordError::DeleteFailed),
    }
}

fn delete_path_with_retries(path: &Path) -> Result<(), ValueRecordError> {
    let mut last_error = None;
    for _ in 0..DELETE_RETRY_ATTEMPTS {
        match delete_path(path) {
            Ok(()) => return Ok(()),
            Err(error) => last_error = Some(error),
        }
    }
    Err(last_error.unwrap_or(ValueRecordError::DeleteFailed))
}

fn truncate_value_record(path: &Path) -> Result<(), ValueRecordError> {
    match OpenOptions::new().write(true).truncate(true).open(path) {
        Ok(_) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err(ValueRecordError::DeleteFailed),
    }
}

pub(crate) fn remove_value_path(path: &Path) -> Result<(), ValueRecordError> {
    delete_path(path)
}

#[cfg(feature = "test-support")]
static DELETE_FAILURES: std::sync::OnceLock<
    std::sync::Mutex<std::collections::BTreeMap<String, u32>>,
> = std::sync::OnceLock::new();

/// Test hook: fail the next `times` deletes for one variable name.
#[cfg(feature = "test-support")]
pub fn fail_value_record_delete(variable: &str, times: u32) {
    let map =
        DELETE_FAILURES.get_or_init(|| std::sync::Mutex::new(std::collections::BTreeMap::new()));
    let mut guard = match map.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    guard.insert(value_file_name(variable), times);
}

#[cfg(feature = "test-support")]
fn injected_delete_failure(path: &Path) -> bool {
    let Some(file_name) = path.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    let map =
        DELETE_FAILURES.get_or_init(|| std::sync::Mutex::new(std::collections::BTreeMap::new()));
    let mut guard = match map.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    match guard.get_mut(file_name) {
        Some(count) if *count > 0 => {
            *count -= 1;
            true
        }
        _ => false,
    }
}

#[cfg(unix)]
fn set_unix_mode(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(mode));
}

#[cfg(test)]
mod tests {
    use super::{ValueRecordError, prepare_value_changes, write_value_record};
    use raktar_core::ValueRecordChange;
    use std::fs;
    use std::path::PathBuf;
    use uuid::Uuid;

    const TEST_PROVIDER_ID: &str = "local-acp";
    const TEST_VARIABLE: &str = "API_TOKEN";
    const TEST_VALUE: &str = "secret-one";
    const OTHER_VALUE: &str = "secret-two";

    struct TempStateHome {
        path: PathBuf,
    }

    impl TempStateHome {
        fn new() -> Self {
            Self {
                path: std::env::temp_dir().join(format!("raktar-value-records-{}", Uuid::new_v4())),
            }
        }
    }

    impl Drop for TempStateHome {
        fn drop(&mut self) {
            if self.path.exists() {
                let _ = fs::remove_dir_all(&self.path);
            }
        }
    }

    fn put_change(value: &str) -> ValueRecordChange {
        ValueRecordChange::Put {
            provider_id: TEST_PROVIDER_ID.to_string(),
            variable: TEST_VARIABLE.to_string(),
            value: value.to_string(),
        }
    }

    fn delete_change() -> ValueRecordChange {
        ValueRecordChange::Delete {
            provider_id: TEST_PROVIDER_ID.to_string(),
            variable: TEST_VARIABLE.to_string(),
        }
    }

    #[test]
    fn b206_put_new_record_marks_value_changed() -> Result<(), ValueRecordError> {
        let home = TempStateHome::new();
        let prepared = prepare_value_changes(&home.path, &[put_change(TEST_VALUE)])?;
        assert!(prepared.value_changed());
        prepared.apply_after_commit()
    }

    #[test]
    fn b206_put_same_bytes_marks_value_unchanged() -> Result<(), ValueRecordError> {
        let home = TempStateHome::new();
        write_value_record(&home.path, TEST_PROVIDER_ID, TEST_VARIABLE, TEST_VALUE)?;
        let prepared = prepare_value_changes(&home.path, &[put_change(TEST_VALUE)])?;
        assert!(!prepared.value_changed());
        prepared.apply_after_commit()
    }

    #[test]
    fn b206_put_different_bytes_marks_value_changed() -> Result<(), ValueRecordError> {
        let home = TempStateHome::new();
        write_value_record(&home.path, TEST_PROVIDER_ID, TEST_VARIABLE, TEST_VALUE)?;
        let prepared = prepare_value_changes(&home.path, &[put_change(OTHER_VALUE)])?;
        assert!(prepared.value_changed());
        prepared.apply_after_commit()
    }

    #[test]
    fn b206_delete_only_does_not_mark_put_value_changed() -> Result<(), ValueRecordError> {
        let home = TempStateHome::new();
        write_value_record(&home.path, TEST_PROVIDER_ID, TEST_VARIABLE, TEST_VALUE)?;
        let prepared = prepare_value_changes(&home.path, &[delete_change()])?;
        assert!(!prepared.value_changed());
        prepared.apply_after_commit()
    }
}
