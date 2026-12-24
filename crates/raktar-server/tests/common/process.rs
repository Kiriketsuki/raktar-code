use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

const POLL_INTERVAL: Duration = Duration::from_millis(20);

#[cfg(windows)]
pub fn process_alive(pid: u32) -> bool {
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
pub fn process_alive(pid: u32) -> bool {
    Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

pub fn wait_process_gone(pid: u32, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        if !process_alive(pid) {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(POLL_INTERVAL);
    }
}

pub fn wait_child_exit(child: &mut Child, timeout: Duration) -> Option<ExitStatus> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Ok(Some(status)) = child.try_wait() {
            return Some(status);
        }
        if Instant::now() >= deadline {
            return None;
        }
        thread::sleep(POLL_INTERVAL);
    }
}

#[cfg(windows)]
pub fn processes_with_marker(marker: &str) -> Vec<u32> {
    let escaped = marker.replace('\'', "''");
    let script = format!(
        "Get-CimInstance Win32_Process | Where-Object {{ $_.ProcessId -ne $PID -and $_.CommandLine -like '*{escaped}*' }} | ForEach-Object {{ $_.ProcessId }}"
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
pub fn processes_with_marker(marker: &str) -> Vec<u32> {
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

pub fn wait_no_processes_with_marker(marker: &str, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        if processes_with_marker(marker).is_empty() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(POLL_INTERVAL);
    }
}

pub fn kill_matching_process(pid: u32, expected_program_name: &str, home_marker: &str) {
    if pid == 0
        || pid == std::process::id()
        || expected_program_name.is_empty()
        || home_marker.is_empty()
    {
        return;
    }
    if !process_matches(pid, expected_program_name, home_marker) {
        return;
    }
    kill_single_process(pid);
}

#[cfg(windows)]
fn process_matches(pid: u32, expected_program_name: &str, home_marker: &str) -> bool {
    let script = format!(
        "$p = Get-CimInstance Win32_Process -Filter 'ProcessId = {pid}'; if ($p) {{ Write-Output $p.Name; Write-Output $p.CommandLine }}"
    );
    let Ok(output) = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .stdin(Stdio::null())
        .output()
    else {
        return false;
    };
    if !output.status.success() {
        return false;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let mut lines = text.lines();
    let Some(name) = lines.next().map(str::trim) else {
        return false;
    };
    let Some(command_line) = lines.next() else {
        return false;
    };
    name.eq_ignore_ascii_case(expected_program_name) && command_line.contains(home_marker)
}

#[cfg(target_os = "linux")]
fn process_matches(pid: u32, expected_program_name: &str, home_marker: &str) -> bool {
    let Ok(exe_path) = std::fs::read_link(format!("/proc/{pid}/exe")) else {
        return false;
    };
    let matches_name = exe_path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name == expected_program_name);
    if !matches_name {
        return false;
    }
    let Ok(cmdline) = std::fs::read(format!("/proc/{pid}/cmdline")) else {
        return false;
    };
    cmdline
        .split(|byte| *byte == 0)
        .any(|arg| String::from_utf8_lossy(arg).contains(home_marker))
}

#[cfg(all(not(windows), not(target_os = "linux")))]
fn process_matches(pid: u32, expected_program_name: &str, home_marker: &str) -> bool {
    let Ok(output) = Command::new("ps")
        .args(["-p", &pid.to_string(), "-o", "args="])
        .stdin(Stdio::null())
        .output()
    else {
        return false;
    };
    if !output.status.success() {
        return false;
    }
    let command_line = String::from_utf8_lossy(&output.stdout);
    let Some(program) = command_line.split_whitespace().next() else {
        return false;
    };
    let matches_name = std::path::Path::new(program)
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name == expected_program_name);
    matches_name && command_line.contains(home_marker)
}

#[cfg(windows)]
fn kill_single_process(pid: u32) {
    // Cleanup in test drop guards is best effort if the process already exited.
    let _ = Command::new("taskkill.exe")
        .args(["/PID", &pid.to_string(), "/F"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

#[cfg(not(windows))]
fn kill_single_process(pid: u32) {
    // Cleanup in test drop guards is best effort if the process already exited.
    let _ = Command::new("kill")
        .args(["-KILL", &pid.to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}
