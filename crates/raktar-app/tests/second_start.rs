use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use raktar_app::second_start::{self, StartGuard, StartOutcome};

const POLL_INTERVAL: Duration = Duration::from_millis(10);
const WAIT_LIMIT: Duration = Duration::from_secs(10);
const LATE_WAIT_LIMIT: Duration = Duration::from_secs(25);
const HUNG_PORT: u16 = 45678;
const APP_PID_FILE: &str = "app-instance.pid";
const SERVER_LOCK_FILE: &str = "state-home.lock";
const OWNER_RECORD_FILE: &str = "owner-runtime.json";
static NEXT_ID: AtomicU64 = AtomicU64::new(0);

struct TempFolder {
    path: PathBuf,
}

impl TempFolder {
    fn new(name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-second-start-{name}-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temp folder");
        Self { path }
    }
}

impl Drop for TempFolder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

struct TestChild {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<String>,
}

impl TestChild {
    fn spawn(home: &Path, role: &str) -> Self {
        Self::spawn_with_token(home, role, None)
    }

    fn spawn_with_token(home: &Path, role: &str, token: Option<&str>) -> Self {
        let executable = std::env::current_exe().expect("current test executable");
        let mut command = Command::new(executable);
        command
            .arg("--child")
            .arg(role)
            .arg(home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        if let Some(value) = token {
            command.env("XDG_ACTIVATION_TOKEN", value);
        } else {
            command.env_remove("XDG_ACTIVATION_TOKEN");
        }
        let mut child = command.spawn().expect("spawn test child");
        let stdout = child.stdout.take().expect("child stdout pipe");
        let stdin = child.stdin.take();
        let (sender, lines) = mpsc::channel();
        thread::spawn(move || {
            let reader = BufReader::new(stdout);
            for line in reader.lines() {
                let Ok(line) = line else {
                    break;
                };
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        Self {
            child,
            stdin,
            lines,
        }
    }

    fn pid(&self) -> u32 {
        self.child.id()
    }

    fn read_line(&mut self, timeout: Duration) -> String {
        self.lines.recv_timeout(timeout).unwrap_or_default()
    }

    fn send_line(&mut self, line: &str) {
        if let Some(stdin) = self.stdin.as_mut() {
            let _ = writeln!(stdin, "{line}");
            let _ = stdin.flush();
        }
    }

    fn wait_exit(&mut self, timeout: Duration) -> ExitStatus {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(status) = self.child.try_wait().expect("try wait child") {
                return status;
            }
            if Instant::now() >= deadline {
                let _ = self.child.kill();
                let _ = self.child.wait();
                panic!("child did not end within the bound");
            }
            thread::sleep(POLL_INTERVAL);
        }
    }

    fn kill_now(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for TestChild {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() == Some("--child") {
        let role = args.next().unwrap_or_default();
        let home = args.next().unwrap_or_default();
        run_child(&role, PathBuf::from(home));
        return;
    }
    run_tests();
}

fn run_child(role: &str, home: PathBuf) {
    match role {
        "responder" => run_responder(home),
        "token-responder" => run_token_responder(home),
        "hung" => run_hung(home),
        "closing" => run_closing(home),
        "start" => run_start(home),
        _ => std::process::exit(2),
    }
}

fn run_responder(home: PathBuf) {
    let guard = first_guard(&home);
    print_line("first");
    serve_requests(guard);
    wait_for_stdin_end();
}

fn run_token_responder(home: PathBuf) {
    let mut guard = first_guard(&home);
    print_line("first");
    let deadline = Instant::now() + WAIT_LIMIT;
    while Instant::now() < deadline {
        if let Some(token) = guard.poll_show_request_with_token() {
            match token {
                Some(tok) if tok.as_str() == "test-wayland-token-750" => {
                    print_line("token:matched");
                }
                Some(_) => print_line("token:wrong"),
                None => print_line("token:none"),
            }
            break;
        }
        thread::sleep(POLL_INTERVAL);
    }
    wait_for_stdin_end();
}

fn run_start(home: PathBuf) {
    match second_start::check_start(&home) {
        StartOutcome::First(guard) => {
            print_line("first");
            serve_requests(guard);
            wait_for_stdin_end();
        }
        StartOutcome::Second => print_line("second"),
        StartOutcome::TimedOut(message) => print_line(&format!("timeout:{message}")),
        StartOutcome::Failed(message) => print_line(&format!("failed:{message}")),
    }
}

fn run_hung(home: PathBuf) {
    let _guard = first_guard(&home);
    let _server_lock = lock_server(&home);
    write_owner(&home, std::process::id(), HUNG_PORT);
    print_line("hung");
    wait_for_stdin_end();
}

fn run_closing(home: PathBuf) {
    let guard = first_guard(&home);
    let server_lock = lock_server(&home);
    print_line("closing");
    wait_for_stdin_line();
    drop(guard);
    print_line("app-released");
    wait_for_stdin_line();
    drop(server_lock);
    print_line("server-released");
    wait_for_stdin_end();
}

fn first_guard(home: &Path) -> StartGuard {
    match second_start::check_start(home) {
        StartOutcome::First(guard) => guard,
        StartOutcome::Second => std::process::exit(3),
        StartOutcome::TimedOut(_) => std::process::exit(4),
        StartOutcome::Failed(_) => std::process::exit(5),
    }
}

fn serve_requests(mut guard: StartGuard) {
    thread::spawn(move || {
        loop {
            let _ = guard.poll_show_request();
            thread::sleep(POLL_INTERVAL);
        }
    });
}

fn lock_server(home: &Path) -> File {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(home.join(SERVER_LOCK_FILE))
        .expect("open server lock");
    file.try_lock().expect("lock server file");
    file
}

fn write_owner(home: &Path, process_id: u32, port: u16) {
    let record = serde_json::json!({
        "process_id": process_id,
        "port": port,
        "start_time": 0,
    });
    fs::write(
        home.join(OWNER_RECORD_FILE),
        serde_json::to_vec(&record).expect("owner record JSON"),
    )
    .expect("write owner record");
}

fn wait_for_stdin_line() {
    let mut line = String::new();
    let _ = std::io::stdin().read_line(&mut line);
}

fn wait_for_stdin_end() {
    let mut line = String::new();
    loop {
        line.clear();
        match std::io::stdin().read_line(&mut line) {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
    }
}

fn print_line(line: &str) {
    let mut stdout = std::io::stdout();
    let _ = writeln!(stdout, "{line}");
    let _ = stdout.flush();
}

fn run_tests() {
    b57_second_start_answers_and_exits();
    b57_second_start_passes_and_clears_activation_token();
    b57_b58_two_starts_at_same_moment_leave_one_first();
    b57_start_after_forced_end_opens();
    b58_closing_app_frees_both_locks_in_time();
    b58_hung_app_shows_error_after_deadline();
}

fn b57_second_start_passes_and_clears_activation_token() {
    let home = TempFolder::new("token-pass");
    let mut first = TestChild::spawn(&home.path, "token-responder");
    assert_eq!(first.read_line(WAIT_LIMIT), "first");
    let mut second =
        TestChild::spawn_with_token(&home.path, "start", Some("test-wayland-token-750"));
    assert_eq!(second.read_line(WAIT_LIMIT), "second");
    assert!(second.wait_exit(WAIT_LIMIT).success());
    let expected = if cfg!(target_os = "linux") {
        "token:matched"
    } else {
        "token:none"
    };
    assert_eq!(first.read_line(WAIT_LIMIT), expected);
    assert_no_token_files(&home.path);
}

fn b57_second_start_answers_and_exits() {
    let home = TempFolder::new("answer");
    let mut first = TestChild::spawn(&home.path, "responder");
    assert_eq!(first.read_line(WAIT_LIMIT), "first");
    let mut second = TestChild::spawn(&home.path, "start");
    assert_eq!(second.read_line(WAIT_LIMIT), "second");
    assert!(second.wait_exit(WAIT_LIMIT).success());
}

fn b57_b58_two_starts_at_same_moment_leave_one_first() {
    let home = TempFolder::new("simultaneous");
    let mut left = TestChild::spawn(&home.path, "start");
    let mut right = TestChild::spawn(&home.path, "start");
    let mut lines = vec![left.read_line(WAIT_LIMIT), right.read_line(WAIT_LIMIT)];
    lines.sort();
    assert_eq!(lines, vec!["first".to_string(), "second".to_string()]);
}

fn b57_start_after_forced_end_opens() {
    let home = TempFolder::new("forced-end");
    let mut first = TestChild::spawn(&home.path, "responder");
    assert_eq!(first.read_line(WAIT_LIMIT), "first");
    first.kill_now();
    let mut next = TestChild::spawn(&home.path, "start");
    assert_eq!(next.read_line(WAIT_LIMIT), "first");
}

fn b58_closing_app_frees_both_locks_in_time() {
    let home = TempFolder::new("closing");
    let mut closing = TestChild::spawn(&home.path, "closing");
    assert_eq!(closing.read_line(WAIT_LIMIT), "closing");
    let mut start = TestChild::spawn(&home.path, "start");
    closing.send_line("release-app");
    assert_eq!(closing.read_line(WAIT_LIMIT), "app-released");
    assert!(wait_for_lock_pid(&home.path, start.pid(), WAIT_LIMIT));
    closing.send_line("release-server");
    assert_eq!(closing.read_line(WAIT_LIMIT), "server-released");
    assert_eq!(start.read_line(WAIT_LIMIT), "first");
}

fn b58_hung_app_shows_error_after_deadline() {
    let home = TempFolder::new("hung");
    let mut hung = TestChild::spawn(&home.path, "hung");
    assert_eq!(hung.read_line(WAIT_LIMIT), "hung");
    let hung_pid = hung.pid();
    let mut second =
        TestChild::spawn_with_token(&home.path, "start", Some("timeout-wayland-token-750"));
    let line = second.read_line(LATE_WAIT_LIMIT);
    assert!(line.starts_with("timeout:"), "got {line}");
    assert!(line.contains(&hung_pid.to_string()), "{line}");
    assert!(line.contains(&HUNG_PORT.to_string()), "{line}");
    assert!(second.wait_exit(WAIT_LIMIT).success());
    assert_no_token_files(&home.path);
}

fn assert_no_token_files(home: &Path) {
    assert!(
        fs::symlink_metadata(home.join(second_start::SHOW_TOKEN_FILE)).is_err(),
        "second-start.token must be gone"
    );
    let temp_prefix = format!("{}.", second_start::SHOW_TOKEN_FILE);
    for entry in fs::read_dir(home).expect("read home").flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        assert!(
            !name.starts_with(&temp_prefix),
            "leftover temp token file {name}"
        );
    }
}

fn wait_for_lock_pid(home: &Path, process_id: u32, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        let text = fs::read_to_string(home.join(APP_PID_FILE)).unwrap_or_default();
        if text.trim().parse::<u32>().ok() == Some(process_id) {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(POLL_INTERVAL);
    }
}
