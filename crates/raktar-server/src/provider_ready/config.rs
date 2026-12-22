use std::sync::Arc;
use std::time::Duration;

use crate::timestamp::{Clock, SystemClock};

/// Spec 06 B16 and E5: whole ready check limit.
pub const PROVIDER_CHECK_TIMEOUT: Duration = Duration::from_secs(60);
/// Spec 06 B15: wait for a model update when zero or one model is listed.
pub const MODEL_UPDATE_WAIT_TIMEOUT: Duration = Duration::from_secs(5);
/// Spec 06 B32: periodic ready check interval.
pub const PERIODIC_CHECK_INTERVAL: Duration = Duration::from_secs(300);
/// Spec 06 B35 and E9: retry after a periodic detection failure.
pub const PERIODIC_FAILURE_RETRY_INTERVAL: Duration = Duration::from_secs(30);
/// Spec 06 B17: delete the test session within five seconds.
pub const SESSION_DELETE_LIMIT: Duration = Duration::from_secs(5);
/// Spec 06 B40: agent version bound in UTF-16 code units.
pub const AGENT_VERSION_MAX_CHARS: usize = 128;

#[derive(Clone)]
pub struct ReadyCheckConfig {
    pub clock: Arc<dyn Clock>,
    pub check_timeout: Duration,
    pub model_update_wait: Duration,
    pub periodic_interval: Duration,
    pub periodic_retry_interval: Duration,
    pub session_delete_limit: Duration,
    /// Run the start check even when no provider setting row exists yet.
    pub always_run_initial_check: bool,
}

impl Default for ReadyCheckConfig {
    fn default() -> Self {
        Self {
            clock: Arc::new(SystemClock),
            check_timeout: PROVIDER_CHECK_TIMEOUT,
            model_update_wait: MODEL_UPDATE_WAIT_TIMEOUT,
            periodic_interval: PERIODIC_CHECK_INTERVAL,
            periodic_retry_interval: PERIODIC_FAILURE_RETRY_INTERVAL,
            session_delete_limit: SESSION_DELETE_LIMIT,
            always_run_initial_check: true,
        }
    }
}
