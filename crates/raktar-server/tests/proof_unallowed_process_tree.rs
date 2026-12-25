mod common;
mod provider_worker_support;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::process::{kill_matching_process, wait_process_gone};
use provider_worker_support::{
    WorkerRig, agent_settings, args, fake_agent_path, fast_config, save_agent, start_accepted,
    start_rig, stop_rig, turn_request, wait_turn_end,
};
use raktar_messages::{PermissionMode, WorkStyle};
use raktar_server::provider_worker::ProviderTurnStatus;

const AGENT_PID_FILE: &str = "agent.pid";
const CHILD_PID_FILE: &str = "child.pid";
const PID_POLL_INTERVAL: Duration = Duration::from_millis(10);
const PID_FILE_WAIT: Duration = Duration::from_secs(15);
const PROCESS_EXIT_TIMEOUT: Duration = Duration::from_secs(15);
const TRANSPORT_CLOSED_TAG: &str = "transport-closed";
const TURN_SCRIPT_BREAK: &str = "break-transport";
const TURN_SCRIPT_OVERLONG: &str = "overlong-line";

struct FakeAgentCleanupGuard {
    program_name: String,
    home_marker: String,
    pid_files: Vec<PathBuf>,
}

impl FakeAgentCleanupGuard {
    fn new(home_path: &Path, pid_files: Vec<PathBuf>) -> Self {
        let program_name = fake_agent_path()
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
            .to_string();
        Self {
            program_name,
            home_marker: home_path.to_string_lossy().into_owned(),
            pid_files,
        }
    }
}

impl Drop for FakeAgentCleanupGuard {
    fn drop(&mut self) {
        for path in &self.pid_files {
            if let Some(pid) = read_pid(path) {
                kill_matching_process(pid, &self.program_name, &self.home_marker);
            }
        }
    }
}

struct AgentRig {
    rig: WorkerRig,
    agent_pid_file: PathBuf,
    child_pid_file: PathBuf,
    _guard: FakeAgentCleanupGuard,
}

async fn setup_fault_agent(
    name: &str,
    command_id: &str,
    turn_script: &str,
    ignore_stop: bool,
) -> AgentRig {
    let rig = start_rig(name, fast_config()).await;
    let agent_pid_file = rig.home.path.join(AGENT_PID_FILE);
    let child_pid_file = rig.home.path.join(CHILD_PID_FILE);
    let guard = FakeAgentCleanupGuard::new(
        &rig.home.path,
        vec![child_pid_file.clone(), agent_pid_file.clone()],
    );
    let binary = fake_agent_path();
    let agent_pid_text = agent_pid_file.to_string_lossy().into_owned();
    let child_pid_text = child_pid_file.to_string_lossy().into_owned();
    let mut agent_args = args(&[
        "--turn-script",
        turn_script,
        "--pid-file",
        &agent_pid_text,
        "--child-pid-file",
        &child_pid_text,
    ]);
    if ignore_stop {
        agent_args.push("--ignore-stop".to_string());
    }
    save_agent(&rig, command_id, agent_settings(&binary, &agent_args)).await;
    AgentRig {
        rig,
        agent_pid_file,
        child_pid_file,
        _guard: guard,
    }
}

fn read_pid(path: &Path) -> Option<u32> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| text.trim().parse::<u32>().ok())
}

async fn wait_pid_file(path: &Path, timeout: Duration) -> u32 {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(pid) = read_pid(path) {
            return pid;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for pid file {path:?}"
        );
        tokio::time::sleep(PID_POLL_INTERVAL).await;
    }
}

fn assert_agent_and_child_gone(agent_pid: u32, child_pid: u32, context: &str) {
    assert!(
        wait_process_gone(agent_pid, PROCESS_EXIT_TIMEOUT),
        "{context}: agent process {agent_pid} stayed alive"
    );
    assert!(
        wait_process_gone(child_pid, PROCESS_EXIT_TIMEOUT),
        "{context}: child process {child_pid} stayed alive"
    );
}

async fn run_fault_turn_and_assert_tree_gone(
    name: &str,
    command_id: &str,
    thread_id: &str,
    turn_script: &str,
    ignore_stop: bool,
    expected_tag: Option<&str>,
) {
    let setup = setup_fault_agent(name, command_id, turn_script, ignore_stop).await;
    let mut events = setup.rig.workers.subscribe();
    let request = turn_request(
        thread_id,
        &setup.rig.workspace,
        PermissionMode::AskFirst,
        WorkStyle::Normal,
    );
    let (turn_id, _) = start_accepted(&setup.rig, &mut events, request).await;
    let (status, error, _) = wait_turn_end(&mut events, &turn_id).await;
    assert_eq!(status, ProviderTurnStatus::Failed);
    let failure = error.expect("failed turn reports an error item");
    if let Some(tag) = expected_tag {
        assert_eq!(failure.tag, tag);
    }
    let agent_pid = wait_pid_file(&setup.agent_pid_file, PID_FILE_WAIT).await;
    let child_pid = wait_pid_file(&setup.child_pid_file, PID_FILE_WAIT).await;
    // Check both processes exit before stop_rig tears down the worker host.
    assert_agent_and_child_gone(agent_pid, child_pid, name);
    stop_rig(setup.rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 A27 and B102: broken transport ends both agent and child processes.
async fn spec05_a27_05_broken_transport_ends_agent_and_child_processes() {
    run_fault_turn_and_assert_tree_gone(
        "spec05-a27-05",
        "cmd-spec05-a27-05",
        "thread-spec05-a27-05",
        TURN_SCRIPT_BREAK,
        false,
        None,
    )
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 A28 and B109: broken transport force-ends stubborn agent and child processes.
async fn spec05_a28_09_broken_transport_force_ends_stubborn_agent_and_child() {
    run_fault_turn_and_assert_tree_gone(
        "spec05-a28-09",
        "cmd-spec05-a28-09",
        "thread-spec05-a28-09",
        TURN_SCRIPT_BREAK,
        true,
        None,
    )
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 A30, B112, and B113: overlong line fails early and ends both processes.
async fn spec05_a30_02_overlong_line_fails_early_and_ends_agent_and_child() {
    run_fault_turn_and_assert_tree_gone(
        "spec05-a30-02",
        "cmd-spec05-a30-02",
        "thread-spec05-a30-02",
        TURN_SCRIPT_OVERLONG,
        false,
        Some(TRANSPORT_CLOSED_TAG),
    )
    .await;
}

#[cfg(windows)]
mod windows_no_job {
    use std::path::Path;
    use std::process::{Command as StdCommand, Stdio};
    use std::time::Duration;

    use raktar_host::{
        HostCall, HostConfig, HostEvent, HostEvents, HostReply, OutputStream, ProcessId,
        StartProcess, resolve_executable, spawn_host,
    };
    use tokio::time::{Instant as TokioInstant, timeout, timeout_at};

    use crate::PROCESS_EXIT_TIMEOUT;
    use crate::common::TempHome;
    use crate::common::process::{process_alive, wait_process_gone};

    const CALL_TIMEOUT: Duration = Duration::from_secs(10);
    const OUTPUT_TIMEOUT: Duration = Duration::from_secs(60);
    const NO_JOB_STOP_GRACE_MS: u64 = 300;
    const PING_COUNT: &str = "60";
    const SLEEP_SECONDS: &str = "60";
    const GRAND_PID_FILE: &str = "grand.pid";
    const GRAND_PID_TEMP_FILE: &str = "grand.pid.tmp";
    const MIDDLE_SCRIPT_FILE: &str = "mid.ps1";
    const AGENT_SCRIPT_FILE: &str = "agent.ps1";
    const TREE_READY_MARKER: &str = "tree_ready";

    struct TreePids {
        root: u32,
        child: u32,
        grandchild: u32,
    }

    struct RawPidGuard {
        pids: Vec<u32>,
    }

    impl RawPidGuard {
        fn new(pids: &[u32]) -> Self {
            Self {
                pids: pids.to_vec(),
            }
        }

        fn disarm(&mut self) {
            self.pids.clear();
        }
    }

    impl Drop for RawPidGuard {
        fn drop(&mut self) {
            if self.pids.is_empty() {
                return;
            }
            let self_pid = std::process::id();
            let taskkill = resolve_program("taskkill.exe");
            for pid in &self.pids {
                if *pid == 0 || *pid == self_pid {
                    continue;
                }
                let pid_text = pid.to_string();
                let status = StdCommand::new(&taskkill)
                    .args(["/PID", &pid_text, "/T", "/F"])
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
                if status.is_err() {
                    // Cleanup is best effort when the process exited already.
                }
            }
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

    fn write_live_tree_scripts(folder: &Path) -> StartProcess {
        let ping = ps_quote(&resolve_program("ping.exe"));
        let powershell_path = resolve_program("powershell.exe");
        let powershell = ps_quote(&powershell_path);
        let grand_file = ps_quote(&folder.join(GRAND_PID_FILE).to_string_lossy());
        let grand_tmp = ps_quote(&folder.join(GRAND_PID_TEMP_FILE).to_string_lossy());
        let mid_path = folder.join(MIDDLE_SCRIPT_FILE);
        let agent_path = folder.join(AGENT_SCRIPT_FILE);
        let mid_script = format!(
            "$g = Start-Process -FilePath {ping} -ArgumentList @('-n','{PING_COUNT}','127.0.0.1') -PassThru -NoNewWindow\n$g.Id | Set-Content -Path {grand_tmp}\nMove-Item -LiteralPath {grand_tmp} -Destination {grand_file} -Force\nWait-Process -Id $g.Id -ErrorAction SilentlyContinue\n"
        );
        std::fs::write(&mid_path, mid_script).expect("write middle script");
        let mid_quoted = ps_quote(&mid_path.to_string_lossy());
        let agent_script = format!(
            "$m = Start-Process -FilePath {powershell} -ArgumentList @('-NoProfile','-NonInteractive','-File',{mid_quoted}) -PassThru -NoNewWindow\n$grand = 0\nwhile ($true) {{\n  if (Test-Path -LiteralPath {grand_file}) {{\n    $raw = Get-Content -Path {grand_file} -Raw -ErrorAction SilentlyContinue\n    if ($null -ne $raw -and [int]::TryParse($raw.Trim(), [ref]$grand) -and $grand -gt 0) {{ break }}\n  }}\n  Start-Sleep -Milliseconds 20\n}}\n[Console]::WriteLine(\"pids=$PID,$($m.Id),$grand\")\n[Console]::WriteLine(\"{TREE_READY_MARKER}\")\n[Console]::Out.Flush()\nStart-Sleep -Seconds {SLEEP_SECONDS}\n"
        );
        std::fs::write(&agent_path, agent_script).expect("write agent script");
        StartProcess {
            program: powershell_path,
            arguments: vec![
                "-NoProfile".to_string(),
                "-NonInteractive".to_string(),
                "-File".to_string(),
                agent_path.to_string_lossy().into_owned(),
            ],
            environment: Vec::new(),
            remove_environment: Vec::new(),
            working_folder: folder.to_string_lossy().into_owned(),
        }
    }

    fn parse_prefixed_line<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
        text.lines()
            .find_map(|line| line.trim().strip_prefix(prefix))
    }

    fn parse_tree_pids(text: &str) -> Option<TreePids> {
        if !text.lines().any(|line| line.trim() == TREE_READY_MARKER) {
            return None;
        }
        let pids_line = parse_prefixed_line(text, "pids=")?;
        let mut parts = pids_line.split(',');
        let root = parts.next()?.trim().parse::<u32>().ok()?;
        let child = parts.next()?.trim().parse::<u32>().ok()?;
        let grandchild = parts.next()?.trim().parse::<u32>().ok()?;
        Some(TreePids {
            root,
            child,
            grandchild,
        })
    }

    async fn wait_for_tree_pids(events: &mut HostEvents, process_id: ProcessId) -> TreePids {
        let mut buffer = Vec::new();
        let deadline = TokioInstant::now() + OUTPUT_TIMEOUT;
        loop {
            let event = timeout_at(deadline, events.recv())
                .await
                .expect("tree output arrived")
                .expect("host event stream open");
            match event {
                HostEvent::Output {
                    process_id: id,
                    stream: OutputStream::StandardOutput,
                    bytes,
                } if id == process_id => {
                    buffer.extend_from_slice(&bytes);
                    let text = String::from_utf8_lossy(&buffer);
                    if let Some(pids) = parse_tree_pids(&text) {
                        return pids;
                    }
                }
                HostEvent::Exited {
                    process_id: id,
                    exit_code,
                } if id == process_id => {
                    let text = String::from_utf8_lossy(&buffer);
                    panic!(
                        "root process exited before printing tree pids (exit {exit_code:?}): {text}"
                    );
                }
                _ => {}
            }
        }
    }

    fn assert_tree_before_stop(pids: &TreePids) {
        assert!(process_alive(pids.root), "root process exited early");
        assert!(process_alive(pids.child), "child process exited early");
        assert!(
            process_alive(pids.grandchild),
            "grandchild process exited early"
        );
    }

    fn assert_tree_stopped(pids: &TreePids) {
        assert!(
            wait_process_gone(pids.root, PROCESS_EXIT_TIMEOUT),
            "root process {} stayed alive",
            pids.root
        );
        assert!(
            wait_process_gone(pids.child, PROCESS_EXIT_TIMEOUT),
            "child process {} stayed alive",
            pids.child
        );
        assert!(
            wait_process_gone(pids.grandchild, PROCESS_EXIT_TIMEOUT),
            "grandchild process {} stayed alive",
            pids.grandchild
        );
    }

    #[tokio::test]
    // Spec 05 A47 and B149: forced end without a job object ends root, child, and grandchild.
    async fn spec05_a47_05_no_job_force_end_stops_root_child_and_grandchild() {
        let home = TempHome::new("spec05-a47-05");
        let start = write_live_tree_scripts(&home.path);
        let config = HostConfig::default().with_refuse_job_object(true);
        let mut host = spawn_host(config);
        let reply = timeout(
            CALL_TIMEOUT,
            host.handle.call(HostCall::StartProcess(start)),
        )
        .await
        .expect("start reply");
        let process_id = match reply {
            HostReply::ProcessStarted { process_id } => process_id,
            other => panic!("expected process start reply: {other:?}"),
        };
        let pids = wait_for_tree_pids(&mut host.events, process_id).await;
        let mut guard = RawPidGuard::new(&[pids.root, pids.child, pids.grandchild]);
        assert_tree_before_stop(&pids);
        let stop = timeout(
            CALL_TIMEOUT,
            host.handle.call(HostCall::StopProcess {
                process_id,
                grace_ms: NO_JOB_STOP_GRACE_MS,
            }),
        )
        .await
        .expect("stop reply");
        assert_eq!(stop, HostReply::ProcessStopped);
        assert_tree_stopped(&pids);
        guard.disarm();
    }
}
