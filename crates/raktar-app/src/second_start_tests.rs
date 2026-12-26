use std::cell::RefCell;
use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use super::{
    FIRST_APP_SHOW_POLL_INTERVAL, SECOND_START_POLL_INTERVAL, SHOW_REQUEST_FILE,
    ensure_handshake_files, first_app_poll_interval, lock_show_request_with_token,
    start_wait_poll_interval, take_request_token, with_foreground_first, write_token_to_file,
};
use crate::app_log::format_event_line;
use crate::second_start_rule::{ActivationToken, MAX_ACTIVATION_TOKEN_LEN};

static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);

struct TempHome {
    path: PathBuf,
}

impl TempHome {
    fn new(name: &str) -> Self {
        let id = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-second-start-unit-{name}-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temp home");
        ensure_handshake_files(&path).expect("create handshake files");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempHome {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[test]
fn b57_first_app_timer_uses_the_slow_value_and_start_waits_use_the_fast_value() {
    assert_eq!(first_app_poll_interval(), FIRST_APP_SHOW_POLL_INTERVAL);
    assert_eq!(start_wait_poll_interval(), SECOND_START_POLL_INTERVAL);
    assert_eq!(first_app_poll_interval(), Duration::from_millis(250));
    assert_eq!(start_wait_poll_interval(), Duration::from_millis(50));
    assert!(first_app_poll_interval() > start_wait_poll_interval());
}

#[test]
fn b57_second_start_passes_the_foreground_right_before_the_request_lock() {
    let calls = RefCell::new(Vec::new());
    let mut foreground_passed = false;
    let mut request_guard: Option<u8> = None;
    with_foreground_first(
        &mut foreground_passed,
        &mut request_guard,
        || {
            calls.borrow_mut().push("pass");
            Ok(())
        },
        || {
            calls.borrow_mut().push("lock");
            Some(1)
        },
    );
    assert_eq!(*calls.borrow(), vec!["pass", "lock"]);
    assert_eq!(request_guard, Some(1));
}

#[test]
fn b57_second_start_passes_the_foreground_right_one_time() {
    let calls = RefCell::new(Vec::new());
    let mut foreground_passed = false;
    let mut request_guard: Option<u8> = None;
    with_foreground_first(
        &mut foreground_passed,
        &mut request_guard,
        || {
            calls.borrow_mut().push("pass");
            Ok(())
        },
        || {
            calls.borrow_mut().push("lock");
            None
        },
    );
    with_foreground_first(
        &mut foreground_passed,
        &mut request_guard,
        || {
            calls.borrow_mut().push("pass-again");
            Ok(())
        },
        || {
            calls.borrow_mut().push("lock");
            Some(2)
        },
    );
    assert_eq!(*calls.borrow(), vec!["pass", "lock", "lock"]);
    assert_eq!(request_guard, Some(2));
}

#[test]
fn b57_failed_foreground_pass_does_not_stop_the_show_request() {
    let calls = RefCell::new(Vec::new());
    let mut foreground_passed = false;
    let mut request_guard: Option<u8> = None;
    with_foreground_first(
        &mut foreground_passed,
        &mut request_guard,
        || {
            calls.borrow_mut().push("pass");
            Err(String::from("no right"))
        },
        || {
            calls.borrow_mut().push("lock");
            Some(3)
        },
    );
    assert!(!foreground_passed);
    assert_eq!(request_guard, Some(3));
    with_foreground_first(
        &mut foreground_passed,
        &mut request_guard,
        || {
            calls.borrow_mut().push("pass-again");
            Ok(())
        },
        || {
            calls.borrow_mut().push("lock-again");
            Some(4)
        },
    );
    assert_eq!(*calls.borrow(), vec!["pass", "lock"]);
    assert_eq!(request_guard, Some(3));
}

#[test]
fn b57_retries_the_foreground_pass_until_it_succeeds_before_the_lock() {
    let calls = RefCell::new(Vec::new());
    let mut foreground_passed = false;
    let mut request_guard: Option<u8> = None;
    with_foreground_first(
        &mut foreground_passed,
        &mut request_guard,
        || {
            calls.borrow_mut().push("pass");
            Err(String::from("no pid"))
        },
        || {
            calls.borrow_mut().push("lock");
            None
        },
    );
    assert!(!foreground_passed);
    assert_eq!(request_guard, None);
    with_foreground_first(
        &mut foreground_passed,
        &mut request_guard,
        || {
            calls.borrow_mut().push("pass");
            Ok(())
        },
        || {
            calls.borrow_mut().push("lock");
            Some(5)
        },
    );
    assert!(foreground_passed);
    assert_eq!(request_guard, Some(5));
    assert_eq!(*calls.borrow(), vec!["pass", "lock", "pass", "lock"]);
}

#[test]
fn b57_request_file_round_trips_and_clears_valid_token() {
    let home = TempHome::new("token-valid");
    let secret = "launcher-token-abc-123";
    let token = ActivationToken::parse(secret).expect("valid token");
    let request_path = home.path().join(SHOW_REQUEST_FILE);
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .open(&request_path)
        .expect("open request file");
    write_token_to_file(&mut file, &token).expect("write token");
    drop(file);

    let read_back = take_request_token(home.path()).expect("token read back");
    assert_eq!(read_back.as_str(), secret);
    let after = fs::read(&request_path).expect("read cleared file");
    assert!(after.is_empty(), "token must be cleared after use");
    assert!(take_request_token(home.path()).is_none());
}

#[test]
fn b57_request_file_without_token_or_with_broken_token_returns_none_and_clears() {
    let home = TempHome::new("token-bad");
    let request_path = home.path().join(SHOW_REQUEST_FILE);
    assert!(take_request_token(home.path()).is_none());

    for broken in [
        b"bad\0token".as_slice(),
        b"bad token".as_slice(),
        b"bad\ntoken".as_slice(),
        b"bad\rtoken".as_slice(),
        "badé".as_bytes(),
        &vec![b'x'; MAX_ACTIVATION_TOKEN_LEN + 1],
    ] {
        fs::write(&request_path, broken).expect("write broken bytes");
        assert!(take_request_token(home.path()).is_none());
        let after = fs::read(&request_path).expect("read cleared broken file");
        assert!(after.is_empty(), "broken token bytes must be cleared");
    }
}

#[test]
fn b57_lock_show_request_with_token_writes_and_locks() {
    let home = TempHome::new("token-lock");
    let token = ActivationToken::parse("lock-token-750").expect("valid token");
    let guard = lock_show_request_with_token(home.path(), Some(&token)).expect("locked request");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(home.path().join(SHOW_REQUEST_FILE))
            .expect("request metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
        let taken = take_request_token(home.path()).expect("take token while locked");
        assert_eq!(taken.as_str(), "lock-token-750");
        assert!(
            fs::read(home.path().join(SHOW_REQUEST_FILE))
                .expect("cleared file")
                .is_empty()
        );
    }
    drop(guard);
}

#[test]
fn b57_activation_token_never_appears_in_debug_or_log_line() {
    let secret = "secret-wayland-token-998877";
    let token = ActivationToken::parse(secret).expect("valid token");
    let debug = format!("{token:?}");
    let show_line = format_event_line("second_start_show", &[("token", "present")]);
    let activate_line = format_event_line("second_start_wayland_activate", &[("result", "sent")]);
    assert!(!debug.contains(secret));
    assert!(!show_line.contains(secret));
    assert!(!activate_line.contains(secret));
    assert!(activate_line.contains("result=sent"));
}
