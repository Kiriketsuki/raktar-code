use std::fmt;
use std::time::{SystemTime, UNIX_EPOCH};

use raktar_launch::{STARTUP_WINDOW_SECONDS, verify_startup_token};

/// In-memory server runtime state that step 2 will need for local access.
pub struct RuntimeState {
    startup_secret: Option<String>,
}

impl RuntimeState {
    pub fn new(startup_secret: String) -> Self {
        Self {
            startup_secret: Some(startup_secret),
        }
    }

    pub fn without_startup_secret() -> Self {
        Self {
            startup_secret: None,
        }
    }

    /// Check a token that a client presents for a local access session.
    /// Step 2 calls this check when a client presents the startup token (spec 01 B22, E11).
    pub fn verify_presented_token(&self, token: &str, clock: SystemTime) -> bool {
        let Some(secret) = self.startup_secret.as_deref() else {
            return false;
        };
        let Some(window_number) = startup_window_number(clock) else {
            return false;
        };
        verify_startup_token(secret, token, window_number)
    }
}

impl fmt::Debug for RuntimeState {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let secret = if self.startup_secret.is_some() {
            "<redacted>"
        } else {
            "<none>"
        };
        formatter
            .debug_struct("RuntimeState")
            .field("startup_secret", &secret)
            .finish()
    }
}

fn startup_window_number(clock: SystemTime) -> Option<u64> {
    clock
        .duration_since(UNIX_EPOCH)
        .ok()
        .map(|elapsed| elapsed.as_secs() / STARTUP_WINDOW_SECONDS)
}
