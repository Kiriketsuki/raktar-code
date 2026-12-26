//! Unit tests for the console window event listener model, self-test verdict and CLI checks.

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::model::{
    CONSOLE_CLASS_NAME, ConsoleMeta, ConsoleSighting, EVENT_CREATE_VISIBLE, EVENT_SHOW,
    TERMINAL_CLASS_NAME, VisibleConsole, WatcherTracker, filter_sightings, format_handle,
    is_console_class, parse_handle, parse_handle_list, parse_sightings_log,
    verify_self_test_result,
};
use crate::{EXIT_FAILED, EXIT_OK, run_cli};

fn console_meta(pid: u32, title: &str) -> ConsoleMeta {
    ConsoleMeta {
        pid,
        class_name: CONSOLE_CLASS_NAME.to_string(),
        title: title.to_string(),
    }
}

fn temp_file_path(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    std::env::temp_dir().join(format!(
        "raktar-console-watch-{label}-{}-{nanos}.txt",
        std::process::id()
    ))
}

#[test]
fn console_class_names_match_classic_and_terminal() {
    assert!(is_console_class(CONSOLE_CLASS_NAME));
    assert!(is_console_class(TERMINAL_CLASS_NAME));
    assert!(!is_console_class("Chrome_WidgetWin_1"));
    assert!(!is_console_class(""));
}

#[test]
fn short_flash_closed_before_show_lookup_still_records_sighting() {
    let mut tracker = WatcherTracker::new(BTreeSet::new());
    let hwnd = 0x1020_u64;
    let at_create = tracker.on_create(hwnd, false, console_meta(4242, "cmd.exe"));
    assert!(at_create.is_none());
    let at_show = tracker
        .on_show(hwnd, None)
        .expect("cached create metadata must catch short flash");
    assert_eq!(at_show.event, EVENT_SHOW);
    assert_eq!(at_show.hwnd, hwnd);
    assert_eq!(at_show.pid, 4242);
    assert_eq!(at_show.class_name, CONSOLE_CLASS_NAME);
    assert_eq!(tracker.sightings().len(), 1);
}

#[test]
fn hidden_console_without_show_is_not_a_sighting() {
    let mut tracker = WatcherTracker::new(BTreeSet::new());
    let at_create = tracker.on_create(0x2000, false, console_meta(77, "hidden"));
    assert!(at_create.is_none());
    assert!(tracker.sightings().is_empty());
}

#[test]
fn visible_create_followed_by_show_deduplicates_handle() {
    let mut tracker = WatcherTracker::new(BTreeSet::new());
    let first = tracker
        .on_create(0x3000, true, console_meta(100, "flash"))
        .expect("visible create must record sighting");
    assert_eq!(first.event, EVENT_CREATE_VISIBLE);
    let second = tracker.on_show(0x3000, Some(console_meta(100, "flash")));
    assert!(second.is_none());
    assert_eq!(tracker.sightings().len(), 1);
}

#[test]
fn baseline_console_windows_are_ignored() {
    let baseline = BTreeSet::from([0x4000_u64]);
    let mut tracker = WatcherTracker::new(baseline);
    assert_eq!(tracker.baseline_count(), 1);
    assert!(
        tracker
            .on_show(0x4000, Some(console_meta(50, "runner")))
            .is_none()
    );
    assert!(tracker.sightings().is_empty());
}

#[test]
fn sighting_and_visible_console_formatting_round_trip() {
    let sighting = ConsoleSighting {
        event: EVENT_SHOW.to_string(),
        hwnd: 0x0abc,
        pid: 9876,
        class_name: TERMINAL_CLASS_NAME.to_string(),
        title: "Windows PowerShell".to_string(),
    };
    let line = sighting.format_line();
    let parsed = ConsoleSighting::parse_line(&line).expect("parse sighting");
    assert_eq!(parsed, sighting);
    let empty_title = ConsoleSighting {
        title: String::new(),
        ..sighting
    };
    let parsed_empty =
        ConsoleSighting::parse_line(&empty_title.format_line()).expect("parse empty title");
    assert_eq!(parsed_empty, empty_title);
    assert_eq!(format_handle(0x0abc), "0xabc");
    assert_eq!(parse_handle("0xabc").expect("hex"), 0x0abc);
    assert_eq!(parse_handle("2748").expect("dec"), 2748);

    let visible = VisibleConsole {
        hwnd: 0x1234,
        meta: console_meta(55, "raktar.exe"),
    };
    assert_eq!(
        visible.format_line(),
        "hwnd=0x1234 pid=55 class=ConsoleWindowClass title=raktar.exe"
    );
}

#[test]
fn filter_sightings_excludes_only_ignored_debug_handles() {
    let debug_app = ConsoleSighting {
        event: EVENT_SHOW.to_string(),
        hwnd: 0x1111,
        pid: 10,
        class_name: CONSOLE_CLASS_NAME.to_string(),
        title: "raktar.exe".to_string(),
    };
    let child_flash = ConsoleSighting {
        event: EVENT_SHOW.to_string(),
        hwnd: 0x2222,
        pid: 20,
        class_name: CONSOLE_CLASS_NAME.to_string(),
        title: "git.exe".to_string(),
    };
    let ignored = parse_handle_list("0x1111\n").expect("parse handle list");
    let unexpected = filter_sightings(&[debug_app, child_flash.clone()], &ignored);
    assert_eq!(unexpected, vec![child_flash]);
}

#[test]
fn self_test_verdict_requires_exit_one_empty_stderr_and_valid_sighting() {
    let valid_stdout =
        "console_sightings=1\nevent=show hwnd=0x99 pid=12 class=ConsoleWindowClass title=flash\n";
    let verdict = verify_self_test_result(1, valid_stdout, "").expect("valid self-test");
    assert_eq!(verdict.sightings_count, 1);
    assert_eq!(verdict.first.hwnd, 0x99);

    assert!(verify_self_test_result(0, "console_sightings=0\n", "").is_err());
    assert!(verify_self_test_result(2, "", "unknown flag: --bad\n").is_err());
    assert!(verify_self_test_result(1, "", "check_log_error=could not read file\n").is_err());
    assert!(verify_self_test_result(1, valid_stdout, "warning on stderr\n").is_err());
    assert!(verify_self_test_result(1, "console_sightings=1\nnot-a-sighting\n", "").is_err());
    assert!(
        verify_self_test_result(
            1,
            "console_sightings=2\nevent=show hwnd=0x1 pid=2 class=ConsoleWindowClass title=x\n",
            ""
        )
        .is_err()
    );
}

#[test]
fn cli_check_log_fails_on_sighting_and_passes_when_ignored() {
    let log_path = temp_file_path("sightings");
    let ignore_path = temp_file_path("ignore");
    let sighting = ConsoleSighting {
        event: EVENT_SHOW.to_string(),
        hwnd: 0x5555,
        pid: 3030,
        class_name: CONSOLE_CLASS_NAME.to_string(),
        title: "short flash".to_string(),
    };
    fs::write(&log_path, format!("{}\n", sighting.format_line())).expect("write log");
    let parsed = parse_sightings_log(&fs::read_to_string(&log_path).expect("read")).expect("parse");
    assert_eq!(parsed.len(), 1);

    let fail_args = vec![
        "check-log".to_string(),
        "--log-file".to_string(),
        log_path.display().to_string(),
    ];
    assert_eq!(run_cli(&fail_args), EXIT_FAILED);

    fs::write(&ignore_path, "0x5555\n").expect("write ignore");
    let pass_args = vec![
        "check-log".to_string(),
        "--log-file".to_string(),
        log_path.display().to_string(),
        "--ignore-handles-file".to_string(),
        ignore_path.display().to_string(),
    ];
    assert_eq!(run_cli(&pass_args), EXIT_OK);

    let _ = fs::remove_file(&log_path);
    let _ = fs::remove_file(&ignore_path);
}

#[test]
fn cli_verify_self_test_rejects_stderr_and_accepts_valid_sighting() {
    let stdout_path = temp_file_path("stdout");
    let stderr_path = temp_file_path("stderr");
    let line = "event=show hwnd=0x5555 pid=3030 class=ConsoleWindowClass title=short flash";
    fs::write(&stdout_path, format!("console_sightings=1\n{line}\n")).expect("write stdout");
    fs::write(&stderr_path, "").expect("write stderr");
    let verify_args = vec![
        "verify-self-test".to_string(),
        "--exit-code".to_string(),
        "1".to_string(),
        "--stdout-file".to_string(),
        stdout_path.display().to_string(),
        "--stderr-file".to_string(),
        stderr_path.display().to_string(),
    ];
    assert_eq!(run_cli(&verify_args), EXIT_OK);

    fs::write(&stderr_path, "check_log_error=io failure\n").expect("write stderr err");
    assert_eq!(run_cli(&verify_args), EXIT_FAILED);

    let _ = fs::remove_file(&stdout_path);
    let _ = fs::remove_file(&stderr_path);
}
