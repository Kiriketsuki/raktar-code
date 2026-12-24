use std::path::PathBuf;
use std::process::{Command as StdCommand, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use tokio::time::timeout;

use crate::{
    HostCall, HostConfig, HostEvent, HostEvents, HostHandle, HostReply, HostTask, OutputStream,
    ProcessId, StartProcess, resolve_executable, spawn_host,
};

const CALL_TIMEOUT: Duration = Duration::from_secs(10);
const FIRST_OUTPUT_TIMEOUT: Duration = Duration::from_secs(60);
const REAP_BOUND: Duration = Duration::from_secs(5);
const TEST_WAIT_TIMEOUT_MS: u64 = 5_000;
const SHORT_EXIT_READ_TIMEOUT_MS: u64 = 400;
const EXIT_WAIT_TOLERANCE_MS: u64 = 700;
const SHORT_STOP_GRACE_MS: u64 = 300;
const SHORT_TREE_END_TOOL_TIMEOUT_MS: u64 = 2_000;
const PING_COUNT: &str = "30";
const EXIT_CODE_ZERO: i32 = 0;
const EXIT_CODE_ONE: i32 = 1;
const STAY_SECONDS: &str = "30";

static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);

struct TestCommand {
    program: String,
    arguments: Vec<String>,
}

struct TempDir {
    path: PathBuf,
}

impl Drop for TempDir {
    fn drop(&mut self) {
        // The folder may already be gone after a failed test.
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

struct ProcessGuard {
    pids: Vec<u32>,
}

impl ProcessGuard {
    fn new(pids: &[u32]) -> Self {
        Self {
            pids: pids.to_vec(),
        }
    }

    fn kill(&self) {
        for pid in &self.pids {
            let filter = pid.to_string();
            let status = StdCommand::new(resolve_program("taskkill.exe"))
                .args(["/PID", &filter, "/T", "/F"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            if status.is_err() {
                // Cleanup can race with process exit.
            }
        }
    }
}

impl Drop for ProcessGuard {
    fn drop(&mut self) {
        self.kill();
    }
}

fn resolve_program(name: &str) -> String {
    let path_value = std::env::var("PATH").expect("PATH is set");
    let current = std::env::current_dir().expect("current dir");
    let resolved = resolve_executable(name, &path_value, &[], &current, &current)
        .unwrap_or_else(|error| panic!("resolve {name}: {}", error.message()));
    assert!(resolved.is_absolute(), "resolved path is not absolute");
    resolved.to_string_lossy().into_owned()
}

fn ps_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

fn temp_folder(tag: &str) -> TempDir {
    let id = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!(
        "raktar-host-agent-exit-{}-{tag}-{id}",
        std::process::id()
    ));
    std::fs::create_dir_all(&path).expect("create temp folder");
    TempDir { path }
}

fn tree_agent(tag: &str, tail: &str) -> (TempDir, TestCommand) {
    let folder = temp_folder(tag);
    let ping = ps_quote(&resolve_program("ping.exe"));
    let powershell = ps_quote(&resolve_program("powershell.exe"));
    let grand_file = folder.path.join("grand.txt");
    let grand_quoted = ps_quote(&grand_file.to_string_lossy());
    let mid_path = folder.path.join("mid.ps1");
    let agent_path = folder.path.join("agent.ps1");
    let mid_script = format!(
        "$g = Start-Process -FilePath {ping} -ArgumentList @('-n','{PING_COUNT}','127.0.0.1') -PassThru -NoNewWindow\n$g.Id | Set-Content -Path {grand_quoted}\n"
    );
    std::fs::write(&mid_path, mid_script).expect("write middle script");
    let agent_script = format!(
        "$m = Start-Process -FilePath {powershell} -ArgumentList @('-NoProfile','-NonInteractive','-File',{mid}) -PassThru -NoNewWindow\nWait-Process -Id $m.Id\n$orphan = [int]((Get-Content -Path {grand_quoted} -Raw).Trim())\n$d = Start-Process -FilePath {ping} -ArgumentList @('-n','{PING_COUNT}','127.0.0.1') -PassThru -NoNewWindow\n[Console]::WriteLine(\"pids=$($d.Id),$orphan\")\n[Console]::Out.Flush()\n{tail}\n",
        mid = ps_quote(&mid_path.to_string_lossy())
    );
    std::fs::write(&agent_path, agent_script).expect("write agent script");
    let command = TestCommand {
        program: resolve_program("powershell.exe"),
        arguments: vec![
            "-NoProfile".to_string(),
            "-NonInteractive".to_string(),
            "-File".to_string(),
            agent_path.to_string_lossy().into_owned(),
        ],
    };
    (folder, command)
}

fn start_request(command: TestCommand) -> HostCall {
    let folder = std::env::temp_dir();
    HostCall::StartProcess(StartProcess {
        program: command.program,
        arguments: command.arguments,
        environment: Vec::new(),
        remove_environment: Vec::new(),
        working_folder: folder.to_string_lossy().into_owned(),
    })
}

fn host_config(refuse_job_object: bool, exit_read_timeout_ms: u64) -> HostConfig {
    HostConfig {
        wait_timeout_ms: TEST_WAIT_TIMEOUT_MS,
        exit_read_timeout_ms,
        refuse_job_object,
        ..HostConfig::default()
    }
}

async fn call(handle: &HostHandle, call: HostCall) -> HostReply {
    timeout(CALL_TIMEOUT, handle.call(call))
        .await
        .expect("call completed")
}

async fn started(handle: &HostHandle, call: HostCall) -> ProcessId {
    match self::call(handle, call).await {
        HostReply::ProcessStarted { process_id } => process_id,
        reply => panic!("process did not start: {reply:?}"),
    }
}

async fn wait_for_pids(events: &mut HostEvents, process_id: ProcessId) -> (u32, u32) {
    let mut buffer = Vec::new();
    loop {
        let event = timeout(FIRST_OUTPUT_TIMEOUT, events.recv())
            .await
            .expect("event arrived")
            .expect("event stream open");
        if let HostEvent::Output {
            process_id: id,
            stream: OutputStream::StandardOutput,
            bytes,
        } = event
            && id == process_id
        {
            buffer.extend_from_slice(&bytes);
            let text = String::from_utf8_lossy(&buffer);
            if let Some(rest) = text.split_once("pids=").map(|(_, rest)| rest)
                && let Some((line, _)) = rest.split_once(['\r', '\n'])
                && let Some((direct, orphan)) = line.split_once(',')
                && let (Ok(direct), Ok(orphan)) =
                    (direct.trim().parse::<u32>(), orphan.trim().parse::<u32>())
            {
                return (direct, orphan);
            }
        }
    }
}

fn process_alive(pid: u32) -> bool {
    let tasklist = resolve_program("tasklist.exe");
    let filter = format!("PID eq {pid}");
    let output = StdCommand::new(tasklist)
        .args(["/FI", &filter, "/NH", "/FO", "CSV"])
        .output()
        .expect("tasklist runs");
    let text = String::from_utf8_lossy(&output.stdout);
    text.contains(&format!("\"{pid}\""))
}

async fn wait_until_gone(pids: &[u32]) {
    let deadline = tokio::time::Instant::now() + REAP_BOUND;
    loop {
        if pids.iter().all(|pid| !process_alive(*pid)) {
            return;
        }
        if tokio::time::Instant::now() >= deadline {
            panic!("processes still alive after the bound: {pids:?}");
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn bound_ms(limit_ms: u64) -> Duration {
    Duration::from_millis(limit_ms + EXIT_WAIT_TOLERANCE_MS)
}

fn exit_tail(code: i32) -> String {
    format!("exit {code}")
}

#[tokio::test]
async fn b97_b147_a47_job_object_ends_child_and_orphan_at_exit() {
    for code in [EXIT_CODE_ZERO, EXIT_CODE_ONE] {
        let (_folder, command) = tree_agent("job-exit", &exit_tail(code));
        let mut host = spawn_host(host_config(false, SHORT_EXIT_READ_TIMEOUT_MS));
        let process_id = started(&host.handle, start_request(command)).await;
        let (direct, orphan) = wait_for_pids(&mut host.events, process_id).await;
        let guard = ProcessGuard::new(&[direct, orphan]);
        let exit = call(&host.handle, HostCall::WaitForExit { process_id }).await;
        assert_eq!(
            exit,
            HostReply::ProcessExited {
                exit_code: Some(code)
            }
        );
        wait_until_gone(&[direct, orphan]).await;
        drop(guard);
    }
}

#[tokio::test]
async fn b148_b149_b150_b151_a47_without_job_children_stay_and_exit_is_bounded() {
    for code in [EXIT_CODE_ZERO, EXIT_CODE_ONE] {
        let (_folder, command) = tree_agent("no-job-exit", &exit_tail(code));
        let mut host = spawn_host(host_config(true, SHORT_EXIT_READ_TIMEOUT_MS));
        let process_id = started(&host.handle, start_request(command)).await;
        let (direct, orphan) = wait_for_pids(&mut host.events, process_id).await;
        let elapsed_started = tokio::time::Instant::now();
        let exit = call(&host.handle, HostCall::WaitForExit { process_id }).await;
        let elapsed = elapsed_started.elapsed();
        let guard = ProcessGuard::new(&[direct, orphan]);
        assert_eq!(
            exit,
            HostReply::ProcessExited {
                exit_code: Some(code)
            }
        );
        assert!(
            elapsed <= bound_ms(SHORT_EXIT_READ_TIMEOUT_MS),
            "exit waited past the B151 bound: {elapsed:?}"
        );
        assert!(process_alive(direct), "direct child stayed under B148");
        assert!(process_alive(orphan), "orphan child stayed under B148");
        guard.kill();
        wait_until_gone(&[direct, orphan]).await;
        drop(guard);
    }
}

#[tokio::test]
async fn b149_a47_without_job_orderly_close_ends_running_tree() {
    let (_folder, command) = tree_agent(
        "no-job-close",
        &format!("Start-Sleep -Seconds {STAY_SECONDS}"),
    );
    let mut host = spawn_host(host_config(true, SHORT_EXIT_READ_TIMEOUT_MS));
    let process_id = started(&host.handle, start_request(command)).await;
    let (direct, orphan) = wait_for_pids(&mut host.events, process_id).await;
    let guard = ProcessGuard::new(&[direct, orphan]);
    assert!(process_alive(direct), "direct child exited early");
    let reply = call(
        &host.handle,
        HostCall::StopProcess {
            process_id,
            grace_ms: SHORT_STOP_GRACE_MS,
        },
    )
    .await;
    assert_eq!(reply, HostReply::ProcessStopped);
    wait_until_gone(&[direct]).await;
    guard.kill();
    wait_until_gone(&[orphan]).await;
    drop(guard);
}

struct HangingTreeSetup {
    tool_folder: TempDir,
    agent_folder: TempDir,
    tool_pid_file: PathBuf,
    host: HostTask,
    command: TestCommand,
}

fn hang_tool_host_config(tool_script: &std::path::Path) -> HostConfig {
    HostConfig {
        wait_timeout_ms: TEST_WAIT_TIMEOUT_MS,
        exit_read_timeout_ms: SHORT_EXIT_READ_TIMEOUT_MS,
        tree_end_tool_timeout_ms: SHORT_TREE_END_TOOL_TIMEOUT_MS,
        tree_end_tool_program: Some((
            resolve_program("powershell.exe"),
            vec![
                "-NoProfile".to_string(),
                "-NonInteractive".to_string(),
                "-File".to_string(),
                tool_script.to_string_lossy().into_owned(),
            ],
        )),
        refuse_job_object: true,
        ..HostConfig::default()
    }
}

fn hanging_tree_setup() -> HangingTreeSetup {
    let tool_folder = temp_folder("tree-tool-timeout");
    let tool_pid_file = tool_folder.path.join("tool.pid");
    let tool_script = tool_folder.path.join("hang.ps1");
    let script = format!(
        "$PID | Set-Content -Path {}; Start-Sleep -Seconds {STAY_SECONDS}\n",
        ps_quote(&tool_pid_file.to_string_lossy())
    );
    std::fs::write(&tool_script, script).expect("write tool script");
    let (agent_folder, command) = tree_agent(
        "tool-hang-agent",
        &format!("Start-Sleep -Seconds {STAY_SECONDS}"),
    );
    let host = spawn_host(hang_tool_host_config(&tool_script));
    HangingTreeSetup {
        tool_folder,
        agent_folder,
        tool_pid_file,
        host,
        command,
    }
}

#[tokio::test]
async fn b149_a47_tree_end_tool_timeout_ends_agent_and_replies_stopped() {
    let HangingTreeSetup {
        tool_folder: _tool_folder,
        agent_folder: _agent_folder,
        tool_pid_file,
        mut host,
        command,
    } = hanging_tree_setup();
    let process_id = started(&host.handle, start_request(command)).await;
    let (direct, orphan) = wait_for_pids(&mut host.events, process_id).await;
    let guard = ProcessGuard::new(&[direct, orphan]);
    let stop_started = tokio::time::Instant::now();
    let reply = call(
        &host.handle,
        HostCall::StopProcess {
            process_id,
            grace_ms: SHORT_STOP_GRACE_MS,
        },
    )
    .await;
    let elapsed = stop_started.elapsed();
    assert_eq!(reply, HostReply::ProcessStopped);
    assert!(
        elapsed <= bound_ms(SHORT_TREE_END_TOOL_TIMEOUT_MS),
        "stop waited past the tree end tool limit: {elapsed:?}"
    );
    let exit = call(&host.handle, HostCall::WaitForExit { process_id }).await;
    assert!(matches!(exit, HostReply::ProcessExited { .. }), "{exit:?}");
    let tool_pid = std::fs::read_to_string(&tool_pid_file)
        .expect("tool wrote its pid")
        .trim()
        .parse::<u32>()
        .expect("tool pid number");
    wait_until_gone(&[tool_pid]).await;
    guard.kill();
    wait_until_gone(&[direct, orphan]).await;
    drop(guard);
}

#[tokio::test]
async fn b149_a47_without_job_host_close_ends_running_tree() {
    let (_folder, command) = tree_agent(
        "no-job-host-close",
        &format!("Start-Sleep -Seconds {STAY_SECONDS}"),
    );
    let mut host = spawn_host(host_config(true, SHORT_EXIT_READ_TIMEOUT_MS));
    let process_id = started(&host.handle, start_request(command)).await;
    let (direct, orphan) = wait_for_pids(&mut host.events, process_id).await;
    let guard = ProcessGuard::new(&[direct, orphan]);
    assert!(process_alive(direct), "direct child exited early");
    let HostTask {
        handle,
        force: _force,
        events,
        join,
    } = host;
    drop(handle);
    drop(events);
    timeout(CALL_TIMEOUT, join)
        .await
        .expect("host close completed")
        .expect("host task ended");
    wait_until_gone(&[direct]).await;
    guard.kill();
    wait_until_gone(&[orphan]).await;
    drop(guard);
}

#[test]
fn b148_b150_a47_job_refusal_writes_no_stderr() {
    let exe = std::env::current_exe().expect("current exe");
    let output = StdCommand::new(exe)
        .args([
            "--exact",
            "agent_exit_tests::b150_helper_job_refusal_stays_silent",
            "--ignored",
            "--nocapture",
        ])
        .output()
        .expect("helper runs");
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "helper failed: stdout={stdout} stderr={stderr}"
    );
    assert!(
        stdout.contains("1 passed"),
        "helper test did not run: stdout={stdout} stderr={stderr}"
    );
    assert!(stderr.is_empty(), "host wrote to stderr: {stderr}");
}

#[tokio::test]
#[ignore = "helper run by the job refusal stderr test"]
async fn b150_helper_job_refusal_stays_silent() {
    let host = spawn_host(host_config(true, SHORT_EXIT_READ_TIMEOUT_MS));
    let command = TestCommand {
        program: resolve_program("cmd.exe"),
        arguments: vec!["/C".to_string(), "exit /b 0".to_string()],
    };
    let process_id = started(&host.handle, start_request(command)).await;
    let exit = call(&host.handle, HostCall::WaitForExit { process_id }).await;
    assert_eq!(
        exit,
        HostReply::ProcessExited {
            exit_code: Some(EXIT_CODE_ZERO)
        }
    );
}
