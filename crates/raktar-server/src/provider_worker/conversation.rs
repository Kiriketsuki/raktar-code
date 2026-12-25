//! Provider conversation records and stored native ids. Issue #503.

use raktar_messages::FailureItem;
use tokio::sync::broadcast;

use crate::store_task::StoreHandle;
use crate::thread_conversation::read_thread_conversation;

use super::data::{ConversationStatus, ProviderConversationRecord, ProviderEvent};
use super::worker::SharedState;
use super::{failure, lock_state};

const TAG_CONVERSATION_RECORD_READ_FAILED: &str = "conversation-record-read-failed";
const MSG_CONVERSATION_RECORD_READ_FAILED: &str = "The conversation record could not be read.";

pub(super) async fn read_stored_native_conversation(
    store: &StoreHandle,
    thread_id: &str,
) -> Result<Option<String>, FailureItem> {
    match read_thread_conversation(store, thread_id).await {
        Ok(record) => Ok(record.map(|record| record.native_conversation_id)),
        Err(error) => {
            tracing::warn!(
                component = crate::logging::COMPONENT,
                event = "conversation_record_read_failed",
                error_tag = error.tag(),
                message = error.message()
            );
            Err(failure(
                TAG_CONVERSATION_RECORD_READ_FAILED,
                MSG_CONVERSATION_RECORD_READ_FAILED,
            ))
        }
    }
}

pub(super) fn ensure_conversation_record(
    state: &SharedState,
    events: &broadcast::Sender<ProviderEvent>,
    thread_id: &str,
    configured_provider: &str,
    native_conversation_id: Option<String>,
) -> ProviderConversationRecord {
    let existing = {
        let state = lock_state(state);
        state
            .snapshot
            .conversations
            .iter()
            .find(|conversation| conversation.thread_id == thread_id)
            .cloned()
    };
    if let Some(mut conversation) = existing {
        if conversation.native_conversation_id.is_none()
            && let Some(native_conversation_id) = native_conversation_id
        {
            conversation.native_conversation_id = Some(native_conversation_id);
            let mut state = lock_state(state);
            if let Some(stored) = state
                .snapshot
                .conversations
                .iter_mut()
                .find(|stored| stored.id == conversation.id)
            {
                *stored = conversation.clone();
            }
            drop(state);
            if events
                .send(ProviderEvent::ConversationChanged(conversation.clone()))
                .is_err()
            {
                // No live subscriber needs this event.
            }
        }
        return conversation;
    }
    let record = ProviderConversationRecord {
        id: uuid::Uuid::new_v4().to_string(),
        thread_id: thread_id.to_string(),
        configured_provider: configured_provider.to_string(),
        worker_id: None,
        native_conversation_id,
        status: ConversationStatus::Reserved,
    };
    let mut state = lock_state(state);
    state.snapshot.conversations.push(record.clone());
    drop(state);
    if events
        .send(ProviderEvent::ConversationChanged(record.clone()))
        .is_err()
    {
        // No live subscriber needs this event.
    }
    record
}
