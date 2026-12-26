//! Typed calls for editing and removing queued messages of spec 13.

use std::fmt;

use raktar_wire::{
    EDIT_QUEUED_MESSAGE, PAYLOAD_FIELD_RUN_ID, PAYLOAD_FIELD_TEXT, PAYLOAD_FIELD_THREAD_ID,
    REMOVE_QUEUED_MESSAGE,
};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::connection::ConnectionClient;
use crate::error::ClientError;

const REDACTED_DEBUG: &str = "[redacted]";
pub(crate) const BAD_EDIT_REPLY: &str = "the edit queued message reply is not valid";
pub(crate) const BAD_REMOVE_REPLY: &str = "the remove queued message reply is not valid";

/// Input of the edit queued message call of spec 13.
#[derive(Clone, PartialEq, Eq)]
pub struct EditQueuedMessageInput {
    pub thread_id: String,
    pub run_id: String,
    pub text: String,
}

impl fmt::Debug for EditQueuedMessageInput {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("EditQueuedMessageInput")
            .field("thread_id", &self.thread_id)
            .field("run_id", &self.run_id)
            .field("text", &REDACTED_DEBUG)
            .finish()
    }
}

/// Reply of the edit queued message call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditQueuedMessageReply {
    pub cursor: i64,
}

/// Input of the remove queued message call of spec 13.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoveQueuedMessageInput {
    pub thread_id: String,
    pub run_id: String,
}

/// Reply of the remove queued message call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoveQueuedMessageReply {
    pub cursor: i64,
}

impl ConnectionClient {
    /// Edit a queued message on a thread with spec 13.
    pub async fn edit_queued_message(
        &self,
        command_id: &str,
        input: EditQueuedMessageInput,
    ) -> Result<EditQueuedMessageReply, ClientError> {
        let reply = self
            .command(
                command_id,
                EDIT_QUEUED_MESSAGE,
                edit_queued_message_payload(&input),
            )
            .await?;
        parse_reply(reply, BAD_EDIT_REPLY)
    }

    /// Remove a queued message from a thread with spec 13.
    pub async fn remove_queued_message(
        &self,
        command_id: &str,
        input: RemoveQueuedMessageInput,
    ) -> Result<RemoveQueuedMessageReply, ClientError> {
        let reply = self
            .command(
                command_id,
                REMOVE_QUEUED_MESSAGE,
                remove_queued_message_payload(&input),
            )
            .await?;
        parse_reply(reply, BAD_REMOVE_REPLY)
    }
}

pub(crate) fn edit_queued_message_payload(input: &EditQueuedMessageInput) -> Value {
    let mut payload = Map::new();
    insert_text(&mut payload, PAYLOAD_FIELD_THREAD_ID, &input.thread_id);
    insert_text(&mut payload, PAYLOAD_FIELD_RUN_ID, &input.run_id);
    insert_text(&mut payload, PAYLOAD_FIELD_TEXT, &input.text);
    Value::Object(payload)
}

pub(crate) fn remove_queued_message_payload(input: &RemoveQueuedMessageInput) -> Value {
    let mut payload = Map::new();
    insert_text(&mut payload, PAYLOAD_FIELD_THREAD_ID, &input.thread_id);
    insert_text(&mut payload, PAYLOAD_FIELD_RUN_ID, &input.run_id);
    Value::Object(payload)
}

fn insert_text(payload: &mut Map<String, Value>, field: &str, text: &str) {
    payload.insert(field.to_string(), Value::String(text.to_string()));
}

fn parse_reply<T: DeserializeOwned>(value: Value, message: &'static str) -> Result<T, ClientError> {
    serde_json::from_value(value).map_err(|_| ClientError::protocol(message))
}
