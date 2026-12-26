//! Quiet connection verifier for spec 02 B168 to B170 and spec 14 B3, B139 to B141.

use std::collections::BTreeSet;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use raktar_app::app_log::is_log_file_name;
use raktar_app::environment_data::{SNAPSHOT_INVALID_LOG_EVENT, UPDATE_INVALID_LOG_EVENT};

use crate::checks::find_bad_log_line;
use crate::{EXIT_CHECK_FAILED, EXIT_OK, EXIT_USAGE_ERROR};

pub const DEFAULT_QUIET_WAIT_SECONDS: u64 = 305;
pub const DEFAULT_SAMPLE_SECONDS: u64 = 5;
pub const DEFAULT_STABLE_SECONDS: u64 = 10;
const READY_WAIT_SECONDS: u64 = 30;
const READY_POLL_MILLIS: u64 = 500;
const MIN_WAIT_SECONDS: u64 = 1;
const EXPECTED_SURVIVING_WEBSOCKET_COUNT: usize = 1;
const LOOPBACK_IPV4: &str = "127.0.0.1";
const INODE_SEPARATOR: &str = "#inode:";
const SERVER_READY_MARKER: &str = "\"event\":\"server_ready\"";
const ACCESS_SESSION_OPENED_MARKER: &str = "\"event\":\"access_session_opened\"";
const APP_LOG_ERROR_MARKERS: [&str; 2] = [SNAPSHOT_INVALID_LOG_EVENT, UPDATE_INVALID_LOG_EVENT];

#[cfg(any(windows, test))]
const NETSTAT_MIN_COLS: usize = 5;
#[cfg(any(windows, test))]
const NETSTAT_COL_PROTO: usize = 0;
#[cfg(any(windows, test))]
const NETSTAT_COL_LOCAL: usize = 1;
#[cfg(any(windows, test))]
const NETSTAT_COL_REMOTE: usize = 2;
#[cfg(any(windows, test))]
const NETSTAT_COL_STATE: usize = 3;
#[cfg(any(windows, test))]
const NETSTAT_COL_PID: usize = 4;

#[cfg(any(target_os = "linux", test))]
const PROC_TCP_MIN_COLS: usize = 10;
#[cfg(any(target_os = "linux", test))]
const PROC_TCP_COL_LOCAL: usize = 1;
#[cfg(any(target_os = "linux", test))]
const PROC_TCP_COL_REMOTE: usize = 2;
#[cfg(any(target_os = "linux", test))]
const PROC_TCP_COL_STATE: usize = 3;
#[cfg(any(target_os = "linux", test))]
const PROC_TCP_COL_INODE: usize = 9;
#[cfg(any(target_os = "linux", test))]
const PROC_TCP_LOOPBACK_HEX: &str = "0100007F";
#[cfg(any(target_os = "linux", test))]
const PROC_TCP_STATE_ESTABLISHED: &str = "01";
#[cfg(any(target_os = "linux", test))]
const PROC_TCP_STATE_LISTEN: &str = "0A";

#[cfg(windows)]
const WINDOWS_CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct LoopbackSocket {
    pub client_port: u16,
    pub server_port: u16,
    pub client_inode: Option<u64>,
}

impl LoopbackSocket {
    pub fn parse(text: &str) -> Result<Self, String> {
        let trimmed = text.trim();
        let (endpoints, client_inode) = match trimmed.split_once(INODE_SEPARATOR) {
            Some((pair, raw_inode)) => {
                let inode = raw_inode
                    .parse::<u64>()
                    .map_err(|_| format!("invalid socket inode: {raw_inode}"))?;
                (pair, Some(inode))
            }
            None => (trimmed, None),
        };
        let (local, remote) = endpoints
            .split_once("->")
            .ok_or_else(|| format!("missing '->' in socket: {trimmed}"))?;
        let client_port = parse_loopback_endpoint_port(local)?;
        let server_port = parse_loopback_endpoint_port(remote)?;
        Ok(Self {
            client_port,
            server_port,
            client_inode,
        })
    }
}

fn parse_loopback_endpoint_port(endpoint: &str) -> Result<u16, String> {
    let prefix = format!("{LOOPBACK_IPV4}:");
    let port_str = endpoint
        .strip_prefix(&prefix)
        .ok_or_else(|| format!("expected loopback endpoint, got: {endpoint}"))?;
    port_str
        .parse::<u16>()
        .map_err(|_| format!("invalid port in endpoint: {endpoint}"))
}

impl fmt::Display for LoopbackSocket {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.client_inode {
            Some(inode) => write!(
                f,
                "{LOOPBACK_IPV4}:{}->{LOOPBACK_IPV4}:{}{INODE_SEPARATOR}{inode}",
                self.client_port, self.server_port
            ),
            None => write!(
                f,
                "{LOOPBACK_IPV4}:{}->{LOOPBACK_IPV4}:{}",
                self.client_port, self.server_port
            ),
        }
    }
}

/// Tracks socket-list stability before the quiet wait begins.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StableSocketWindow {
    required_stable: Duration,
    last_sockets: Option<BTreeSet<LoopbackSocket>>,
    stable_since: Option<Instant>,
}

impl StableSocketWindow {
    pub fn new(required_stable: Duration) -> Self {
        Self {
            required_stable,
            last_sockets: None,
            stable_since: None,
        }
    }

    pub fn observe(
        &mut self,
        sockets: BTreeSet<LoopbackSocket>,
        now: Instant,
    ) -> Option<BTreeSet<LoopbackSocket>> {
        if sockets.is_empty() {
            self.last_sockets = None;
            self.stable_since = None;
            return None;
        }
        if self.last_sockets.as_ref() != Some(&sockets) {
            self.last_sockets = Some(sockets);
            self.stable_since = Some(now);
            return None;
        }
        let since = self.stable_since.unwrap_or(now);
        if now.saturating_duration_since(since) >= self.required_stable {
            return Some(sockets);
        }
        None
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuietWaitTracker {
    initial: BTreeSet<LoopbackSocket>,
    surviving: BTreeSet<LoopbackSocket>,
    new_sockets: BTreeSet<LoopbackSocket>,
    samples: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuietWaitVerdict {
    pub ok: bool,
    pub reason: Option<String>,
    pub elapsed_seconds: u64,
    pub samples: usize,
    pub initial_count: usize,
    pub surviving_count: usize,
    pub new_count: usize,
    pub kept_socket: Option<LoopbackSocket>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerLogVerdict {
    pub ok: bool,
    pub reason: Option<String>,
    pub server_ready_count: usize,
    pub access_session_opened_count: usize,
    pub bad_marker: Option<String>,
}

impl QuietWaitTracker {
    pub fn start(initial_sockets: BTreeSet<LoopbackSocket>) -> Result<Self, String> {
        if initial_sockets.is_empty() {
            return Err("no established loopback socket between app and server".to_string());
        }
        Ok(Self {
            surviving: initial_sockets.clone(),
            initial: initial_sockets,
            new_sockets: BTreeSet::new(),
            samples: 1,
        })
    }

    pub fn record_sample(&mut self, current_sockets: &BTreeSet<LoopbackSocket>) {
        self.samples += 1;
        self.surviving.retain(|sock| current_sockets.contains(sock));
        for sock in current_sockets {
            if !self.initial.contains(sock) {
                self.new_sockets.insert(sock.clone());
            }
        }
    }

    pub fn finish(&self, elapsed_seconds: u64, required_seconds: u64) -> QuietWaitVerdict {
        let reason = if elapsed_seconds < required_seconds {
            Some(format!(
                "waited {elapsed_seconds}s which is below {required_seconds}s"
            ))
        } else if self.surviving.is_empty() {
            Some("initial loopback socket did not stay established across quiet wait".to_string())
        } else if !self.new_sockets.is_empty() {
            let list = format_socket_set(&self.new_sockets);
            Some(format!(
                "new loopback socket opened during quiet wait: {list}"
            ))
        } else if self.surviving.len() != EXPECTED_SURVIVING_WEBSOCKET_COUNT {
            let list = format_socket_set(&self.surviving);
            Some(format!(
                "expected {EXPECTED_SURVIVING_WEBSOCKET_COUNT} surviving websocket, saw {}: {list}",
                self.surviving.len()
            ))
        } else {
            None
        };
        let kept_socket = (self.surviving.len() == EXPECTED_SURVIVING_WEBSOCKET_COUNT)
            .then(|| self.surviving.iter().next().cloned())
            .flatten();
        QuietWaitVerdict {
            ok: reason.is_none(),
            reason,
            elapsed_seconds,
            samples: self.samples,
            initial_count: self.initial.len(),
            surviving_count: self.surviving.len(),
            new_count: self.new_sockets.len(),
            kept_socket,
        }
    }
}

pub fn format_socket_set(sockets: &BTreeSet<LoopbackSocket>) -> String {
    sockets
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(",")
}

pub fn check_kept_socket_present(
    expected: &LoopbackSocket,
    current: &BTreeSet<LoopbackSocket>,
) -> bool {
    current.contains(expected)
}

pub fn evaluate_server_logs(log_texts: &[String]) -> ServerLogVerdict {
    let mut server_ready_count = 0usize;
    let mut access_session_opened_count = 0usize;
    let mut bad_marker = None;
    for text in log_texts {
        if bad_marker.is_none()
            && let Some(hit) = find_bad_log_line(text)
        {
            bad_marker = Some(hit.marker.to_string());
        }
        for line in text.lines() {
            if line.contains(SERVER_READY_MARKER) {
                server_ready_count += 1;
            }
            if line.contains(ACCESS_SESSION_OPENED_MARKER) {
                access_session_opened_count += 1;
            }
            if bad_marker.is_none() {
                bad_marker = APP_LOG_ERROR_MARKERS
                    .iter()
                    .find(|marker| line.contains(**marker))
                    .map(|marker| (*marker).to_string());
            }
        }
    }
    let reason = if let Some(marker) = &bad_marker {
        Some(format!("server or app log contains {marker}"))
    } else if server_ready_count != 1 {
        Some(format!(
            "expected 1 server_ready event, saw {server_ready_count}"
        ))
    } else if access_session_opened_count != 1 {
        Some(format!(
            "expected 1 access_session_opened event, saw {access_session_opened_count}"
        ))
    } else {
        None
    };
    ServerLogVerdict {
        ok: reason.is_none(),
        reason,
        server_ready_count,
        access_session_opened_count,
        bad_marker,
    }
}

#[cfg(any(windows, test))]
pub fn parse_windows_netstat(
    text: &str,
    app_pid: u32,
    server_pid: u32,
) -> BTreeSet<LoopbackSocket> {
    let mut listen_ports = BTreeSet::new();
    let mut app_pairs = BTreeSet::new();
    let mut server_pairs = BTreeSet::new();
    for line in text.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < NETSTAT_MIN_COLS || !cols[NETSTAT_COL_PROTO].eq_ignore_ascii_case("TCP") {
            continue;
        }
        let Ok(pid) = cols[NETSTAT_COL_PID].parse::<u32>() else {
            continue;
        };
        let state = cols[NETSTAT_COL_STATE];
        if state.eq_ignore_ascii_case("LISTENING")
            && pid == server_pid
            && let Some(port) = parse_loopback_v4_port(cols[NETSTAT_COL_LOCAL])
        {
            listen_ports.insert(port);
        } else if state.eq_ignore_ascii_case("ESTABLISHED")
            && let (Some(local_port), Some(remote_port)) = (
                parse_loopback_v4_port(cols[NETSTAT_COL_LOCAL]),
                parse_loopback_v4_port(cols[NETSTAT_COL_REMOTE]),
            )
        {
            if pid == app_pid {
                app_pairs.insert((local_port, remote_port));
            } else if pid == server_pid {
                server_pairs.insert((local_port, remote_port));
            }
        }
    }
    app_pairs
        .into_iter()
        .filter(|&(client_port, server_port)| {
            listen_ports.contains(&server_port)
                && server_pairs.contains(&(server_port, client_port))
        })
        .map(|(client_port, server_port)| LoopbackSocket {
            client_port,
            server_port,
            client_inode: None,
        })
        .collect()
}

#[cfg(any(windows, test))]
fn parse_loopback_v4_port(endpoint: &str) -> Option<u16> {
    parse_loopback_endpoint_port(endpoint).ok()
}

#[cfg(any(target_os = "linux", test))]
pub fn parse_socket_inode_link(target: &str) -> Option<u64> {
    let rest = target.strip_prefix("socket:[")?;
    let digits = rest.strip_suffix(']')?;
    digits.parse::<u64>().ok()
}

#[cfg(any(target_os = "linux", test))]
pub fn parse_linux_proc_net_tcp(
    proc_tcp_text: &str,
    app_inodes: &BTreeSet<u64>,
    server_inodes: &BTreeSet<u64>,
) -> BTreeSet<LoopbackSocket> {
    let mut listen_ports = BTreeSet::new();
    let mut app_entries = Vec::new();
    let mut server_pairs = BTreeSet::new();
    for line in proc_tcp_text.lines().skip(1) {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < PROC_TCP_MIN_COLS {
            continue;
        }
        let state = cols[PROC_TCP_COL_STATE];
        let Ok(inode) = cols[PROC_TCP_COL_INODE].parse::<u64>() else {
            continue;
        };
        if state == PROC_TCP_STATE_LISTEN
            && server_inodes.contains(&inode)
            && let Some(port) = parse_proc_loopback_port(cols[PROC_TCP_COL_LOCAL])
        {
            listen_ports.insert(port);
        } else if state == PROC_TCP_STATE_ESTABLISHED
            && let (Some(local_port), Some(remote_port)) = (
                parse_proc_loopback_port(cols[PROC_TCP_COL_LOCAL]),
                parse_proc_loopback_port(cols[PROC_TCP_COL_REMOTE]),
            )
        {
            if app_inodes.contains(&inode) {
                app_entries.push((local_port, remote_port, inode));
            } else if server_inodes.contains(&inode) {
                server_pairs.insert((local_port, remote_port));
            }
        }
    }
    app_entries
        .into_iter()
        .filter(|&(client_port, server_port, _)| {
            listen_ports.contains(&server_port)
                && server_pairs.contains(&(server_port, client_port))
        })
        .map(|(client_port, server_port, inode)| LoopbackSocket {
            client_port,
            server_port,
            client_inode: Some(inode),
        })
        .collect()
}

#[cfg(any(target_os = "linux", test))]
fn parse_proc_loopback_port(hex_endpoint: &str) -> Option<u16> {
    let (addr_hex, port_hex) = hex_endpoint.split_once(':')?;
    if !addr_hex.eq_ignore_ascii_case(PROC_TCP_LOOPBACK_HEX) {
        return None;
    }
    u16::from_str_radix(port_hex, 16).ok()
}

pub(crate) struct QuietWaitConfig {
    pub app_pid: u32,
    pub server_pid: u32,
    pub wait_seconds: u64,
    pub sample_seconds: u64,
    pub stable_seconds: u64,
    pub log_dir: PathBuf,
    pub report_file: Option<PathBuf>,
    pub kept_socket_file: Option<PathBuf>,
}

pub fn run_quiet_wait(args: &[String]) -> u8 {
    let config = match parse_quiet_wait_args(args) {
        Ok(cfg) => cfg,
        Err(msg) => {
            eprintln!("{msg}");
            return EXIT_USAGE_ERROR;
        }
    };
    match execute_quiet_wait(&config) {
        Ok((line, passed)) => {
            println!("{line}");
            if passed { EXIT_OK } else { EXIT_CHECK_FAILED }
        }
        Err(err) => {
            println!("quiet_wait=FAIL reason={err}");
            EXIT_CHECK_FAILED
        }
    }
}

pub fn run_quiet_wait_kept(args: &[String]) -> u8 {
    let (app_pid, server_pid, kept_file) = match parse_quiet_wait_kept_args(args) {
        Ok(tuple) => tuple,
        Err(msg) => {
            eprintln!("{msg}");
            return EXIT_USAGE_ERROR;
        }
    };
    match verify_kept_socket(app_pid, server_pid, &kept_file) {
        Ok((line, passed)) => {
            println!("{line}");
            if passed { EXIT_OK } else { EXIT_CHECK_FAILED }
        }
        Err(err) => {
            println!("quiet_wait_kept=FAIL reason={err}");
            EXIT_CHECK_FAILED
        }
    }
}

pub(crate) fn parse_quiet_wait_args(args: &[String]) -> Result<QuietWaitConfig, String> {
    let mut app_pid = None;
    let mut server_pid = None;
    let mut wait_seconds = DEFAULT_QUIET_WAIT_SECONDS;
    let mut sample_seconds = DEFAULT_SAMPLE_SECONDS;
    let mut stable_seconds = DEFAULT_STABLE_SECONDS;
    let mut log_dir = None;
    let mut report_file = None;
    let mut kept_socket_file = None;
    let mut index = 0usize;
    while index < args.len() {
        let key = args[index].as_str();
        let val = args
            .get(index + 1)
            .ok_or_else(|| format!("missing value for {key}"))?;
        match key {
            "--app-pid" => app_pid = Some(parse_u32_flag(key, val)?),
            "--server-pid" => server_pid = Some(parse_u32_flag(key, val)?),
            "--wait-seconds" => wait_seconds = parse_positive_u64_flag(key, val)?,
            "--sample-seconds" => sample_seconds = parse_positive_u64_flag(key, val)?,
            "--stable-seconds" => stable_seconds = parse_u64_flag(key, val)?,
            "--log-dir" => log_dir = Some(PathBuf::from(val)),
            "--report-file" => report_file = Some(PathBuf::from(val)),
            "--kept-socket-file" => kept_socket_file = Some(PathBuf::from(val)),
            other => return Err(format!("unknown flag: {other}")),
        }
        index += 2;
    }
    Ok(QuietWaitConfig {
        app_pid: app_pid.ok_or_else(|| "missing --app-pid".to_string())?,
        server_pid: server_pid.ok_or_else(|| "missing --server-pid".to_string())?,
        wait_seconds,
        sample_seconds,
        stable_seconds,
        log_dir: log_dir.ok_or_else(|| "missing --log-dir".to_string())?,
        report_file,
        kept_socket_file,
    })
}

fn parse_quiet_wait_kept_args(args: &[String]) -> Result<(u32, u32, PathBuf), String> {
    let mut app_pid = None;
    let mut server_pid = None;
    let mut kept_file = None;
    let mut index = 0usize;
    while index < args.len() {
        let key = args[index].as_str();
        let val = args
            .get(index + 1)
            .ok_or_else(|| format!("missing value for {key}"))?;
        match key {
            "--app-pid" => app_pid = Some(parse_u32_flag(key, val)?),
            "--server-pid" => server_pid = Some(parse_u32_flag(key, val)?),
            "--kept-socket-file" => kept_file = Some(PathBuf::from(val)),
            other => return Err(format!("unknown flag: {other}")),
        }
        index += 2;
    }
    Ok((
        app_pid.ok_or_else(|| "missing --app-pid".to_string())?,
        server_pid.ok_or_else(|| "missing --server-pid".to_string())?,
        kept_file.ok_or_else(|| "missing --kept-socket-file".to_string())?,
    ))
}

fn parse_u32_flag(flag: &str, value: &str) -> Result<u32, String> {
    value
        .parse::<u32>()
        .map_err(|_| format!("invalid {flag}: {value}"))
}

fn parse_u64_flag(flag: &str, value: &str) -> Result<u64, String> {
    value
        .parse::<u64>()
        .map_err(|_| format!("invalid {flag}: {value}"))
}

fn parse_positive_u64_flag(flag: &str, value: &str) -> Result<u64, String> {
    let parsed = parse_u64_flag(flag, value)?;
    if parsed < MIN_WAIT_SECONDS {
        return Err(format!("{flag} must be at least {MIN_WAIT_SECONDS}"));
    }
    Ok(parsed)
}

fn execute_quiet_wait(config: &QuietWaitConfig) -> Result<(String, bool), String> {
    let initial = wait_for_stable_connection(config)?;
    let mut tracker = QuietWaitTracker::start(initial.clone())?;
    let mut trace = vec![format!(
        "t=0s stable_s={} initial_sockets={}",
        config.stable_seconds,
        format_socket_set(&initial)
    )];
    let started = Instant::now();
    let total = Duration::from_secs(config.wait_seconds);
    let step = Duration::from_secs(config.sample_seconds);
    while started.elapsed() < total {
        let remaining = total.saturating_sub(started.elapsed());
        thread::sleep(remaining.min(step));
        let current = snapshot_loopback_sockets(config.app_pid, config.server_pid)?;
        tracker.record_sample(&current);
        trace.push(format!(
            "t={}s sockets={}",
            started.elapsed().as_secs(),
            format_socket_set(&current)
        ));
    }
    let elapsed_s = started.elapsed().as_secs();
    let socket_verdict = tracker.finish(elapsed_s, config.wait_seconds);
    let log_texts = read_server_logs(&config.log_dir)?;
    let log_verdict = evaluate_server_logs(&log_texts);
    let (line, passed) = format_combined_verdict(&socket_verdict, &log_verdict);
    trace.push(line.clone());
    if let Some(report_path) = &config.report_file {
        write_text_file(report_path, &format!("{}\n", trace.join("\n")))?;
    }
    if passed
        && let (Some(kept_path), Some(kept)) =
            (&config.kept_socket_file, &socket_verdict.kept_socket)
    {
        write_text_file(kept_path, &format!("{kept}\n"))?;
    }
    Ok((line, passed))
}

fn wait_for_stable_connection(
    config: &QuietWaitConfig,
) -> Result<BTreeSet<LoopbackSocket>, String> {
    let timeout = Duration::from_secs(READY_WAIT_SECONDS + config.stable_seconds);
    let deadline = Instant::now() + timeout;
    let mut window = StableSocketWindow::new(Duration::from_secs(config.stable_seconds));
    loop {
        let sockets = snapshot_loopback_sockets(config.app_pid, config.server_pid)?;
        let logs = read_server_logs(&config.log_dir).unwrap_or_default();
        let log_verdict = evaluate_server_logs(&logs);
        let ready =
            log_verdict.server_ready_count >= 1 && log_verdict.access_session_opened_count >= 1;
        if ready && let Some(stable) = window.observe(sockets.clone(), Instant::now()) {
            return Ok(stable);
        }
        if Instant::now() >= deadline {
            return Err(format!(
                "timed out waiting for stable connected socket (sockets={}, server_ready={}, access_session_opened={})",
                sockets.len(),
                log_verdict.server_ready_count,
                log_verdict.access_session_opened_count
            ));
        }
        thread::sleep(Duration::from_millis(READY_POLL_MILLIS));
    }
}

fn verify_kept_socket(
    app_pid: u32,
    server_pid: u32,
    kept_file: &Path,
) -> Result<(String, bool), String> {
    let raw = fs::read_to_string(kept_file)
        .map_err(|err| format!("could not read {}: {err}", kept_file.display()))?;
    let expected = LoopbackSocket::parse(&raw)?;
    let current = snapshot_loopback_sockets(app_pid, server_pid)?;
    if check_kept_socket_present(&expected, &current) {
        let identity = format_kept_identity(&expected);
        Ok((
            format!("quiet_wait_kept=PASS {identity} kept_socket={expected}"),
            true,
        ))
    } else {
        let list = format_socket_set(&current);
        Ok((
            format!("quiet_wait_kept=FAIL expected={expected} current={list}"),
            false,
        ))
    }
}

fn format_kept_identity(socket: &LoopbackSocket) -> String {
    match socket.client_inode {
        Some(inode) => format!("kept_local_port={} kept_inode={inode}", socket.client_port),
        None => format!("kept_local_port={}", socket.client_port),
    }
}

fn format_combined_verdict(socket: &QuietWaitVerdict, logs: &ServerLogVerdict) -> (String, bool) {
    let passed = socket.ok && logs.ok;
    let status = if passed { "PASS" } else { "FAIL" };
    let (identity, kept) = match &socket.kept_socket {
        Some(sock) => (format_kept_identity(sock), sock.to_string()),
        None => ("kept_local_port=none".to_string(), "none".to_string()),
    };
    let mut line = format!(
        "quiet_wait={status} elapsed_s={} samples={} initial_sockets={} surviving_sockets={} new_sockets={} {identity} kept_socket={kept} server_ready={} access_session_opened={}",
        socket.elapsed_seconds,
        socket.samples,
        socket.initial_count,
        socket.surviving_count,
        socket.new_count,
        logs.server_ready_count,
        logs.access_session_opened_count
    );
    let reason = socket.reason.as_ref().or(logs.reason.as_ref());
    if let Some(reason) = reason {
        line.push_str(&format!(" reason={reason}"));
    }
    (line, passed)
}

fn read_server_logs(log_dir: &Path) -> Result<Vec<String>, String> {
    let entries = fs::read_dir(log_dir)
        .map_err(|err| format!("could not read log dir {}: {err}", log_dir.display()))?;
    let mut paths = Vec::new();
    for entry in entries {
        let path = entry
            .map_err(|err| format!("could not read log entry: {err}"))?
            .path();
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if is_log_file_name(name) && path.is_file() {
            paths.push(path);
        }
    }
    paths.sort();
    let mut texts = Vec::with_capacity(paths.len());
    for path in paths {
        let bytes =
            fs::read(&path).map_err(|err| format!("could not read {}: {err}", path.display()))?;
        texts.push(String::from_utf8_lossy(&bytes).into_owned());
    }
    Ok(texts)
}

fn write_text_file(path: &Path, body: &str) -> Result<(), String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .map_err(|err| format!("could not create {}: {err}", parent.display()))?;
    }
    fs::write(path, body).map_err(|err| format!("could not write {}: {err}", path.display()))
}

#[cfg(windows)]
fn snapshot_loopback_sockets(
    app_pid: u32,
    server_pid: u32,
) -> Result<BTreeSet<LoopbackSocket>, String> {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    let output = Command::new("netstat")
        .args(["-ano", "-p", "TCP"])
        .creation_flags(WINDOWS_CREATE_NO_WINDOW)
        .output()
        .map_err(|err| format!("could not run netstat: {err}"))?;
    if !output.status.success() {
        return Err(format!("netstat exited with status {}", output.status));
    }
    let text = String::from_utf8_lossy(&output.stdout);
    Ok(parse_windows_netstat(&text, app_pid, server_pid))
}

#[cfg(target_os = "linux")]
fn snapshot_loopback_sockets(
    app_pid: u32,
    server_pid: u32,
) -> Result<BTreeSet<LoopbackSocket>, String> {
    let app_inodes = read_linux_socket_inodes(app_pid)?;
    let server_inodes = read_linux_socket_inodes(server_pid)?;
    let proc_tcp = fs::read_to_string("/proc/net/tcp")
        .map_err(|err| format!("could not read /proc/net/tcp: {err}"))?;
    Ok(parse_linux_proc_net_tcp(
        &proc_tcp,
        &app_inodes,
        &server_inodes,
    ))
}

#[cfg(target_os = "linux")]
fn read_linux_socket_inodes(pid: u32) -> Result<BTreeSet<u64>, String> {
    let fd_dir = format!("/proc/{pid}/fd");
    let Ok(entries) = fs::read_dir(&fd_dir) else {
        return Ok(BTreeSet::new());
    };
    let mut inodes = BTreeSet::new();
    for entry in entries.flatten() {
        if let Ok(target) = fs::read_link(entry.path())
            && let Some(text) = target.to_str()
            && let Some(inode) = parse_socket_inode_link(text)
        {
            inodes.insert(inode);
        }
    }
    Ok(inodes)
}

#[cfg(not(any(windows, target_os = "linux")))]
fn snapshot_loopback_sockets(
    _app_pid: u32,
    _server_pid: u32,
) -> Result<BTreeSet<LoopbackSocket>, String> {
    Err("quiet-wait socket inspection is supported on Windows and Linux only".to_string())
}
