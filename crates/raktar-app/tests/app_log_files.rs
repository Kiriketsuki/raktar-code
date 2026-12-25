//! Integration tests for spec 08 rows 08-A30-03 and 08-A30-05.
//! Child processes isolate the per-process log sink.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use raktar_app::{app_log, app_log_writer};

const TEST_MODE_ENV: &str = "RAKTAR_LOG_TEST_MODE";
const TEST_HOME_ENV: &str = "RAKTAR_LOG_TEST_HOME";
const MODE_START_FIRST: &str = "start-first";
const MODE_START_SECOND: &str = "start-second";
const MODE_ROTATE: &str = "rotate";
const FIRST_START_MARKER: &str = "first_start_marker";
const SECOND_START_MARKER: &str = "second_start_marker";
const ROTATE_FIRST_LINE: &str = "rotate_first_line";
const ROTATE_SECOND_LINE: &str = "rotate_second_line";
const ROTATE_NEWEST_MARKER: &str = "rotate_newest_marker";
const ROTATE_PAD_FIELD: &str = "pad";
const ROTATE_PAD_BYTE: u8 = b'a';
const OLD_LOG_CONTENT: &str = "old-log-entry\n";
const SEED_BASE_MILLIS: u64 = 100;
const SEED_PID: u32 = 1;
const SEED_PART: u32 = 0;
const SECOND_OLDEST_INDEX: usize = 1;
const PART_ZERO_FROM_END: usize = 2;
const ROTATION_LINE_PAYLOAD_BYTES: usize = 2_700_000;
const FIRST_START_TIMEOUT: Duration = Duration::from_secs(5);
const ROTATION_TIMEOUT: Duration = Duration::from_secs(10);
const POLL_INTERVAL: Duration = Duration::from_millis(10);
const TEST_SECOND_START: &str = "b56_a30_second_start_creates_a_second_log_file_and_keeps_first";
const TEST_ROTATION: &str = "b56_a30_log_rotation_keeps_newest_lines_and_removes_oldest_file";
const TEMP_PREFIX: &str = "raktar-app-log-files";
const EXACT_ARG: &str = "--exact";

struct TempHome {
    path: PathBuf,
}

impl TempHome {
    fn new(label: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!(
            "{TEMP_PREFIX}-{label}-{}-{nanos}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temp state home");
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
fn b56_a30_second_start_creates_a_second_log_file_and_keeps_first() {
    if let Some(mode) = env_string(TEST_MODE_ENV) {
        run_start_child(&mode);
        return;
    }
    let home = TempHome::new("two-starts");
    let logs = app_log::log_folder(home.path());
    let expected_header = expected_header_line();

    run_child(TEST_SECOND_START, MODE_START_FIRST, home.path());
    let first_names = sorted_log_names(&logs);
    assert_eq!(first_names.len(), 1);
    let first_name = first_names.first().expect("first log file").clone();
    let first_content = read_log(&logs, &first_name);
    assert_eq!(first_content.lines().next(), Some(expected_header.as_str()));
    assert!(first_content.contains(FIRST_START_MARKER));

    run_child(TEST_SECOND_START, MODE_START_SECOND, home.path());
    assert_second_start(&logs, &first_name, &first_content, &expected_header);
}

#[test]
fn b56_a30_log_rotation_keeps_newest_lines_and_removes_oldest_file() {
    if env_string(TEST_MODE_ENV).as_deref() == Some(MODE_ROTATE) {
        run_rotate_child();
        return;
    }
    let home = TempHome::new("rotate");
    let logs = app_log::log_folder(home.path());
    let seeded = seed_old_logs(&logs);
    run_child(TEST_ROTATION, MODE_ROTATE, home.path());
    assert_rotated_logs(&logs, &seeded);
}

fn run_start_child(mode: &str) {
    let marker = match mode {
        MODE_START_FIRST => FIRST_START_MARKER,
        MODE_START_SECOND => SECOND_START_MARKER,
        other => panic!("unexpected start test mode: {other}"),
    };
    let state_home = child_state_home();
    app_log_writer::start_app_log(&state_home);
    raktar_app::log_event(marker, &[]);
    wait_for_any_log_marker(
        &app_log::log_folder(&state_home),
        marker,
        FIRST_START_TIMEOUT,
    );
}

fn run_rotate_child() {
    let state_home = child_state_home();
    app_log_writer::start_app_log(&state_home);
    let payload = String::from_utf8(vec![ROTATE_PAD_BYTE; ROTATION_LINE_PAYLOAD_BYTES])
        .expect("ascii payload");
    raktar_app::log_event(ROTATE_FIRST_LINE, &[(ROTATE_PAD_FIELD, &payload)]);
    raktar_app::log_event(ROTATE_SECOND_LINE, &[(ROTATE_PAD_FIELD, &payload)]);
    raktar_app::log_event(ROTATE_NEWEST_MARKER, &[]);
    wait_for_newest_log_marker(
        &app_log::log_folder(&state_home),
        ROTATE_NEWEST_MARKER,
        ROTATION_TIMEOUT,
    );
}

fn assert_second_start(logs: &Path, first_name: &str, first_content: &str, expected_header: &str) {
    let names = sorted_log_names(logs);
    assert_eq!(names.len(), 2);
    assert!(names.iter().any(|name| name == first_name));

    let kept_first = read_log(logs, first_name);
    assert_eq!(kept_first, first_content);
    assert!(!kept_first.contains(SECOND_START_MARKER));

    let second_name = names
        .iter()
        .find(|name| name.as_str() != first_name)
        .expect("second log file");
    let second_content = read_log(logs, second_name);
    assert_eq!(second_content.lines().next(), Some(expected_header));
    assert!(second_content.contains(SECOND_START_MARKER));
    assert!(!second_content.contains(FIRST_START_MARKER));
}

fn assert_rotated_logs(logs: &Path, seeded: &[String]) {
    let names = sorted_log_names(logs);
    assert_eq!(names.len(), app_log::MAX_LOG_FILES);
    let oldest = seeded.first().expect("oldest seeded file");
    let second_oldest = seeded
        .get(SECOND_OLDEST_INDEX)
        .expect("second oldest seeded file");
    assert!(!logs.join(oldest).exists());
    assert!(logs.join(second_oldest).exists());

    let newest_name = names.last().expect("newest log file");
    let part_zero_index = names
        .len()
        .checked_sub(PART_ZERO_FROM_END)
        .expect("part zero index");
    let part_zero_name = names.get(part_zero_index).expect("part zero log file");
    assert_file_within_limit(logs, part_zero_name);
    assert_file_within_limit(logs, newest_name);

    let expected_header = expected_header_line();
    let part_zero_content = read_log(logs, part_zero_name);
    assert_eq!(
        part_zero_content.lines().next(),
        Some(expected_header.as_str())
    );
    assert!(part_zero_content.contains(ROTATE_FIRST_LINE));

    let newest_content = read_log(logs, newest_name);
    assert_eq!(
        newest_content.lines().next(),
        Some(expected_header.as_str())
    );
    assert!(newest_content.contains(ROTATE_SECOND_LINE));
    assert!(newest_content.contains(ROTATE_NEWEST_MARKER));
}

fn assert_file_within_limit(logs: &Path, name: &str) {
    let length = fs::metadata(logs.join(name)).expect("log metadata").len();
    assert!(length <= app_log::MAX_LOG_FILE_BYTES);
}

fn seed_old_logs(logs: &Path) -> Vec<String> {
    fs::create_dir_all(logs).expect("create logs folder");
    let count = app_log::MAX_LOG_FILES.saturating_sub(1);
    let mut seeded = Vec::with_capacity(count);
    for index in 0..count {
        let name = app_log::log_file_name(SEED_BASE_MILLIS + index as u64, SEED_PID, SEED_PART);
        fs::write(logs.join(&name), OLD_LOG_CONTENT).expect("write seeded log");
        seeded.push(name);
    }
    seeded
}

fn run_child(test_name: &str, mode: &str, state_home: &Path) {
    let executable = std::env::current_exe().expect("current test executable");
    let output = Command::new(executable)
        .arg(EXACT_ARG)
        .arg(test_name)
        .env(TEST_MODE_ENV, mode)
        .env(TEST_HOME_ENV, state_home)
        .stdin(Stdio::null())
        .output()
        .expect("run child test process");
    assert!(
        output.status.success(),
        "child mode {mode} failed with status {:?}: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
}

fn wait_for_any_log_marker(logs: &Path, marker: &str, timeout: Duration) {
    let needle = format!("{marker}\n");
    let deadline = Instant::now() + timeout;
    loop {
        let found = try_sorted_log_names(logs).iter().any(|name| {
            fs::read_to_string(logs.join(name))
                .map(|text| text.contains(&needle))
                .unwrap_or(false)
        });
        if found {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {marker}");
        thread::sleep(POLL_INTERVAL);
    }
}

fn wait_for_newest_log_marker(logs: &Path, marker: &str, timeout: Duration) {
    let needle = format!("{marker}\n");
    let deadline = Instant::now() + timeout;
    loop {
        let found = try_sorted_log_names(logs)
            .last()
            .and_then(|name| fs::read_to_string(logs.join(name)).ok())
            .map(|text| text.contains(&needle))
            .unwrap_or(false);
        if found {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {marker}");
        thread::sleep(POLL_INTERVAL);
    }
}

fn sorted_log_names(logs: &Path) -> Vec<String> {
    let mut names = Vec::new();
    for entry in fs::read_dir(logs).expect("read logs folder") {
        let entry = entry.expect("read log entry");
        if let Ok(name) = entry.file_name().into_string()
            && app_log::is_log_file_name(&name)
        {
            names.push(name);
        }
    }
    names.sort();
    names
}

fn try_sorted_log_names(logs: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(logs) else {
        return Vec::new();
    };
    let mut names = Vec::new();
    for entry in entries.flatten() {
        if let Ok(name) = entry.file_name().into_string()
            && app_log::is_log_file_name(&name)
        {
            names.push(name);
        }
    }
    names.sort();
    names
}

fn read_log(logs: &Path, name: &str) -> String {
    fs::read_to_string(logs.join(name)).expect("read log file")
}

fn expected_header_line() -> String {
    app_log::header_line(env!("CARGO_PKG_VERSION"), std::env::consts::OS)
}

fn child_state_home() -> PathBuf {
    PathBuf::from(std::env::var_os(TEST_HOME_ENV).expect("child state home env"))
}

fn env_string(key: &str) -> Option<String> {
    let value = std::env::var_os(key)?;
    Some(value.to_string_lossy().into_owned())
}
