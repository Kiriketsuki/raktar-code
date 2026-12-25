use std::fs;
use std::future::Future;
use std::io;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use futures::io::{AsyncRead, AsyncWriteExt};
use raktar_host::{HostEvent, OutputStream, ProcessId, StartProcess};
use tokio::sync::mpsc;
use tracing_subscriber::fmt::MakeWriter;

use super::routes::{
    CLOSED_ROUTE_LIMIT, DROP_NO_ROUTE, DROP_NORMAL_END, DROP_ROUTE_CLOSED,
    EVENT_HOST_EVENT_DROPPED, PENDING_EVENT_LIMIT, Routes, StartGuard, begin_shutdown, close_route,
    lock_routes, remove_route, route_event,
};
use super::{HostLinkTasks, HostOutputReader, HostProcess, spawn_host_link};

const START_TASK_STOP_GRACE_MS: u64 = 0;
const PID_FILE_WAIT: Duration = Duration::from_secs(2);
const REAP_LIMIT: Duration = Duration::from_secs(10);
const POLL_INTERVAL: Duration = Duration::from_millis(20);
const SHUTDOWN_LIMIT: Duration = Duration::from_secs(2);
const LOST_EVENT_WAIT: Duration = Duration::from_secs(5);
const CLOSED_CAP_OVERFLOW: u64 = 5;
const INITIALIZE_REQUEST_LINE: &str =
    "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{\"protocolVersion\":1}}\n";

static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);

#[derive(Clone)]
struct CaptureWriter {
    buffer: Arc<Mutex<Vec<u8>>>,
}

impl<'a> MakeWriter<'a> for CaptureWriter {
    type Writer = CaptureWriter;

    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

impl io::Write for CaptureWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        match self.buffer.lock() {
            Ok(mut buffer) => buffer.extend_from_slice(bytes),
            Err(poisoned) => poisoned.into_inner().extend_from_slice(bytes),
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn build_log_subscriber(
    buffer: Arc<Mutex<Vec<u8>>>,
    max_level: tracing::Level,
) -> impl tracing::Subscriber {
    tracing_subscriber::fmt()
        .json()
        .flatten_event(true)
        .with_current_span(false)
        .with_span_list(false)
        .with_target(false)
        .with_ansi(false)
        .with_max_level(max_level)
        .with_writer(CaptureWriter { buffer })
        .finish()
}

fn read_captured_logs(buffer: &Arc<Mutex<Vec<u8>>>) -> String {
    let bytes = match buffer.lock() {
        Ok(buffer) => buffer.clone(),
        Err(poisoned) => poisoned.into_inner().clone(),
    };
    String::from_utf8_lossy(&bytes).into_owned()
}

fn capture_logs_at(max_level: tracing::Level, f: impl FnOnce()) -> String {
    let buffer = Arc::new(Mutex::new(Vec::new()));
    let subscriber = build_log_subscriber(Arc::clone(&buffer), max_level);
    tracing::subscriber::with_default(subscriber, f);
    read_captured_logs(&buffer)
}

fn capture_logs(f: impl FnOnce()) -> String {
    capture_logs_at(tracing::Level::INFO, f)
}

async fn wait_for_log_match(
    buffer: &Arc<Mutex<Vec<u8>>>,
    first: &str,
    second: &str,
    limit: Duration,
) -> bool {
    let deadline = tokio::time::Instant::now() + limit;
    loop {
        let logs = read_captured_logs(buffer);
        if logs.contains(first) && logs.contains(second) {
            return true;
        }
        if tokio::time::Instant::now() >= deadline {
            return false;
        }
        tokio::time::sleep(POLL_INTERVAL).await;
    }
}

fn output_event(process_id: ProcessId, bytes: Vec<u8>) -> HostEvent {
    HostEvent::Output {
        process_id,
        stream: OutputStream::StandardOutput,
        bytes,
    }
}

fn temp_pid_file() -> (String, PathBuf) {
    let id = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
    let name = format!("raktar-host-link-{}-{id}.pid", std::process::id());
    let path = std::env::temp_dir().join(&name);
    (name, path)
}

fn fake_agent_path() -> PathBuf {
    if let Some(path) = std::env::var_os("RAKTAR_FAKE_AGENT_BIN") {
        return PathBuf::from(path);
    }
    let current = std::env::current_exe().expect("current exe");
    let name = if cfg!(windows) {
        "raktar-fake-agent.exe"
    } else {
        "raktar-fake-agent"
    };
    let mut folder = current.parent();
    while let Some(ancestor) = folder {
        let candidate = ancestor.join(name);
        if candidate.is_file() {
            return candidate;
        }
        folder = ancestor.parent();
    }
    panic!("raktar-fake-agent binary was not found");
}

#[cfg(windows)]
fn processes_with_marker(marker: &str) -> Vec<u32> {
    let script = format!(
        "Get-CimInstance Win32_Process | Where-Object {{ $_.ProcessId -ne $PID -and $_.CommandLine -like '*{marker}*' }} | ForEach-Object {{ $_.ProcessId }}"
    );
    let output = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .output();
    let Ok(output) = output else {
        return Vec::new();
    };
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| line.trim().parse::<u32>().ok())
        .collect()
}

#[cfg(not(windows))]
fn processes_with_marker(marker: &str) -> Vec<u32> {
    let Ok(output) = Command::new("ps").args(["-eo", "pid=,args="]).output() else {
        return Vec::new();
    };
    let mut pids = Vec::new();
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        let mut parts = line.trim_start().splitn(2, char::is_whitespace);
        let Some(pid_text) = parts.next() else {
            continue;
        };
        let Some(arguments) = parts.next() else {
            continue;
        };
        let Ok(pid) = pid_text.parse::<u32>() else {
            continue;
        };
        if arguments.contains(marker) {
            pids.push(pid);
        }
    }
    pids
}

#[cfg(windows)]
fn process_alive(pid: u32) -> bool {
    let filter = format!("PID eq {pid}");
    let output = Command::new("tasklist.exe")
        .args(["/FI", &filter, "/NH", "/FO", "CSV"])
        .stdin(Stdio::null())
        .output();
    let Ok(output) = output else {
        return false;
    };
    String::from_utf8_lossy(&output.stdout).contains(&format!("\"{pid}\""))
}

#[cfg(not(windows))]
fn process_alive(pid: u32) -> bool {
    let pid_text = pid.to_string();
    Command::new("kill")
        .args(["-0", &pid_text])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

#[cfg(windows)]
fn kill_pid(pid: u32) {
    let pid_text = pid.to_string();
    let _ = Command::new("taskkill.exe")
        .args(["/PID", &pid_text, "/T", "/F"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

#[cfg(not(windows))]
fn kill_pid(pid: u32) {
    let pid_text = pid.to_string();
    let _ = Command::new("kill")
        .args(["-KILL", &pid_text])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

async fn wait_for_pid_file(path: &Path, limit: Duration) -> Option<u32> {
    let deadline = tokio::time::Instant::now() + limit;
    loop {
        if let Ok(text) = fs::read_to_string(path)
            && let Ok(pid) = text.trim().parse::<u32>()
        {
            return Some(pid);
        }
        if tokio::time::Instant::now() >= deadline {
            return None;
        }
        tokio::time::sleep(POLL_INTERVAL).await;
    }
}

async fn wait_until_not_alive(pid: u32) -> bool {
    let deadline = tokio::time::Instant::now() + REAP_LIMIT;
    loop {
        if !process_alive(pid) {
            return true;
        }
        if tokio::time::Instant::now() >= deadline {
            return false;
        }
        tokio::time::sleep(POLL_INTERVAL).await;
    }
}

async fn shutdown_host_link(tasks: HostLinkTasks) {
    let HostLinkTasks {
        links,
        router_join,
        host_join,
    } = tasks;
    drop(links);
    let _ = tokio::time::timeout(SHUTDOWN_LIMIT, router_join).await;
    let _ = tokio::time::timeout(SHUTDOWN_LIMIT, host_join).await;
}

#[tokio::test]
async fn dropped_start_call_leaves_no_process() {
    let (marker, pid_file) = temp_pid_file();
    let request = StartProcess {
        program: fake_agent_path().to_string_lossy().into_owned(),
        arguments: vec![
            "--pid-file".to_string(),
            pid_file.to_string_lossy().into_owned(),
        ],
        environment: Vec::new(),
        remove_environment: Vec::new(),
        working_folder: std::env::temp_dir().to_string_lossy().into_owned(),
    };
    let tasks = spawn_host_link();
    let mut start = Box::pin(HostProcess::start(
        &tasks.links,
        request,
        START_TASK_STOP_GRACE_MS,
    ));
    let mut cx = Context::from_waker(Waker::noop());
    assert!(start.as_mut().poll(&mut cx).is_pending());
    drop(start);
    let stayed = match wait_for_pid_file(&pid_file, PID_FILE_WAIT).await {
        Some(pid) => {
            let gone = wait_until_not_alive(pid).await;
            if !gone {
                kill_pid(pid);
            }
            !gone
        }
        None => {
            let remaining = processes_with_marker(&marker);
            for pid in &remaining {
                kill_pid(*pid);
            }
            !remaining.is_empty()
        }
    };
    let _ = fs::remove_file(&pid_file);
    shutdown_host_link(tasks).await;
    assert!(!stayed, "a process stayed after the dropped start");
}

fn send_exited_then_three_outputs(sender: &mpsc::UnboundedSender<HostEvent>) {
    let process_id = ProcessId(1);
    for event in [
        HostEvent::Exited {
            process_id,
            exit_code: Some(0),
        },
        output_event(process_id, b"first\n".to_vec()),
        output_event(process_id, b"second\n".to_vec()),
        output_event(process_id, b"third\n".to_vec()),
    ] {
        if sender.send(event).is_err() {
            panic!("send event");
        }
    }
}

fn read_ordered_bytes(reader: HostOutputReader) -> Vec<u8> {
    let mut reader = reader;
    let mut buf = [0u8; 4];
    let mut cx = Context::from_waker(Waker::noop());
    let mut collected = Vec::new();
    loop {
        match Pin::new(&mut reader).poll_read(&mut cx, &mut buf) {
            Poll::Ready(Ok(0)) => break,
            Poll::Ready(Ok(count)) => collected.extend_from_slice(&buf[..count]),
            other => panic!("unexpected poll: {other:?}"),
        }
    }
    collected
}

#[test]
fn ready_check_read_keeps_three_output_events_after_exited_in_order() {
    let (sender, receiver) = mpsc::unbounded_channel();
    send_exited_then_three_outputs(&sender);
    let collected = read_ordered_bytes(HostOutputReader::new(receiver));
    assert_eq!(collected, b"first\nsecond\nthird\n");
}

#[test]
fn pending_event_overflow_drops_events_with_a_warning_and_no_value() {
    let routes = Routes::default();
    let process_id = ProcessId(7);
    let _start = StartGuard::begin(&routes);
    {
        let mut inner = lock_routes(&routes);
        let buffered = inner.pending.entry(process_id).or_default();
        for _ in 0..PENDING_EVENT_LIMIT {
            buffered.push(output_event(process_id, b"kept".to_vec()));
        }
    }
    let secret = "SECRET_PENDING_VALUE";
    let logs = capture_logs(|| {
        route_event(
            &routes,
            output_event(process_id, secret.as_bytes().to_vec()),
        );
        route_event(
            &routes,
            output_event(process_id, secret.as_bytes().to_vec()),
        );
    });
    assert_eq!(logs.matches(EVENT_HOST_EVENT_DROPPED).count(), 2);
    assert!(logs.contains("pending-event-limit"));
    assert!(!logs.contains(secret));
    let inner = lock_routes(&routes);
    assert_eq!(
        inner.pending.get(&process_id).map(Vec::len),
        Some(PENDING_EVENT_LIMIT)
    );
}

#[test]
fn event_with_no_route_and_no_start_in_flight_clears_waiting_map_and_logs_no_value() {
    let routes = Routes::default();
    let process_id = ProcessId(1);
    let other = ProcessId(2);
    {
        let mut inner = lock_routes(&routes);
        inner
            .pending
            .insert(other, vec![output_event(other, b"stale\n".to_vec())]);
    }
    remove_route(&routes, process_id);
    let secret = "SECRET_LATE_VALUE";
    let logs = capture_logs(|| {
        route_event(
            &routes,
            output_event(process_id, secret.as_bytes().to_vec()),
        );
    });
    assert_eq!(logs.matches(EVENT_HOST_EVENT_DROPPED).count(), 1);
    assert!(logs.contains(DROP_NO_ROUTE));
    assert!(!logs.contains(secret));
    let inner = lock_routes(&routes);
    assert!(inner.active.is_empty());
    assert!(inner.pending.is_empty());
}

#[test]
fn second_agent_start_and_end_while_first_registers_keeps_first_output() {
    let routes = Routes::default();
    let first_id = ProcessId(1);
    let second_id = ProcessId(2);
    let first_start = StartGuard::begin(&routes);
    let second_start = StartGuard::begin(&routes);
    let (second_sender, mut second_receiver) = mpsc::unbounded_channel();
    second_start.register(second_id, second_sender);
    route_event(&routes, output_event(second_id, b"second\n".to_vec()));
    assert_eq!(
        second_receiver.try_recv().ok(),
        Some(output_event(second_id, b"second\n".to_vec()))
    );
    remove_route(&routes, second_id);
    route_event(&routes, output_event(first_id, b"first\n".to_vec()));
    let (first_sender, mut first_receiver) = mpsc::unbounded_channel();
    first_start.register(first_id, first_sender);
    assert_eq!(
        first_receiver.try_recv().ok(),
        Some(output_event(first_id, b"first\n".to_vec()))
    );
}

#[test]
fn lost_event_when_route_closes_while_process_runs_still_logs_warning() {
    let routes = Routes::default();
    let process_id = ProcessId(11);
    let start = StartGuard::begin(&routes);
    let (sender, receiver) = mpsc::unbounded_channel();
    start.register(process_id, sender);
    drop(receiver);
    let secret = "SECRET_LOST_ROUTE_VALUE";
    let logs = capture_logs(|| {
        route_event(
            &routes,
            output_event(process_id, secret.as_bytes().to_vec()),
        );
    });
    assert_eq!(logs.matches(EVENT_HOST_EVENT_DROPPED).count(), 1);
    assert!(logs.contains("\"level\":\"WARN\""));
    assert!(logs.contains(DROP_ROUTE_CLOSED));
    assert!(!logs.contains(secret));
}

#[test]
fn closed_route_drops_late_events_at_debug_level_and_caps_history() {
    let routes = Routes::default();
    let process_id = ProcessId(1);
    let start = StartGuard::begin(&routes);
    let (sender, _receiver) = mpsc::unbounded_channel();
    start.register(process_id, sender);
    close_route(&routes, process_id);
    let secret = "SECRET_CLOSED_VALUE";
    let info_logs = capture_logs(|| {
        route_event(
            &routes,
            output_event(process_id, secret.as_bytes().to_vec()),
        );
        route_event(
            &routes,
            HostEvent::Exited {
                process_id,
                exit_code: Some(0),
            },
        );
    });
    assert!(info_logs.is_empty());
    let debug_logs = capture_logs_at(tracing::Level::DEBUG, || {
        route_event(
            &routes,
            output_event(process_id, secret.as_bytes().to_vec()),
        );
    });
    assert_eq!(debug_logs.matches(EVENT_HOST_EVENT_DROPPED).count(), 1);
    assert!(debug_logs.contains("\"level\":\"DEBUG\""));
    assert!(debug_logs.contains(DROP_NORMAL_END));
    assert!(!debug_logs.contains(secret));
    let total = CLOSED_ROUTE_LIMIT as u64 + CLOSED_CAP_OVERFLOW;
    for id in 2..=total {
        close_route(&routes, ProcessId(id));
    }
    let inner = lock_routes(&routes);
    assert_eq!(inner.closed.len(), CLOSED_ROUTE_LIMIT);
    assert_eq!(inner.closed_order.len(), CLOSED_ROUTE_LIMIT);
}

#[test]
fn host_shutdown_drops_late_events_at_debug_level() {
    let routes = Routes::default();
    let process_id = ProcessId(9);
    let start = StartGuard::begin(&routes);
    let (sender, receiver) = mpsc::unbounded_channel();
    start.register(process_id, sender);
    begin_shutdown(&routes);
    drop(receiver);
    let info_logs = capture_logs(|| {
        route_event(&routes, output_event(process_id, b"late\n".to_vec()));
    });
    assert!(info_logs.is_empty());
    let debug_logs = capture_logs_at(tracing::Level::DEBUG, || {
        route_event(&routes, output_event(process_id, b"late\n".to_vec()));
    });
    assert_eq!(debug_logs.matches(EVENT_HOST_EVENT_DROPPED).count(), 1);
    assert!(debug_logs.contains("\"level\":\"DEBUG\""));
    assert!(debug_logs.contains(DROP_NORMAL_END));
}

#[tokio::test]
async fn real_process_lost_output_while_running_still_logs_warning() {
    let buffer = Arc::new(Mutex::new(Vec::new()));
    let subscriber = build_log_subscriber(Arc::clone(&buffer), tracing::Level::INFO);
    let _guard = tracing::subscriber::set_default(subscriber);
    let request = StartProcess {
        program: fake_agent_path().to_string_lossy().into_owned(),
        arguments: Vec::new(),
        environment: Vec::new(),
        remove_environment: Vec::new(),
        working_folder: std::env::temp_dir().to_string_lossy().into_owned(),
    };
    let tasks = spawn_host_link();
    let mut process = HostProcess::start(&tasks.links, request, START_TASK_STOP_GRACE_MS)
        .await
        .expect("start fake agent");
    let (mut writer, reader) = process.take_io().expect("take io");
    drop(reader);
    writer
        .write_all(INITIALIZE_REQUEST_LINE.as_bytes())
        .await
        .expect("write initialize request");
    let saw_warning = wait_for_log_match(
        &buffer,
        EVENT_HOST_EVENT_DROPPED,
        DROP_ROUTE_CLOSED,
        LOST_EVENT_WAIT,
    )
    .await;
    let logs_before_stop = read_captured_logs(&buffer);
    let warnings_before_stop = logs_before_stop.matches(EVENT_HOST_EVENT_DROPPED).count();
    process.stop().await;
    shutdown_host_link(tasks).await;
    let logs_after_stop = read_captured_logs(&buffer);
    assert!(saw_warning, "lost output while running must log a warning");
    assert!(logs_before_stop.contains("\"level\":\"WARN\""));
    assert_eq!(
        logs_after_stop.matches(EVENT_HOST_EVENT_DROPPED).count(),
        warnings_before_stop,
        "normal process stop must not add drop warnings: {logs_after_stop}"
    );
}

#[test]
fn standard_error_events_are_dropped_without_queuing_or_warning() {
    let routes = Routes::default();
    let process_id = ProcessId(42);
    let stderr_event = |bytes: &[u8]| HostEvent::Output {
        process_id,
        stream: OutputStream::StandardError,
        bytes: bytes.to_vec(),
    };
    let logs = capture_logs_at(tracing::Level::DEBUG, || {
        let start = StartGuard::begin(&routes);
        route_event(&routes, stderr_event(b"early stderr"));
        drop(start);
        route_event(&routes, stderr_event(b"late stderr"));
    });
    assert!(logs.is_empty());
    let inner = lock_routes(&routes);
    assert!(inner.active.is_empty());
    assert!(inner.pending.is_empty());
}
