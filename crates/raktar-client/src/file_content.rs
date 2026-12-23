//! Typed File content read call of spec 16 B24 to B29.

use raktar_wire::{FILE_CONTENT_READ, SessionToken};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::error::ClientError;
use crate::http::HttpClient;

const FILE_CONTENT_PATH: &str = "/v1/files/content";
const FOLDER_FIELD: &str = "folder";
const FILE_PATH_FIELD: &str = "file_path";
const REQUEST_ID: &str = "file-content-read";

/// Result of one File content read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileContentResult {
    pub file_path: String,
    pub contents: String,
    pub size_in_bytes: u64,
    pub is_truncated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_read_only: Option<bool>,
}

impl HttpClient {
    pub async fn read_file_content(
        &self,
        session_token: &SessionToken,
        folder: &str,
        file_path: &str,
    ) -> Result<FileContentResult, ClientError> {
        let mut payload = Map::new();
        payload.insert(FOLDER_FIELD.to_string(), Value::String(folder.to_string()));
        payload.insert(
            FILE_PATH_FIELD.to_string(),
            Value::String(file_path.to_string()),
        );
        let reply = self
            .call(
                FILE_CONTENT_PATH,
                REQUEST_ID,
                FILE_CONTENT_READ,
                Value::Object(payload),
                Some(session_token),
            )
            .await?;
        serde_json::from_value(reply)
            .map_err(|_| ClientError::protocol("the file content reply is not valid"))
    }
}
