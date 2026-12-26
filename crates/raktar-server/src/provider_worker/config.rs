use std::sync::Arc;
use std::time::Duration;

use crate::timestamp::{Clock, SystemClock};

/// Spec 05 B81 and E3: limit of each startup call.
pub const STARTUP_CALL_TIMEOUT: Duration = Duration::from_secs(90);
/// Spec 05 E5: limit of a stop confirmation.
pub const STOP_CONFIRMATION_TIMEOUT: Duration = Duration::from_secs(10);
/// Spec 05 B105: limit of ACP session/close on an orderly close.
pub const ORDERLY_CLOSE_TIMEOUT: Duration = Duration::from_secs(10);
/// Spec 05 B103 and B108: host stop grace before force.
pub const STOP_GRACE_MS: u64 = 5_000;
/// Owner note of PR 218 and spec 06 B16: limit of executable resolve.
pub const EXECUTABLE_RESOLVE_TIMEOUT: Duration = Duration::from_secs(60);
/// Owner note of PR 237: limit of a blocking connection close.
pub const CONNECTION_CLOSE_TIMEOUT: Duration = Duration::from_secs(5);
/// Spec 05 A10 and B197: bound for delivering a cancelled approval before stopping the agent.
pub const PENDING_CANCEL_DELIVERY_TIMEOUT: Duration = Duration::from_millis(500);
/// Spec 05 B132: limit of the error message of a prompt error.
pub const PROMPT_ERROR_MESSAGE_MAX_CHARS: usize = 4_096;
/// Spec 13 B45: limit of the wait for the provider worker on an emergency stop.
pub const EMERGENCY_STOP_WAIT: Duration = Duration::from_secs(10);
/// Spec 05 B132: limit of the error code of a prompt error.
pub const PROMPT_ERROR_CODE_MAX_CHARS: usize = 128;
/// Spec 05 B132: fixed message for an empty prompt error message.
pub const PROMPT_ERROR_EMPTY_MESSAGE: &str = "The turn failed.";
/// Spec 05 B130 and B131: mark in place of a removed secret or unreadable URL.
pub const SECRET_MARK: &str = "[redacted]";
/// Spec 05 B130: mark for a web address that cannot be read.
pub const UNREADABLE_URL_MARK: &str = "[unreadable-url]";
/// Base delay before retrying a provider input whose commit failed.
pub const PROVIDER_INPUT_RETRY_BASE_DELAY: Duration = Duration::from_millis(50);
/// Maximum delay between retries of a provider input whose commit failed.
pub const PROVIDER_INPUT_RETRY_MAX_DELAY: Duration = Duration::from_millis(250);
/// Maximum attempts to save a newly opened conversation record.
pub const CONVERSATION_RECORD_MAX_ATTEMPTS: usize = 5;

#[derive(Clone)]
pub struct ProviderWorkerConfig {
    pub clock: Arc<dyn Clock>,
    pub startup_timeout: Duration,
    pub stop_confirmation_timeout: Duration,
    pub close_session_timeout: Duration,
    pub stop_grace_ms: u64,
    pub resolve_timeout: Duration,
    pub emergency_stop_wait: Duration,
    #[cfg(feature = "test-support")]
    pub deny_all_operations: bool,
}

impl Default for ProviderWorkerConfig {
    fn default() -> Self {
        Self {
            clock: Arc::new(SystemClock),
            startup_timeout: STARTUP_CALL_TIMEOUT,
            stop_confirmation_timeout: STOP_CONFIRMATION_TIMEOUT,
            close_session_timeout: ORDERLY_CLOSE_TIMEOUT,
            stop_grace_ms: STOP_GRACE_MS,
            resolve_timeout: EXECUTABLE_RESOLVE_TIMEOUT,
            emergency_stop_wait: EMERGENCY_STOP_WAIT,
            #[cfg(feature = "test-support")]
            deny_all_operations: false,
        }
    }
}
