//! Typed File diff read call of spec 19 B10 to B15.

use raktar_wire::{FILE_DIFF_READ, SessionToken};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::error::ClientError;
use crate::http::HttpClient;

const FILE_DIFF_PATH: &str = "/v1/files/diff";
const FOLDER_FIELD: &str = "folder";
const FILE_PATH_FIELD: &str = "file_path";
const PREVIOUS_PATH_FIELD: &str = "previous_path";
const IGNORE_WHITE_SPACE_FIELD: &str = "ignore_white_space";
const REQUEST_ID: &str = "file-diff-read";

/// One value of the File change kind of spec 19 Data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FileChangeKind {
    Added,
    Deleted,
    Changed,
    Renamed,
}

/// File change record of spec 19 Data.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileChange {
    pub path: String,
    pub previous_path: Option<String>,
    pub change_kind: FileChangeKind,
    pub added_lines: u64,
    pub removed_lines: u64,
}

/// Result of one File diff read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileDiffResult {
    pub file_change: Option<FileChange>,
    pub patch: String,
    pub is_truncated: bool,
}

impl HttpClient {
    pub async fn read_file_diff(
        &self,
        session_token: &SessionToken,
        folder: &str,
        file_path: &str,
        previous_path: Option<&str>,
        ignore_white_space: bool,
    ) -> Result<FileDiffResult, ClientError> {
        let mut payload = Map::new();
        payload.insert(FOLDER_FIELD.to_string(), Value::String(folder.to_string()));
        payload.insert(
            FILE_PATH_FIELD.to_string(),
            Value::String(file_path.to_string()),
        );
        if let Some(previous_path) = previous_path {
            payload.insert(
                PREVIOUS_PATH_FIELD.to_string(),
                Value::String(previous_path.to_string()),
            );
        }
        payload.insert(
            IGNORE_WHITE_SPACE_FIELD.to_string(),
            Value::Bool(ignore_white_space),
        );
        let reply = self
            .call(
                FILE_DIFF_PATH,
                REQUEST_ID,
                FILE_DIFF_READ,
                Value::Object(payload),
                Some(session_token),
            )
            .await?;
        serde_json::from_value(reply)
            .map_err(|_| ClientError::protocol("the file diff reply is not valid"))
    }
}
