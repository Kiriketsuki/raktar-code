use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

const CHILD_FLAG: &str = "--crash-child";
const PANIC_PREFIX: &str = "main thread crash";
const RUNS: usize = 20;
const CHILD_WAIT_TIMEOUT: Duration = Duration::from_secs(20);
const START_WAIT_TIMEOUT: Duration = Duration::from_secs(5);
const FILE_WAIT_TIMEOUT: Duration = Duration::from_secs(2);
const POLL_INTERVAL: Duration = Duration::from_millis(10);

fn main() {
    if std::env::args().nth(1).as_deref() == Some(CHILD_FLAG) {
        run_child();
        return;
    }
    b56_500_main_thread_panic_line_stands_in_app_log_after_process_end();
}

fn run_child() {
    let Some(home) = std::env::args().nth(2) else {
        return;
    };
    let state_home = PathBuf::from(home);
    let logs = raktar_app::app_log::log_folder(&state_home);
    raktar_app::app_log_writer::start_app_log(&state_home);
    wait_for_first_line(&logs, START_WAIT_TIMEOUT);
    raktar_app::app_log_writer::install_panic_hook();
    panic!("{PANIC_PREFIX}");
}

fn run_parent() {
    let root = temp_root();
    for index in 0..RUNS {
        let state_home = root.join(format!("run-{index}"));
        fs::create_dir_all(&state_home).expect("create state home");
        run_once(&state_home);
    }
    let _ = fs::remove_dir_all(root);
}

fn run_once(state_home: &Path) {
    let executable = std::env::current_exe().expect("current test executable");
    // The test checks the panic log line, not a stack trace that loads debug symbols.
    let mut child = Command::new(executable)
        .arg(CHILD_FLAG)
        .arg(state_home)
        .env("RUST_BACKTRACE", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn crash child");
    let status = wait_child(&mut child, CHILD_WAIT_TIMEOUT);
    assert!(!status.success(), "crash child must end by panic");
    let logs = raktar_app::app_log::log_folder(state_home);
    let content = wait_for_panic_line(&logs, FILE_WAIT_TIMEOUT);
    assert_panic_line(&content);
}

fn temp_root() -> PathBuf {
    let folder = std::env::temp_dir().join(format!("raktar-app-crash-line-{}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).expect("create temp root");
    folder
}

fn wait_child(child: &mut Child, timeout: Duration) -> ExitStatus {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(status) = child.try_wait().expect("wait crash child") {
            return status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("crash child did not end within the bound");
        }
        thread::sleep(POLL_INTERVAL);
    }
}

fn wait_for_first_line(logs: &Path, timeout: Duration) {
    let deadline = Instant::now() + timeout;
    loop {
        if has_first_line(&read_log_files(logs)) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "first log line is missing before child panic"
        );
        thread::sleep(POLL_INTERVAL);
    }
}

fn has_first_line(content: &str) -> bool {
    content
        .split_once('\n')
        .is_some_and(|(first, _)| !first.is_empty())
}

fn wait_for_panic_line(logs: &Path, timeout: Duration) -> String {
    let deadline = Instant::now() + timeout;
    loop {
        let content = read_log_files(logs);
        if content.contains("panic location=") {
            return content;
        }
        assert!(
            Instant::now() < deadline,
            "panic line is missing from the log after child exit"
        );
        thread::sleep(POLL_INTERVAL);
    }
}

fn read_log_files(logs: &Path) -> String {
    let mut content = String::new();
    let Ok(entries) = fs::read_dir(logs) else {
        return content;
    };
    for entry in entries.flatten() {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if raktar_app::app_log::is_log_file_name(&name)
            && let Ok(text) = fs::read_to_string(entry.path())
        {
            content.push_str(&text);
        }
    }
    content
}

fn assert_panic_line(content: &str) {
    let line = content
        .lines()
        .find(|line| line.contains("panic location="))
        .expect("panic line");
    let (stamp, rest) = line.split_once(' ').expect("panic line timestamp");
    let timestamp: jiff::Timestamp = stamp.parse().expect("UTC timestamp");
    assert_eq!(raktar_app::app_log::timestamp_text(&timestamp), stamp);
    assert!(rest.starts_with("panic location="), "{line}");
    assert!(rest.contains(PANIC_PREFIX), "{line}");
}

fn b56_500_main_thread_panic_line_stands_in_app_log_after_process_end() {
    run_parent();
}
