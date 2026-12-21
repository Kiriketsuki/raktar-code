use std::time::{Duration, SystemTime};

use raktar_launch::{STARTUP_WINDOW_SECONDS, derive_startup_token};
use raktar_server::runtime::RuntimeState;

const SECRET: &str = "test-secret";
const WINDOW: u64 = 12_345;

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
