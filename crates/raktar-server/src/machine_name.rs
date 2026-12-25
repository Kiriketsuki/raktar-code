//! Platform machine name lookup and fallbacks for spec 01 B49.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use crate::logging::COMPONENT;

pub const DEFAULT_MACHINE_NAME: &str = "Raktar Code";
pub const EXTERNAL_QUERY_TIMEOUT: Duration = Duration::from_secs(5);

const QUERY_POLL_INTERVAL: Duration = Duration::from_millis(10);
const READER_JOIN_GRACE: Duration = Duration::from_millis(200);
const MAX_QUERY_OUTPUT_BYTES: u64 = 4096;
const STDOUT_READER_THREAD_NAME: &str = "machine-name-stdout";
const MACHINE_INFO_PATH: &str = "/etc/machine-info";
const PRETTY_HOSTNAME_PREFIX: &str = "PRETTY_HOSTNAME=";
const WSL_PROC_MARKER: &str = "microsoft";
const WSL_MARK: &str = "WSL";
const MACOS_LOOKUP_PROGRAM: &str = "scutil";
const MACOS_LOOKUP_ARGS: &[&str] = &["--get", "ComputerName"];
const LINUX_LOOKUP_PROGRAM: &str = "hostnamectl";
const LINUX_LOOKUP_ARGS: &[&str] = &["--pretty"];
const HOSTNAME_PROGRAM: &str = "hostname";

#[cfg(target_os = "linux")]
const LINUX_HOSTNAME_PATH: &str = "/proc/sys/kernel/hostname";
#[cfg(target_os = "linux")]
const LINUX_PROC_VERSION_PATH: &str = "/proc/version";
#[cfg(target_os = "linux")]
const WSL_DISTRO_ENV: &str = "WSL_DISTRO_NAME";
#[cfg(target_os = "linux")]
const WSL_INTEROP_ENV: &str = "WSL_INTEROP";

#[cfg(windows)]
const WINDOWS_COMPUTER_NAME_ENV: &str = "COMPUTERNAME";
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Platform family for machine name lookup rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MachinePlatform {
    MacOs,
    Linux,
    Windows,
    Other,
}

/// Outcome of one bounded external or system lookup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueryOutcome {
    Value(String),
    Empty,
    TimedOut,
    Failed,
}

/// Windows Subsystem for Linux state on a Linux host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WslInfo {
    NotWsl,
    Wsl { distribution: Option<String> },
}

/// Small platform lookup interface so tests can supply fake answers.
pub trait MachineNameLookup: Send + Sync {
    fn platform(&self) -> MachinePlatform;
    fn macos_computer_name(&self, timeout: Duration) -> QueryOutcome;
    fn linux_machine_info(&self) -> Option<String>;
    fn linux_hostnamectl_pretty(&self, timeout: Duration) -> QueryOutcome;
    fn system_host_name(&self, timeout: Duration) -> QueryOutcome;
    fn wsl_info(&self) -> WslInfo;
    fn start_folder(&self) -> Option<PathBuf>;
}

/// Live operating system lookup for the running server process.
pub struct SystemMachineNameLookup {
    start_folder: Option<PathBuf>,
}

impl SystemMachineNameLookup {
    pub fn new(start_folder: Option<PathBuf>) -> Self {
        Self { start_folder }
    }

    pub fn current() -> Self {
        Self {
            start_folder: std::env::current_dir().ok(),
        }
    }
}

impl MachineNameLookup for SystemMachineNameLookup {
    fn platform(&self) -> MachinePlatform {
        match std::env::consts::OS {
            "macos" => MachinePlatform::MacOs,
            "linux" => MachinePlatform::Linux,
            "windows" => MachinePlatform::Windows,
            _ => MachinePlatform::Other,
        }
    }

    fn macos_computer_name(&self, timeout: Duration) -> QueryOutcome {
        run_command_with_timeout(MACOS_LOOKUP_PROGRAM, MACOS_LOOKUP_ARGS, timeout)
    }

    fn linux_machine_info(&self) -> Option<String> {
        std::fs::read_to_string(MACHINE_INFO_PATH).ok()
    }

    fn linux_hostnamectl_pretty(&self, timeout: Duration) -> QueryOutcome {
        run_command_with_timeout(LINUX_LOOKUP_PROGRAM, LINUX_LOOKUP_ARGS, timeout)
    }

    fn system_host_name(&self, timeout: Duration) -> QueryOutcome {
        read_system_host_name(timeout)
    }

    fn wsl_info(&self) -> WslInfo {
        read_system_wsl_info()
    }

    fn start_folder(&self) -> Option<PathBuf> {
        self.start_folder.clone()
    }
}

struct QueryBudget<C> {
    limit: Duration,
    elapsed: C,
}

impl<C: FnMut() -> Duration> QueryBudget<C> {
    fn new(limit: Duration, elapsed: C) -> Self {
        Self { limit, elapsed }
    }

    fn remaining(&mut self) -> Duration {
        self.limit.saturating_sub((self.elapsed)())
    }
}

/// Resolve the fallback machine name under spec 01 B49.
pub fn resolve_machine_name(lookup: &dyn MachineNameLookup) -> String {
    let started = Instant::now();
    resolve_machine_name_with_clock(lookup, || started.elapsed())
}

pub(crate) fn resolve_machine_name_with_clock(
    lookup: &dyn MachineNameLookup,
    elapsed: impl FnMut() -> Duration,
) -> String {
    let mut budget = QueryBudget::new(EXTERNAL_QUERY_TIMEOUT, elapsed);
    if let Some(name) = platform_machine_name(lookup, &mut budget) {
        return name;
    }
    if let Some(folder_name) = start_folder_fallback(lookup.start_folder().as_deref()) {
        return folder_name;
    }
    DEFAULT_MACHINE_NAME.to_string()
}

/// Extract PRETTY_HOSTNAME from the contents of `/etc/machine-info`.
pub fn parse_machine_info_pretty_hostname(content: &str) -> Option<String> {
    let mut found: Option<String> = None;
    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some(value) = line.strip_prefix(PRETTY_HOSTNAME_PREFIX) else {
            continue;
        };
        found = decode_machine_info_value(value.trim());
    }
    found
}

/// Detect WSL and its distribution name from raw environment and proc values.
pub fn detect_wsl(
    distro_env: Option<&str>,
    interop_env: Option<&str>,
    proc_version: Option<&str>,
) -> WslInfo {
    if let Some(distro) = distro_env.and_then(clean_name) {
        return WslInfo::Wsl {
            distribution: Some(distro),
        };
    }
    let has_distro_var = distro_env.is_some();
    let has_interop = interop_env.and_then(clean_name).is_some();
    let has_proc_marker =
        proc_version.is_some_and(|text| text.to_ascii_lowercase().contains(WSL_PROC_MARKER));
    if has_distro_var || has_interop || has_proc_marker {
        WslInfo::Wsl { distribution: None }
    } else {
        WslInfo::NotWsl
    }
}

fn platform_machine_name<C: FnMut() -> Duration>(
    lookup: &dyn MachineNameLookup,
    budget: &mut QueryBudget<C>,
) -> Option<String> {
    match lookup.platform() {
        MachinePlatform::MacOs => resolve_macos_name(lookup, budget),
        MachinePlatform::Linux => resolve_linux_name(lookup, budget),
        MachinePlatform::Windows | MachinePlatform::Other => {
            resolve_system_host_name(lookup, budget)
        }
    }
}

fn resolve_macos_name<C: FnMut() -> Duration>(
    lookup: &dyn MachineNameLookup,
    budget: &mut QueryBudget<C>,
) -> Option<String> {
    run_external_query(budget, |timeout| lookup.macos_computer_name(timeout))
        .or_else(|| resolve_system_host_name(lookup, budget))
}

fn resolve_linux_name<C: FnMut() -> Duration>(
    lookup: &dyn MachineNameLookup,
    budget: &mut QueryBudget<C>,
) -> Option<String> {
    let base_name = resolve_linux_pretty_name(lookup, budget)
        .or_else(|| resolve_system_host_name(lookup, budget))?;
    Some(apply_wsl_mark(base_name, lookup.wsl_info()))
}

fn resolve_linux_pretty_name<C: FnMut() -> Duration>(
    lookup: &dyn MachineNameLookup,
    budget: &mut QueryBudget<C>,
) -> Option<String> {
    lookup
        .linux_machine_info()
        .as_deref()
        .and_then(parse_machine_info_pretty_hostname)
        .or_else(|| run_external_query(budget, |timeout| lookup.linux_hostnamectl_pretty(timeout)))
}

fn resolve_system_host_name<C: FnMut() -> Duration>(
    lookup: &dyn MachineNameLookup,
    budget: &mut QueryBudget<C>,
) -> Option<String> {
    let remaining = budget.remaining();
    query_text(lookup.system_host_name(remaining))
}

fn run_external_query<C: FnMut() -> Duration>(
    budget: &mut QueryBudget<C>,
    query: impl FnOnce(Duration) -> QueryOutcome,
) -> Option<String> {
    let remaining = budget.remaining();
    if remaining.is_zero() {
        return None;
    }
    query_text(query(remaining))
}

fn apply_wsl_mark(host_name: String, wsl: WslInfo) -> String {
    match wsl {
        WslInfo::NotWsl => host_name,
        WslInfo::Wsl { distribution } => match distribution.as_deref().and_then(clean_name) {
            Some(distro) => format!("{host_name} ({WSL_MARK}: {distro})"),
            None => format!("{host_name} ({WSL_MARK})"),
        },
    }
}

fn start_folder_fallback(start_folder: Option<&Path>) -> Option<String> {
    let name = start_folder?.file_name()?.to_string_lossy();
    clean_name(&name)
}

fn query_text(outcome: QueryOutcome) -> Option<String> {
    match outcome {
        QueryOutcome::Value(text) => clean_name(&text),
        QueryOutcome::Empty | QueryOutcome::TimedOut | QueryOutcome::Failed => None,
    }
}

fn clean_name(raw: &str) -> Option<String> {
    let trimmed = raktar_core::trim_white_space(raw);
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn decode_machine_info_value(value: &str) -> Option<String> {
    if let Some(inner) = value
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
    {
        return clean_name(&unescape_double_quoted(inner));
    }
    if let Some(inner) = value
        .strip_prefix('\'')
        .and_then(|rest| rest.strip_suffix('\''))
    {
        return clean_name(inner);
    }
    clean_name(&unescape_unquoted(value))
}

fn unescape_double_quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some(next @ ('\\' | '"' | '$' | '`')) => out.push(next),
                Some(next) => {
                    out.push('\\');
                    out.push(next);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn unescape_unquoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some(next) => out.push(next),
                None => out.push('\\'),
            }
        } else {
            out.push(ch);
        }
    }
    out
}

#[cfg(target_os = "linux")]
fn read_system_host_name(timeout: Duration) -> QueryOutcome {
    if let Some(name) = std::fs::read_to_string(LINUX_HOSTNAME_PATH)
        .ok()
        .as_deref()
        .and_then(clean_name)
    {
        return QueryOutcome::Value(name);
    }
    run_command_with_timeout(HOSTNAME_PROGRAM, &[], timeout)
}

#[cfg(windows)]
fn read_system_host_name(timeout: Duration) -> QueryOutcome {
    let outcome = run_command_with_timeout(HOSTNAME_PROGRAM, &[], timeout);
    if matches!(outcome, QueryOutcome::Value(_)) {
        return outcome;
    }
    match std::env::var(WINDOWS_COMPUTER_NAME_ENV)
        .ok()
        .as_deref()
        .and_then(clean_name)
    {
        Some(name) => QueryOutcome::Value(name),
        None => outcome,
    }
}

#[cfg(all(not(target_os = "linux"), not(windows)))]
fn read_system_host_name(timeout: Duration) -> QueryOutcome {
    run_command_with_timeout(HOSTNAME_PROGRAM, &[], timeout)
}

#[cfg(target_os = "linux")]
fn read_system_wsl_info() -> WslInfo {
    let distro = std::env::var(WSL_DISTRO_ENV).ok();
    let interop = std::env::var(WSL_INTEROP_ENV).ok();
    let proc_version = std::fs::read_to_string(LINUX_PROC_VERSION_PATH).ok();
    detect_wsl(
        distro.as_deref(),
        interop.as_deref(),
        proc_version.as_deref(),
    )
}

#[cfg(not(target_os = "linux"))]
fn read_system_wsl_info() -> WslInfo {
    WslInfo::NotWsl
}

pub(crate) fn run_command_with_timeout(
    program: &str,
    args: &[&str],
    timeout: Duration,
) -> QueryOutcome {
    if timeout.is_zero() {
        return QueryOutcome::TimedOut;
    }
    let started = Instant::now();
    let mut child = match spawn_query_command(program, args) {
        Ok(child) => child,
        Err(_) => return QueryOutcome::Failed,
    };
    let Some(stdout) = child.stdout.take() else {
        stop_child(&mut child);
        return QueryOutcome::Failed;
    };
    let output_rx = match spawn_stdout_reader(stdout) {
        Ok(receiver) => receiver,
        Err(error) => {
            log_reader_spawn_failed(error.kind());
            stop_child(&mut child);
            return QueryOutcome::Failed;
        }
    };
    wait_for_child_outcome(&mut child, output_rx, timeout, started)
}

fn spawn_query_command(program: &str, args: &[&str]) -> std::io::Result<Child> {
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command.spawn()
}

fn spawn_stdout_reader(stdout: ChildStdout) -> std::io::Result<mpsc::Receiver<Vec<u8>>> {
    let (sender, receiver) = mpsc::channel();
    thread::Builder::new()
        .name(STDOUT_READER_THREAD_NAME.to_string())
        .spawn(move || {
            let mut buffer = Vec::new();
            let mut reader = stdout.take(MAX_QUERY_OUTPUT_BYTES);
            if reader.read_to_end(&mut buffer).is_ok() && sender.send(buffer).is_err() {
                // The caller already stopped waiting after a timeout.
            }
        })?;
    Ok(receiver)
}

fn log_reader_spawn_failed(error_kind: std::io::ErrorKind) {
    tracing::warn!(
        component = COMPONENT,
        event = "machine_name_reader_spawn_failed",
        error_kind = ?error_kind,
        message = "could not start the machine name output reader"
    );
}

enum ChildPoll {
    Exited(ExitStatus),
    Failed,
}

fn wait_for_child_outcome(
    child: &mut Child,
    output_rx: mpsc::Receiver<Vec<u8>>,
    timeout: Duration,
    started: Instant,
) -> QueryOutcome {
    let result = wait_with_budget(
        timeout,
        || started.elapsed(),
        || match child.try_wait() {
            Ok(Some(status)) => Some(ChildPoll::Exited(status)),
            Ok(None) => None,
            Err(_) => Some(ChildPoll::Failed),
        },
        thread::sleep,
    );
    match result {
        None => {
            stop_child(child);
            QueryOutcome::TimedOut
        }
        Some(ChildPoll::Failed) => {
            stop_child(child);
            QueryOutcome::Failed
        }
        Some(ChildPoll::Exited(status)) if !status.success() => QueryOutcome::Failed,
        Some(ChildPoll::Exited(_)) => {
            let remaining = timeout.saturating_sub(started.elapsed());
            collect_query_stdout(output_rx, remaining)
        }
    }
}

pub(crate) fn wait_with_budget<T>(
    timeout: Duration,
    mut elapsed: impl FnMut() -> Duration,
    mut poll: impl FnMut() -> Option<T>,
    mut sleep_step: impl FnMut(Duration),
) -> Option<T> {
    loop {
        if let Some(value) = poll() {
            return Some(value);
        }
        let spent = elapsed();
        if spent >= timeout {
            return None;
        }
        let remaining = timeout.saturating_sub(spent);
        sleep_step(remaining.min(QUERY_POLL_INTERVAL));
    }
}

pub(crate) fn collect_query_stdout(
    output_rx: mpsc::Receiver<Vec<u8>>,
    remaining: Duration,
) -> QueryOutcome {
    let wait = remaining.min(READER_JOIN_GRACE);
    let received = if wait.is_zero() {
        output_rx.try_recv().ok()
    } else {
        output_rx.recv_timeout(wait).ok()
    };
    let Some(bytes) = received else {
        return if remaining.is_zero() {
            QueryOutcome::TimedOut
        } else {
            QueryOutcome::Failed
        };
    };
    let text = String::from_utf8_lossy(&bytes);
    match clean_name(&text) {
        Some(name) => QueryOutcome::Value(name),
        None => QueryOutcome::Empty,
    }
}

pub(crate) fn stop_child(child: &mut Child) {
    if let Err(error) = child.kill() {
        tracing::debug!(
            component = COMPONENT,
            event = "machine_name_query_stop_failed",
            error_kind = ?error.kind(),
            message = "machine name query process already ended"
        );
    }
    if let Err(error) = child.wait() {
        tracing::debug!(
            component = COMPONENT,
            event = "machine_name_query_wait_failed",
            error_kind = ?error.kind(),
            message = "machine name query wait failed"
        );
    }
}

#[cfg(test)]
#[path = "machine_name_tests.rs"]
mod tests;
