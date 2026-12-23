//! Thread command errors at the server boundary.

use raktar_core::ThreadError;

use super::types::Rejection;
use super::{CORE_REJECTION_TAG, DEFAULT_REJECTION_MESSAGE};

const INVALID_REQUEST_TAG: &str = "invalid-request";
const INVALID_REQUEST_MESSAGE: &str = "thread input is outside its limit";
const UNKNOWN_PROJECT_TAG: &str = "unknown-project";
const UNKNOWN_PROJECT_MESSAGE: &str = "the project was not found";
const THREAD_EXISTS_TAG: &str = "thread-exists";
const THREAD_EXISTS_MESSAGE: &str = "the thread id already exists";
const UNKNOWN_THREAD_TAG: &str = "unknown-thread";
const UNKNOWN_THREAD_MESSAGE: &str = "the thread was not found";
const UNKNOWN_PROVIDER_TAG: &str = "unknown-provider";
const UNKNOWN_PROVIDER_MESSAGE: &str = "the configured provider is not known";
const PROVIDER_DISABLED_TAG: &str = "provider-disabled";
const PROVIDER_DISABLED_MESSAGE: &str = "the configured provider is disabled";

pub(super) fn rejection_for_thread_error(error: &ThreadError) -> Rejection {
    match error {
        ThreadError::InvalidId
        | ThreadError::InvalidTitle { .. }
        | ThreadError::InvalidModel { .. }
        | ThreadError::InvalidProvider
        | ThreadError::InvalidPermissionMode
        | ThreadError::InvalidWorkStyle => {
            Rejection::new(INVALID_REQUEST_TAG, INVALID_REQUEST_MESSAGE)
        }
        ThreadError::ProjectNotFound => {
            Rejection::new(UNKNOWN_PROJECT_TAG, UNKNOWN_PROJECT_MESSAGE)
        }
        ThreadError::ThreadExists => Rejection::new(THREAD_EXISTS_TAG, THREAD_EXISTS_MESSAGE),
        ThreadError::ThreadNotFound => Rejection::new(UNKNOWN_THREAD_TAG, UNKNOWN_THREAD_MESSAGE),
        ThreadError::ProviderUnknown => {
            Rejection::new(UNKNOWN_PROVIDER_TAG, UNKNOWN_PROVIDER_MESSAGE)
        }
        ThreadError::ProviderDisabled => {
            Rejection::new(PROVIDER_DISABLED_TAG, PROVIDER_DISABLED_MESSAGE)
        }
        ThreadError::MalformedEventPayload | ThreadError::Message(_) => {
            Rejection::new(CORE_REJECTION_TAG, DEFAULT_REJECTION_MESSAGE)
        }
    }
}

pub(super) fn rejection_from_tag(tag: &str) -> Option<Rejection> {
    match tag {
        INVALID_REQUEST_TAG => Some(Rejection::new(INVALID_REQUEST_TAG, INVALID_REQUEST_MESSAGE)),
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
        _ => None,
    }
}
