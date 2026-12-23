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
    VALUE_RECORDS_FOLDER, ValueRecordError, remove_value_path, value_record_path,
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
    for provider in providers {
        let provider = provider.map_err(|_| ValueRecordError::DeleteFailed)?;
        let folder = provider.path();
        if folder.is_dir() {
            deleted += reconcile_provider_folder(state_home, &folder, &expected)?;
            remove_empty_dir(&folder);
        }
    }
    remove_empty_dir(&root);
    Ok(deleted)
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
    let provider_name = folder
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default()
        .to_string();
    let entries = fs::read_dir(folder).map_err(|_| ValueRecordError::DeleteFailed)?;
    let mut deleted = 0;
    for entry in entries {
        let entry = entry.map_err(|_| ValueRecordError::DeleteFailed)?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let keep = keep_value_file(state_home, &provider_name, &path, expected);
        if !keep {
            remove_value_path(&path)?;
            deleted += 1;
        }
    }
    Ok(deleted)
}

fn keep_value_file(
    state_home: &Path,
    provider_name: &str,
    path: &Path,
    expected: &ExpectedRecords,
) -> bool {
    let Some(file_name) = path.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    let Some(variable) = file_name.strip_suffix(".value") else {
        return false;
    };
    if !expected.contains(&(provider_name.to_string(), variable.to_string())) {
        return false;
    }
    path == value_record_path(state_home, provider_name, variable)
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
