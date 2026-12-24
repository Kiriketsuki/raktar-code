use std::io::Read;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

const CHILD_FLAG: &str = "--panic-child";
const RARE_WORD: &str = "ZQ7SERVERPANIC500";
const PANIC_PREFIX: &str = "cut prefix ";
const CHILD_WAIT_TIMEOUT: Duration = Duration::from_secs(20);
const POLL_INTERVAL: Duration = Duration::from_millis(10);

fn main() {
    if std::env::args().nth(1).as_deref() == Some(CHILD_FLAG) {
        run_child();
        return;
    }
    b56_500_server_panic_line_cuts_quoted_text_without_standard_output();
}

fn run_child() {
    if raktar_server::logging::init().is_err() {
        std::process::exit(2);
    }
    raktar_server::logging::install_panic_hook();
    panic!("{PANIC_PREFIX}\"{RARE_WORD}\" tail");
}

fn run_parent() {
    let executable = std::env::current_exe().expect("current test executable");
    let mut child = Command::new(executable)
        .arg(CHILD_FLAG)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn panic child");
    let mut stderr = child.stderr.take().expect("stderr pipe");
    let reader = thread::spawn(move || {
        let mut text = String::new();
        let _ = stderr.read_to_string(&mut text);
        text
    });
    let status = wait_child(&mut child, CHILD_WAIT_TIMEOUT);
    let stderr = reader.join().expect("join stderr reader");
    assert!(!status.success(), "panic child must end by panic");
    assert!(!stderr.contains(RARE_WORD), "quoted text leaked: {stderr}");
    assert!(
        !stderr.contains("panicked at"),
        "standard text leaked: {stderr}"
    );
    let logs = parse_logs(&stderr);
    assert_eq!(logs.len(), 1, "expected one panic line: {stderr}");
    let log = &logs[0];
    assert!(log.get("timestamp").is_some(), "missing timestamp: {log}");
    assert_eq!(log["component"], "server");
    assert_eq!(log["event"], "server_panic");
    let location = log["location"].as_str().expect("panic location");
    assert!(location.contains("server_panic.rs"), "{location}");
    let text = log["text"].as_str().expect("panic text");
    assert!(text.starts_with(PANIC_PREFIX), "{text}");
    assert!(!text.contains(RARE_WORD), "{text}");
}

fn wait_child(child: &mut Child, timeout: Duration) -> ExitStatus {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(status) = child.try_wait().expect("wait panic child") {
            return status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("panic child did not end within the bound");
        }
        thread::sleep(POLL_INTERVAL);
    }
}

fn parse_logs(stderr: &str) -> Vec<Value> {
    stderr
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str::<Value>(line).expect("panic log line JSON"))
        .collect()
}

fn b56_500_server_panic_line_cuts_quoted_text_without_standard_output() {
    run_parent();
}
