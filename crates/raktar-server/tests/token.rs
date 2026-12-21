use std::time::{Duration, SystemTime};

use raktar_server::runtime::RuntimeState;
use raktar_server::token::{STARTUP_WINDOW_SECONDS, derive_startup_token, verify_startup_token};

const SECRET: &str = "test-secret";
const WINDOW: u64 = 12_345;
const EXPECTED: &str = "2fcb892719894cb7d30cc29c27b8a8e164f76cc9dca377d275b468ae63f5a158";

#[test]
fn a13_token_matches_hmac_sha256_of_the_window_number() {
    let token = derive_startup_token(SECRET, WINDOW).expect("derive token");
    assert_eq!(token, EXPECTED);
    assert_eq!(token.len(), 64);
}

#[test]
fn a13_token_accepts_current_and_adjacent_windows() {
    for window in [WINDOW - 1, WINDOW, WINDOW + 1] {
        let token = derive_startup_token(SECRET, window).expect("derive token");
        assert!(
            verify_startup_token(SECRET, &token, WINDOW),
            "window {window} must be accepted"
        );
    }
    let zero_previous = derive_startup_token(SECRET, 0).expect("derive zero");
    assert!(verify_startup_token(SECRET, &zero_previous, 0));
    assert!(verify_startup_token(SECRET, &zero_previous, 1));
}

#[test]
fn a13_token_refuses_wrong_secret_and_other_windows() {
    let token = derive_startup_token(SECRET, WINDOW).expect("derive token");
    let wrong_secret = derive_startup_token("other-secret", WINDOW).expect("derive token");
    assert!(!verify_startup_token(SECRET, &wrong_secret, WINDOW));
    assert!(!verify_startup_token("other-secret", &token, WINDOW));
    for window in [WINDOW - 2, WINDOW + 2] {
        let other = derive_startup_token(SECRET, window).expect("derive token");
        assert!(!verify_startup_token(SECRET, &other, WINDOW));
    }
    assert!(!verify_startup_token(SECRET, "", WINDOW));
    assert!(!verify_startup_token(SECRET, "not-hex", WINDOW));
    assert!(!verify_startup_token(SECRET, &token[..63], WINDOW));
    assert!(!verify_startup_token(SECRET, &format!("{token}00"), WINDOW));
}

#[test]
fn a13_token_accepts_uppercase_hex() {
    let token = derive_startup_token(SECRET, WINDOW).expect("derive token");
    assert!(verify_startup_token(SECRET, &token.to_uppercase(), WINDOW));
}

#[test]
fn a13_runtime_state_checks_presented_token_with_injected_clock() {
    let clock = SystemTime::UNIX_EPOCH + Duration::from_secs(WINDOW * STARTUP_WINDOW_SECONDS + 17);
    let state = RuntimeState::new(SECRET.to_string());
    assert!(!format!("{state:?}").contains(SECRET));
    assert!(state.verify_presented_token(
        &derive_startup_token(SECRET, WINDOW).expect("current token"),
        clock
    ));
    for window in [WINDOW - 1, WINDOW + 1] {
        let token = derive_startup_token(SECRET, window).expect("adjacent token");
        assert!(
            state.verify_presented_token(&token, clock),
            "window {window} must pass"
        );
    }
    for window in [WINDOW - 2, WINDOW + 2] {
        let token = derive_startup_token(SECRET, window).expect("far token");
        assert!(
            !state.verify_presented_token(&token, clock),
            "window {window} must fail"
        );
    }
    let wrong_secret = derive_startup_token("other-secret", WINDOW).expect("wrong secret token");
    assert!(!state.verify_presented_token(&wrong_secret, clock));
    let no_secret = RuntimeState::without_startup_secret();
    let current = derive_startup_token(SECRET, WINDOW).expect("current token");
    assert!(!no_secret.verify_presented_token(&current, clock));
}
