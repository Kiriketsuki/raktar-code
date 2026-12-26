//! Typed calls for renaming and deleting a thread of spec 09 and spec 11.

use std::fmt;

use raktar_wire::{DELETE_THREAD, PAYLOAD_FIELD_THREAD_ID, PAYLOAD_FIELD_TITLE, RENAME_THREAD};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::connection::ConnectionClient;
use crate::error::ClientError;

const REDACTED_DEBUG: &str = "[redacted]";
pub(crate) const BAD_RENAME_REPLY: &str = "the rename thread reply is not valid";
pub(crate) const BAD_DELETE_REPLY: &str = "the delete thread reply is not valid";

/// Input of the rename thread command of spec 09 and spec 11.
#[derive(Clone, PartialEq, Eq)]
pub struct RenameThreadInput {
    pub thread_id: String,
    pub title: String,
}

impl fmt::Debug for RenameThreadInput {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RenameThreadInput")
            .field("thread_id", &self.thread_id)
            .field("title", &REDACTED_DEBUG)
            .finish()
    }
}

/// Reply of the rename thread command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RenameThreadReply {
    pub cursor: i64,
}

/// Input of the delete thread command of spec 09.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeleteThreadInput {
    pub thread_id: String,
}

/// Reply of the delete thread command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeleteThreadReply {
    pub cursor: i64,
}

impl ConnectionClient {
    /// Rename a thread with spec 09 B21 and spec 11 B5.
    pub async fn rename_thread(
        &self,
        command_id: &str,
        input: RenameThreadInput,
    ) -> Result<RenameThreadReply, ClientError> {
        let reply = self
            .command(command_id, RENAME_THREAD, rename_thread_payload(&input))
            .await?;
        parse_reply(reply, BAD_RENAME_REPLY)
    }

    /// Delete a thread with spec 09 B26.
    pub async fn delete_thread(
        &self,
        command_id: &str,
        input: DeleteThreadInput,
    ) -> Result<DeleteThreadReply, ClientError> {
        let reply = self
            .command(command_id, DELETE_THREAD, delete_thread_payload(&input))
            .await?;
        parse_reply(reply, BAD_DELETE_REPLY)
    }
}

pub(crate) fn rename_thread_payload(input: &RenameThreadInput) -> Value {
    let mut payload = Map::new();
    insert_text(&mut payload, PAYLOAD_FIELD_THREAD_ID, &input.thread_id);
    insert_text(&mut payload, PAYLOAD_FIELD_TITLE, &input.title);
    Value::Object(payload)
}

pub(crate) fn delete_thread_payload(input: &DeleteThreadInput) -> Value {
    let mut payload = Map::new();
    insert_text(&mut payload, PAYLOAD_FIELD_THREAD_ID, &input.thread_id);
    Value::Object(payload)
}

fn insert_text(payload: &mut Map<String, Value>, field: &str, text: &str) {
    payload.insert(field.to_string(), Value::String(text.to_string()));
}

fn parse_reply<T: DeserializeOwned>(value: Value, message: &'static str) -> Result<T, ClientError> {
    serde_json::from_value(value).map_err(|_| ClientError::protocol(message))
}
