use std::time::{Duration, SystemTime, UNIX_EPOCH};

use raktar_app::startup_secret::{StartupSecret, current_window_number, is_valid_secret_shape};
use raktar_launch::{
    MIN_STARTUP_SECRET_LENGTH, STARTUP_WINDOW_SECONDS, derive_startup_token,
    validate_startup_secret,
};

#[test]
fn generated_secret_meets_the_launch_minimum() {
    let first = StartupSecret::generate().expect("first secret");
    let second = StartupSecret::generate().expect("second secret");
    assert_ne!(first.as_str(), second.as_str());
    assert!(first.as_str().chars().count() >= MIN_STARTUP_SECRET_LENGTH);
    assert!(is_valid_secret_shape(first.as_str()));
    assert!(validate_startup_secret(first.as_str()).is_ok());
    assert!(!first.as_str().chars().any(char::is_control));
    assert!(
        first
            .as_str()
            .chars()
            .all(|ch| ch.is_ascii_hexdigit() && !ch.is_ascii_uppercase())
    );
}

#[test]
fn debug_output_hides_the_secret() {
    let secret = StartupSecret::generate().expect("secret");
    let debug = format!("{secret:?}");
    assert!(!debug.contains(secret.as_str()));
    assert!(debug.contains("redacted"));
}

#[test]
fn startup_token_uses_the_secret_and_window() {
    let secret = StartupSecret::generate().expect("secret");
    let window = 987_654_u64;
    let token = secret.startup_token(window).expect("token");
    let expected = derive_startup_token(secret.as_str(), window).expect("expected token");
    assert_eq!(token, expected);
}

#[test]
fn window_number_counts_twelve_hour_windows() {
    let epoch = UNIX_EPOCH;
    assert_eq!(current_window_number(epoch).expect("epoch"), 0);
    let last_first = epoch + Duration::from_secs(STARTUP_WINDOW_SECONDS - 1);
    assert_eq!(current_window_number(last_first).expect("window 0"), 0);
    let first_second = epoch + Duration::from_secs(STARTUP_WINDOW_SECONDS);
    assert_eq!(current_window_number(first_second).expect("window 1"), 1);
    let later = epoch + Duration::from_secs(STARTUP_WINDOW_SECONDS * 3 + 17);
    assert_eq!(current_window_number(later).expect("window 3"), 3);
    let before_epoch = UNIX_EPOCH - Duration::from_secs(1);
    assert!(current_window_number(before_epoch).is_err());
}

#[test]
fn secret_shape_rejects_short_and_control_text() {
    let short = "a".repeat(MIN_STARTUP_SECRET_LENGTH - 1);
    assert!(!is_valid_secret_shape(&short));
    let exact = "a".repeat(MIN_STARTUP_SECRET_LENGTH);
    assert!(is_valid_secret_shape(&exact));
    let control = format!("{}\n", "a".repeat(MIN_STARTUP_SECRET_LENGTH));
    assert!(!is_valid_secret_shape(&control));
    assert!(SystemTime::now() > UNIX_EPOCH);
}
