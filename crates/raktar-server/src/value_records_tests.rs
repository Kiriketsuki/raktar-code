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
