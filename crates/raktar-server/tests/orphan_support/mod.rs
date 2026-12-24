use std::fs;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;

use crate::common::{
    MAX_START_ATTEMPTS, TempHome, WAIT_TIMEOUT, derive_token, free_loopback_port, launch_line,
    listener_bind_failed, owner_record, unique_secret,
};

const LAUNCH_FILE_NAME: &str = "launch-message.json";
const DESKTOP_PARENT_EXAMPLE: &str = "desktop_parent";

fn desktop_parent_binary() -> PathBuf {
    let server = crate::server_binary();
    let profile = server.parent().expect("server profile folder");
    let helper = profile.join("examples").join(format!(
        "{DESKTOP_PARENT_EXAMPLE}{}",
        std::env::consts::EXE_SUFFIX
    ));
    assert!(
        helper.is_file(),
        "missing desktop parent helper binary at {}",
        helper.display()
    );
    helper
}

pub fn spawn_desktop_parent(home: &TempHome) -> (Child, u32, u16, String) {
    let secret = unique_secret("orphan-secret");
    let token = derive_token(&secret);
    let mut port = free_loopback_port("127.0.0.1");
    for attempt in 1..=MAX_START_ATTEMPTS {
        match spawn_desktop_parent_once(home, attempt, port, &secret, &token) {
            Ok((child, server_pid, bound_port)) => {
                return (child, server_pid, bound_port, token);
            }
            Err(failure)
                if !failure.timed_out
                    && listener_bind_failed(&failure.lines)
                    && attempt < MAX_START_ATTEMPTS =>
            {
                port = free_loopback_port("127.0.0.1");
            }
            Err(failure) => {
                panic!(
                    "desktop parent did not report readiness: {:?}",
                    failure.lines
                );
            }
        }
    }
    unreachable!("bounded start attempts return or panic")
}

struct DesktopParentFailure {
    lines: Vec<String>,
    timed_out: bool,
}

fn spawn_desktop_parent_once(
    home: &TempHome,
    attempt: usize,
    port: u16,
    secret: &str,
    token: &str,
) -> Result<(Child, u32, u16), DesktopParentFailure> {
    let launch_file = home.path.join(format!("{LAUNCH_FILE_NAME}-{attempt}"));
    let line = launch_line(&home.path, "127.0.0.1", port, secret, token);
    fs::write(&launch_file, line).expect("write launch message");
    let child = Command::new(desktop_parent_binary())
        .arg(crate::server_binary())
        .arg(&launch_file)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn desktop parent");
    let DesktopParentReaders {
        mut child,
        receiver,
        stderr_lines,
        stderr_thread,
    } = spawn_parent_readers(child);
    let ready = receiver.recv_timeout(WAIT_TIMEOUT);
    if matches!(&ready, Ok(Ok(line)) if line.trim() == "ready") {
        return Ok(ready_desktop_parent(child, home));
    }
    let timed_out = ready.is_err();
    let _ = child.kill();
    let _ = child.wait();
    if !timed_out {
        let _ = stderr_thread.join();
    }
    let lines = stderr_lines
        .lock()
        .map(|lines| lines.clone())
        .unwrap_or_default();
    Err(DesktopParentFailure { lines, timed_out })
}

struct DesktopParentReaders {
    child: Child,
    receiver: mpsc::Receiver<std::io::Result<String>>,
    stderr_lines: Arc<Mutex<Vec<String>>>,
    stderr_thread: thread::JoinHandle<()>,
}

fn spawn_parent_readers(mut child: Child) -> DesktopParentReaders {
    let stdout = child.stdout.take().expect("parent stdout piped");
    let stderr = child.stderr.take().expect("parent stderr piped");
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let mut line = String::new();
        let result = BufReader::new(stdout).read_line(&mut line);
        let _ = sender.send(result.map(|_| line));
    });
    let stderr_lines = Arc::new(Mutex::new(Vec::new()));
    let reader_lines = Arc::clone(&stderr_lines);
    let stderr_thread = thread::spawn(move || {
        for line in BufReader::new(stderr).lines() {
            let Ok(line) = line else { break };
            if let Ok(mut lines) = reader_lines.lock() {
                lines.push(line);
            }
        }
    });
    DesktopParentReaders {
        child,
        receiver,
        stderr_lines,
        stderr_thread,
    }
}

fn ready_desktop_parent(child: Child, home: &TempHome) -> (Child, u32, u16) {
    let record = owner_record(&home.path);
    let server_pid = record["process_id"]
        .as_u64()
        .expect("owner process id")
        .try_into()
        .expect("process id fits u32");
    let port = record["port"]
        .as_u64()
        .expect("owner port")
        .try_into()
        .expect("port fits u16");
    (child, server_pid, port)
}

pub fn kill_desktop_parent(mut parent: Child) {
    parent.kill().expect("end the desktop parent by force");
    parent.wait().expect("reap the desktop parent");
}
