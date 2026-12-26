//! Typed File diff read call of spec 19 B10 to B15.

use raktar_wire::{FILE_DIFF_READ, SessionToken};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::connection::ConnectionClient;
use crate::error::ClientError;
use crate::http::HttpClient;

const FILE_DIFF_PATH: &str = "/v1/files/diff";
const FOLDER_FIELD: &str = "folder";
const FILE_PATH_FIELD: &str = "file_path";
const PREVIOUS_PATH_FIELD: &str = "previous_path";
const IGNORE_WHITE_SPACE_FIELD: &str = "ignore_white_space";
const REQUEST_ID: &str = "file-diff-read";
const BAD_REPLY_MESSAGE: &str = "the file diff reply is not valid";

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
        let reply = self
            .call(
                FILE_DIFF_PATH,
                REQUEST_ID,
                FILE_DIFF_READ,
                file_diff_payload(folder, file_path, previous_path, ignore_white_space),
                Some(session_token),
            )
            .await?;
        parse_file_diff(reply)
    }
}

impl ConnectionClient {
    pub async fn read_file_diff(
        &self,
        folder: &str,
        file_path: &str,
        previous_path: Option<&str>,
        ignore_white_space: bool,
    ) -> Result<FileDiffResult, ClientError> {
        self.read_file_diff_with_identity(
            None,
            folder,
            file_path,
            previous_path,
            ignore_white_space,
        )
        .await
    }

    pub(crate) async fn read_file_diff_with_identity(
        &self,
        expected_identity: Option<String>,
        folder: &str,
        file_path: &str,
        previous_path: Option<&str>,
        ignore_white_space: bool,
    ) -> Result<FileDiffResult, ClientError> {
        let reply = self
            .read_route_with_identity(
                expected_identity,
                FILE_DIFF_PATH,
                REQUEST_ID,
                FILE_DIFF_READ,
                file_diff_payload(folder, file_path, previous_path, ignore_white_space),
            )
            .await?;
        parse_file_diff(reply)
    }
}

fn file_diff_payload(
    folder: &str,
    file_path: &str,
    previous_path: Option<&str>,
    ignore_white_space: bool,
) -> Value {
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
    Value::Object(payload)
}

fn parse_file_diff(reply: Value) -> Result<FileDiffResult, ClientError> {
    serde_json::from_value(reply).map_err(|_| ClientError::protocol(BAD_REPLY_MESSAGE))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn payload_omits_previous_path_when_absent() {
        let payload = file_diff_payload("/repo", "src/note.txt", None, false);
        assert_eq!(
            payload,
            json!({
                "folder": "/repo",
                "file_path": "src/note.txt",
                "ignore_white_space": false,
            })
        );
    }

    #[test]
    fn payload_includes_previous_path_and_ignore_white_space() {
        let payload = file_diff_payload("/repo", "src/new.txt", Some("src/old.txt"), true);
        assert_eq!(
            payload,
            json!({
                "folder": "/repo",
                "file_path": "src/new.txt",
                "previous_path": "src/old.txt",
                "ignore_white_space": true,
            })
        );
    }

    #[test]
    fn parse_file_diff_accepts_valid_reply() {
        let changed = json!({
            "file_change": {
                "path": "src/note.txt",
                "previous_path": null,
                "change_kind": "changed",
                "added_lines": 2,
                "removed_lines": 1
            },
            "patch": "@@ -1 +1,2 @@\n-old\n+new\n+more\n",
            "is_truncated": false
        });
        let result = parse_file_diff(changed).expect("valid diff reply");
        assert_eq!(
            result.file_change,
            Some(FileChange {
                path: "src/note.txt".to_string(),
                previous_path: None,
                change_kind: FileChangeKind::Changed,
                added_lines: 2,
                removed_lines: 1,
            })
        );
        assert!(!result.is_truncated);

        let empty = json!({
            "file_change": null,
            "patch": "",
            "is_truncated": false
        });
        let result = parse_file_diff(empty).expect("valid empty diff reply");
        assert!(result.file_change.is_none());
        assert!(result.patch.is_empty());
    }

    #[test]
    fn parse_file_diff_rejects_invalid_reply() {
        let error = parse_file_diff(json!({ "patch": 42 })).expect_err("invalid reply");
        assert_eq!(error.tag(), "protocol");
        assert_eq!(error.message(), BAD_REPLY_MESSAGE);
    }
}
