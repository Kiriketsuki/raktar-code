//! Pure rules for a second app start of spec 08 B57, B58 and A31.

use std::fmt;
use std::time::Duration;

/// Spec 08 B58: the start of the app waits at most this long for a closing or hung app.
pub const SECOND_START_WAIT: Duration = Duration::from_secs(15);
/// Spec 08 B57: the interval of the running app poll for a second start.
pub const FIRST_APP_SHOW_POLL_INTERVAL: Duration = Duration::from_millis(250);
/// Spec 08 B57, B58: the interval of the short second start lock polls.
pub const SECOND_START_POLL_INTERVAL: Duration = Duration::from_millis(50);
pub const OWNED_HOME_MESSAGE: &str = "another live server owns the state home";
pub const MIN_ACTIVATION_TOKEN_LEN: usize = 1;
pub const MAX_ACTIVATION_TOKEN_LEN: usize = 256;
#[cfg(target_os = "linux")]
pub const MAX_ACTIVATION_TOKEN_READ_BYTES: usize = MAX_ACTIVATION_TOKEN_LEN + 1;
const MIN_ACTIVATION_TOKEN_BYTE: u8 = b'!';
const MAX_ACTIVATION_TOKEN_BYTE: u8 = b'~';
const REDACTED_TOKEN_DEBUG: &str = "ActivationToken([redacted])";

#[derive(Clone, PartialEq, Eq)]
pub struct ActivationToken(String);

impl ActivationToken {
    /// Validate and wrap one activation token of 1 to 256 printable non-space ASCII bytes.
    pub fn parse(raw: &str) -> Option<Self> {
        is_valid_activation_token(raw).then(|| Self(raw.to_string()))
    }

    /// Validate and wrap raw bytes read from the second-start request file.
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        let text = std::str::from_utf8(bytes).ok()?;
        Self::parse(text)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for ActivationToken {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(REDACTED_TOKEN_DEBUG)
    }
}

/// Accept 1 to 256 printable non-space ASCII bytes only, rejecting NUL, spaces and line ends.
pub fn is_valid_activation_token(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    (MIN_ACTIVATION_TOKEN_LEN..=MAX_ACTIVATION_TOKEN_LEN).contains(&bytes.len())
        && bytes
            .iter()
            .all(|byte| (MIN_ACTIVATION_TOKEN_BYTE..=MAX_ACTIVATION_TOKEN_BYTE).contains(byte))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartDecision {
    StartFirst,
    Wait,
    ExitSecond,
    ShowError,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StartObservation {
    pub app_lock_held: bool,
    pub show_answered: bool,
    pub server_lock_held: bool,
    pub deadline_passed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OwnerDetails {
    pub process_id: u32,
    pub port: u16,
}

pub fn decide_start(observation: StartObservation) -> StartDecision {
    if observation.app_lock_held {
        if observation.show_answered {
            StartDecision::ExitSecond
        } else if observation.deadline_passed {
            StartDecision::ShowError
        } else {
            StartDecision::Wait
        }
    } else if observation.server_lock_held {
        if observation.deadline_passed {
            StartDecision::ShowError
        } else {
            StartDecision::Wait
        }
    } else {
        StartDecision::StartFirst
    }
}

pub fn owned_home_error_message(owner: Option<&OwnerDetails>, server_live: bool) -> String {
    match (server_live, owner) {
        (true, Some(details)) => format!(
            "{OWNED_HOME_MESSAGE}: process {}, port {}",
            details.process_id, details.port
        ),
        _ => OWNED_HOME_MESSAGE.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ActivationToken, FIRST_APP_SHOW_POLL_INTERVAL, MAX_ACTIVATION_TOKEN_LEN,
        OWNED_HOME_MESSAGE, OwnerDetails, SECOND_START_POLL_INTERVAL, SECOND_START_WAIT,
        StartDecision, StartObservation, decide_start, is_valid_activation_token,
        owned_home_error_message,
    };
    use std::time::Duration;

    fn observation(
        app_lock_held: bool,
        show_answered: bool,
        server_lock_held: bool,
        deadline_passed: bool,
    ) -> StartObservation {
        StartObservation {
            app_lock_held,
            show_answered,
            server_lock_held,
            deadline_passed,
        }
    }

    #[test]
    fn b57_running_app_answer_ends_the_second_start() {
        assert_eq!(
            decide_start(observation(true, true, true, false)),
            StartDecision::ExitSecond
        );
    }

    #[test]
    fn b57_b58_two_starts_at_the_same_moment_leave_one_first_and_one_second() {
        assert_eq!(
            decide_start(observation(false, false, false, false)),
            StartDecision::StartFirst
        );
        assert_eq!(
            decide_start(observation(true, false, true, false)),
            StartDecision::Wait
        );
        assert_eq!(
            decide_start(observation(true, true, true, false)),
            StartDecision::ExitSecond
        );
    }

    #[test]
    fn b58_closing_app_frees_both_locks_in_time() {
        assert_eq!(
            decide_start(observation(true, false, true, false)),
            StartDecision::Wait
        );
        assert_eq!(
            decide_start(observation(false, false, true, false)),
            StartDecision::Wait
        );
        assert_eq!(
            decide_start(observation(false, false, false, false)),
            StartDecision::StartFirst
        );
        assert_eq!(
            decide_start(observation(false, false, true, true)),
            StartDecision::ShowError
        );
    }

    #[test]
    fn b58_hung_app_without_answer_shows_error_after_the_deadline() {
        assert_eq!(
            decide_start(observation(true, false, true, false)),
            StartDecision::Wait
        );
        assert_eq!(
            decide_start(observation(true, false, true, true)),
            StartDecision::ShowError
        );
    }

    #[test]
    fn b58_wait_limit_and_poll_interval_are_named_values() {
        assert_eq!(SECOND_START_WAIT, Duration::from_secs(15));
        assert_eq!(SECOND_START_POLL_INTERVAL, Duration::from_millis(50));
        assert!(SECOND_START_POLL_INTERVAL < SECOND_START_WAIT);
    }

    #[test]
    fn b57_first_app_show_poll_is_slower_than_the_start_wait_and_stays_named() {
        assert_eq!(FIRST_APP_SHOW_POLL_INTERVAL, Duration::from_millis(250));
        assert!(FIRST_APP_SHOW_POLL_INTERVAL < SECOND_START_WAIT);
        assert!(FIRST_APP_SHOW_POLL_INTERVAL > SECOND_START_POLL_INTERVAL);
    }

    #[test]
    fn e1_a29_owner_error_names_owner_only_when_the_server_is_live() {
        let owner = OwnerDetails {
            process_id: 4321,
            port: 34567,
        };
        let live = owned_home_error_message(Some(&owner), true);
        assert!(live.contains("4321"));
        assert!(live.contains("34567"));
        let dead = owned_home_error_message(Some(&owner), false);
        assert_eq!(dead, OWNED_HOME_MESSAGE);
        assert!(!dead.contains("4321"));
        let missing = owned_home_error_message(None, true);
        assert_eq!(missing, OWNED_HOME_MESSAGE);
    }

    #[test]
    fn b57_activation_token_rule_rejects_bad_lengths_and_bytes() {
        assert!(!is_valid_activation_token(""));
        assert!(is_valid_activation_token("t"));
        let max_token = "a".repeat(MAX_ACTIVATION_TOKEN_LEN);
        assert!(is_valid_activation_token(&max_token));
        let too_long = "a".repeat(MAX_ACTIVATION_TOKEN_LEN + 1);
        assert!(!is_valid_activation_token(&too_long));
        assert!(!is_valid_activation_token("tok\0en"));
        assert!(!is_valid_activation_token("tok en"));
        assert!(!is_valid_activation_token("token\n"));
        assert!(!is_valid_activation_token("token\r"));
        assert!(!is_valid_activation_token("token\t"));
        assert!(!is_valid_activation_token("token\x7f"));
        assert!(!is_valid_activation_token("tokené"));
        assert!(!is_valid_activation_token("token中"));
        assert!(ActivationToken::from_bytes(b"valid-token_123").is_some());
        assert!(ActivationToken::from_bytes(b"\xff\xfe").is_none());
        assert!(ActivationToken::from_bytes(b"bad\0byte").is_none());
    }

    #[test]
    fn b57_activation_token_debug_never_shows_the_secret_value() {
        let secret = "wayland-token-secret-750";
        let token = ActivationToken::parse(secret).expect("valid token");
        let debug = format!("{token:?}");
        assert!(!debug.contains(secret), "debug leaked token: {debug}");
    }
}
