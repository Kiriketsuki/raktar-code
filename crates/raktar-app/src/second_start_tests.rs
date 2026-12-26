use std::cell::RefCell;
use std::time::Duration;

use super::{
    FIRST_APP_SHOW_POLL_INTERVAL, SECOND_START_POLL_INTERVAL, first_app_poll_interval,
    start_wait_poll_interval, with_foreground_first,
};
use crate::app_log::format_event_line;
use crate::second_start_rule::ActivationToken;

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

#[cfg(target_os = "linux")]
mod linux_token_file_tests {
    use std::fs;
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};

    use crate::second_start::{
        SHOW_REQUEST_FILE, SHOW_TOKEN_FILE, ShowRequestState, StartOutcome, check_start,
        lock_show_request,
    };
    use crate::second_start_rule::{ActivationToken, MAX_ACTIVATION_TOKEN_LEN};
    use crate::second_start_token::{
        SHOW_TOKEN_TEMP_PREFIX, cleanup_second_process_files, remove_token_file, take_token,
        write_or_clear_token,
    };

    static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);

    struct TempHome {
        path: PathBuf,
    }

    impl TempHome {
        fn new(name: &str) -> Self {
            let id = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "raktar-second-start-token-{name}-{}-{id}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).expect("create temp home");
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
    fn b57_two_writers_one_after_another_keep_the_last_token_and_clear_on_take() {
        let home = TempHome::new("two-writers");
        let first = ActivationToken::parse("first-token-111").expect("first token");
        let second = ActivationToken::parse("second-token-222222").expect("second token");
        write_or_clear_token(home.path(), 1001, Some(&first));
        write_or_clear_token(home.path(), 1002, Some(&second));

        let token_path = home.path().join(SHOW_TOKEN_FILE);
        let mode = fs::symlink_metadata(&token_path)
            .expect("token metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
        assert!(
            !home
                .path()
                .join(format!("{SHOW_TOKEN_TEMP_PREFIX}1001"))
                .exists()
        );
        assert!(
            !home
                .path()
                .join(format!("{SHOW_TOKEN_TEMP_PREFIX}1002"))
                .exists()
        );

        let taken = take_token(home.path()).expect("take second token");
        assert_eq!(taken.as_str(), "second-token-222222");
        assert!(!token_path.exists());
        assert!(take_token(home.path()).is_none());
    }

    #[test]
    fn b57_second_start_without_token_removes_an_old_token_file() {
        let home = TempHome::new("clear-old");
        let old = ActivationToken::parse("stale-token-750").expect("old token");
        write_or_clear_token(home.path(), 2001, Some(&old));
        assert!(home.path().join(SHOW_TOKEN_FILE).exists());

        write_or_clear_token(home.path(), 2002, None);
        assert!(!home.path().join(SHOW_TOKEN_FILE).exists());
        assert!(take_token(home.path()).is_none());
    }

    #[test]
    fn b57_symlink_at_token_path_is_replaced_on_write_and_never_followed_on_read() {
        let home = TempHome::new("symlink");
        let target = home.path().join("outside-target.txt");
        fs::write(&target, b"keep-target-text").expect("write target");
        let token_path = home.path().join(SHOW_TOKEN_FILE);
        symlink(&target, &token_path).expect("create symlink");

        let token = ActivationToken::parse("safe-atomic-token").expect("valid token");
        write_or_clear_token(home.path(), 3001, Some(&token));
        assert_eq!(fs::read(&target).expect("read target"), b"keep-target-text");
        assert!(
            fs::symlink_metadata(&token_path)
                .expect("token meta")
                .file_type()
                .is_file()
        );
        assert_eq!(
            take_token(home.path()).expect("read atomic token").as_str(),
            "safe-atomic-token"
        );

        symlink(&target, &token_path).expect("recreate symlink");
        assert!(take_token(home.path()).is_none());
        assert!(fs::symlink_metadata(&token_path).is_err());
        assert_eq!(
            fs::read(&target).expect("read target after take"),
            b"keep-target-text"
        );
    }

    #[test]
    fn b57_oversize_257_byte_token_is_rejected_and_removed() {
        let home = TempHome::new("oversize");
        let token_path = home.path().join(SHOW_TOKEN_FILE);
        let oversize = vec![b'x'; MAX_ACTIVATION_TOKEN_LEN + 1];
        assert_eq!(oversize.len(), 257);
        fs::write(&token_path, &oversize).expect("write 257 bytes");
        assert!(take_token(home.path()).is_none());
        assert!(!token_path.exists());
    }

    #[test]
    fn b57_folder_at_token_path_stays_untouched_while_app_start_and_show_work() {
        let home = TempHome::new("folder-kept");
        let token_path = home.path().join(SHOW_TOKEN_FILE);
        let kept_file = token_path.join("keep.txt");
        fs::create_dir(&token_path).expect("create folder at token path");
        fs::write(&kept_file, b"keep-folder-content").expect("write inner file");

        let mut guard = match check_start(home.path()) {
            StartOutcome::First(guard) => guard,
            _ => panic!("expected first start to succeed with folder at token path"),
        };
        assert_eq!(
            fs::read(&kept_file).expect("inner file kept after app start"),
            b"keep-folder-content"
        );

        let token = ActivationToken::parse("blocked-by-folder").expect("valid token");
        write_or_clear_token(home.path(), 4001, Some(&token));
        assert!(
            !home
                .path()
                .join(format!("{SHOW_TOKEN_TEMP_PREFIX}4001"))
                .exists()
        );
        assert_eq!(
            fs::read(&kept_file).expect("inner file kept after second start write"),
            b"keep-folder-content"
        );

        let req_lock = lock_show_request(home.path()).expect("lock show request");
        assert!(home.path().join(SHOW_REQUEST_FILE).exists());
        assert_eq!(guard.poll_show_request_with_token(), Some(None));
        drop(req_lock);

        write_or_clear_token(home.path(), 4002, None);
        cleanup_second_process_files(home.path(), 4001);
        remove_token_file(home.path());
        assert!(token_path.is_dir());
        assert_eq!(
            fs::read(&kept_file).expect("inner file still intact"),
            b"keep-folder-content"
        );
    }

    #[test]
    fn b57_cleanup_and_drop_remove_token_and_temp_files_on_error_or_exit() {
        let home = TempHome::new("cleanup");
        let token_path = home.path().join(SHOW_TOKEN_FILE);
        let temp_path = home.path().join(format!("{SHOW_TOKEN_TEMP_PREFIX}5001"));
        fs::write(&token_path, b"leftover-token").expect("write token");
        fs::write(&temp_path, b"leftover-temp").expect("write temp");
        cleanup_second_process_files(home.path(), 5001);
        assert!(!token_path.exists());
        assert!(!temp_path.exists());

        fs::write(&token_path, b"drop-token").expect("write token for drop");
        fs::write(
            home.path().join(format!("{SHOW_TOKEN_TEMP_PREFIX}5002")),
            b"drop-temp",
        )
        .expect("write temp for drop");
        {
            let _state = ShowRequestState {
                state_home: home.path().to_path_buf(),
                pid: 5002,
                foreground_passed: false,
                token_prepared: true,
                token: None,
                guard: None,
            };
        }
        assert!(!token_path.exists());
        assert!(
            !home
                .path()
                .join(format!("{SHOW_TOKEN_TEMP_PREFIX}5002"))
                .exists()
        );

        fs::write(&token_path, b"startup-stale").expect("write stale");
        remove_token_file(home.path());
        assert!(!token_path.exists());
    }
}
