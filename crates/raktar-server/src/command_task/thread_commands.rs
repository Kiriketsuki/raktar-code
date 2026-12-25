//! Thread command errors at the server boundary.

use raktar_core::{THREAD_ID_NAMESPACE, ThreadError};

use super::super::thread_parts::ThreadProjection;
use super::core_error::{
    INVALID_REQUEST_TAG, PROVIDER_DISABLED_MESSAGE, PROVIDER_DISABLED_TAG, THREAD_EXISTS_MESSAGE,
    THREAD_EXISTS_TAG, THREAD_INVALID_REQUEST_MESSAGE, UNKNOWN_PROJECT_MESSAGE,
    UNKNOWN_PROJECT_TAG, UNKNOWN_PROVIDER_MESSAGE, UNKNOWN_PROVIDER_TAG, UNKNOWN_THREAD_MESSAGE,
    UNKNOWN_THREAD_TAG, thread_error_text,
};
use super::types::{
    CommandError, CommandOutcome, CommandReply, Rejection, ThreadCreateOutcome, ThreadCreateReply,
};
use super::{RETIRE_BLOCKED_DEFAULT_MESSAGE, RETIRE_BLOCKED_TAG};

pub(super) fn rejection_for_thread_error(error: &ThreadError) -> Rejection {
    let (tag, message) = thread_error_text(error);
    Rejection::new(tag, message)
}

pub(super) fn rejection_from_tag(tag: &str) -> Option<Rejection> {
    match tag {
        INVALID_REQUEST_TAG => Some(Rejection::new(
            INVALID_REQUEST_TAG,
            THREAD_INVALID_REQUEST_MESSAGE,
        )),
        UNKNOWN_PROJECT_TAG => Some(Rejection::new(UNKNOWN_PROJECT_TAG, UNKNOWN_PROJECT_MESSAGE)),
        THREAD_EXISTS_TAG => Some(Rejection::new(THREAD_EXISTS_TAG, THREAD_EXISTS_MESSAGE)),
        UNKNOWN_THREAD_TAG => Some(Rejection::new(UNKNOWN_THREAD_TAG, UNKNOWN_THREAD_MESSAGE)),
        UNKNOWN_PROVIDER_TAG => Some(Rejection::new(
            UNKNOWN_PROVIDER_TAG,
            UNKNOWN_PROVIDER_MESSAGE,
        )),
        PROVIDER_DISABLED_TAG => Some(Rejection::new(
            PROVIDER_DISABLED_TAG,
            PROVIDER_DISABLED_MESSAGE,
        )),
        RETIRE_BLOCKED_TAG => Some(Rejection::new(
            RETIRE_BLOCKED_TAG,
            RETIRE_BLOCKED_DEFAULT_MESSAGE,
        )),
        _ => None,
    }
}

pub(super) fn thread_create_reply(reply: CommandReply) -> Result<ThreadCreateReply, CommandError> {
    let repeat = reply.repeat;
    match reply.outcome {
        CommandOutcome::Accepted {
            reply: accepted_reply,
            cursor,
        } => match *accepted_reply {
            raktar_core::Reply::ThreadCreated { thread } => {
                let position = u64::try_from(cursor).map_err(|_| CommandError::NumberRange)?;
                let thread_id = thread.thread_id.clone();
                let projection = ThreadProjection {
                    thread,
                    runs: Vec::new(),
                    attempts: Vec::new(),
                    pending_requests: Vec::new(),
                    items: Vec::new(),
                    has_older_items: false,
                    older_page_token: None,
                    position,
                    capability_report: Some(raktar_messages::CapabilityReport::acp_base()),
                };
                Ok(ThreadCreateReply {
                    outcome: ThreadCreateOutcome::Accepted {
                        thread_id,
                        projection: Box::new(projection),
                        cursor,
                    },
                    repeat,
                })
            }
            _ => Err(CommandError::UnknownStoredReply),
        },
        CommandOutcome::Rejected { rejection, cursor } => Ok(ThreadCreateReply {
            outcome: ThreadCreateOutcome::Rejected { rejection, cursor },
            repeat,
        }),
    }
}

pub(super) fn derived_thread_id(command_id: &str) -> String {
    let namespace = uuid::Uuid::from_bytes(THREAD_ID_NAMESPACE);
    uuid::Uuid::new_v5(&namespace, command_id.as_bytes()).to_string()
}
