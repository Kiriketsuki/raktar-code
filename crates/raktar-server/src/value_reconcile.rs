//! Reconcile value record files with the committed local agent settings rows.
//!
//! Spec 15 B189, B192 and B195: an orphan record never survives a start.
//! Spec 15 B198: a rejected settings file keeps its value records.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::Path;

use raktar_core::{decode_local_agent_settings, is_valid_environment_name, is_valid_provider_id};
use raktar_store::ReadModelRow;

use crate::value_records::{
    VALUE_RECORDS_FOLDER, ValueRecordError, record_first_error, remove_value_path,
    value_provider_folder, value_record_path,
};

type ExpectedRecords = BTreeSet<(String, String)>;

pub(crate) fn reconcile_rows(
    state_home: &Path,
    rows: &[ReadModelRow],
) -> Result<usize, ValueRecordError> {
    let expected = expected_records(rows);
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
        if folder.is_dir() {
            match reconcile_provider_folder(state_home, &folder, &expected) {
                Ok(count) => deleted += count,
                Err(error) => record_first_error(&mut first_error, error),
            }
            remove_empty_dir(&folder);
        }
    }
    remove_empty_dir(&root);
    match first_error {
        Some(error) => Err(error),
        None => Ok(deleted),
    }
}

fn expected_records(rows: &[ReadModelRow]) -> ExpectedRecords {
    let mut expected = BTreeSet::new();
    for row in rows {
        if !is_valid_provider_id(&row.key) {
            continue;
        }
        let Ok(settings) = decode_local_agent_settings(&row.record_text) else {
            continue;
        };
        for variable in settings.environment {
            if variable.sensitive && variable.redacted && is_valid_environment_name(&variable.name)
            {
                expected.insert((row.key.clone(), variable.name));
            }
        }
    }
    expected
}

fn reconcile_provider_folder(
    state_home: &Path,
    folder: &Path,
    expected: &ExpectedRecords,
) -> Result<usize, ValueRecordError> {
    let provider_folder = folder
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    let expected_paths: BTreeSet<std::path::PathBuf> = expected
        .iter()
        .filter(|(provider, _)| value_provider_folder(provider) == provider_folder)
        .map(|(provider, variable)| value_record_path(state_home, provider, variable))
        .collect();
    let entries = fs::read_dir(folder).map_err(|_| ValueRecordError::DeleteFailed)?;
    let mut deleted = 0;
    let mut first_error = None;
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(_) => {
                record_first_error(&mut first_error, ValueRecordError::DeleteFailed);
                continue;
            }
        };
        let path = entry.path();
        if !path.is_file() || expected_paths.contains(&path) {
            continue;
        }
        match remove_value_path(&path) {
            Ok(()) => deleted += 1,
            Err(error) => record_first_error(&mut first_error, error),
        }
    }
    match first_error {
        Some(error) => Err(error),
        None => Ok(deleted),
    }
}

fn remove_empty_dir(path: &Path) {
    if let Err(error) = fs::remove_dir(path)
        && error.kind() != io::ErrorKind::NotFound
    {
        tracing::debug!(
            component = crate::logging::COMPONENT,
            event = "value_record_folder_not_removed",
            error_tag = "value-record-delete-failed",
            message = "value record folder was not empty"
        );
    }
}
