//! Stored native conversation id of one thread. Issue #503.

use raktar_core::THREAD_CONVERSATION_RECORD_KIND;
use raktar_messages::{ThreadConversationRecord, from_text};

use crate::store_task::{StoreHandle, StoreTaskError};

#[derive(Debug)]
pub(crate) enum ConversationRecordReadError {
    Store(StoreTaskError),
    Decode,
}

impl ConversationRecordReadError {
    pub(crate) fn tag(&self) -> &'static str {
        match self {
            Self::Store(error) => error.tag(),
            Self::Decode => "conversation-record-decode-failed",
        }
    }

    pub(crate) fn message(&self) -> &'static str {
        match self {
            Self::Store(error) => error.message(),
            Self::Decode => "The stored conversation record could not be read.",
        }
    }
}

pub(crate) async fn read_thread_conversation(
    store: &StoreHandle,
    thread_id: &str,
) -> Result<Option<ThreadConversationRecord>, ConversationRecordReadError> {
    let row = store
        .read_model_row(THREAD_CONVERSATION_RECORD_KIND, thread_id)
        .await
        .map_err(ConversationRecordReadError::Store)?;
    match row {
        None => Ok(None),
        Some(text) => from_text::<ThreadConversationRecord>(&text)
            .map(Some)
            .map_err(|_| ConversationRecordReadError::Decode),
    }
}
