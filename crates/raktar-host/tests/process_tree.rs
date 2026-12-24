use std::path::Path;
use std::time::Duration;

use raktar_host::{
    DEFAULT_STOP_GRACE_MS, EnvironmentVariable, HostCall, HostConfig, HostEvent, HostEvents,
    HostHandle, HostReply, OutputStream, ProcessId, StartProcess, resolve_executable, spawn_host,
};
use tokio::time::timeout;

const CALL_TIMEOUT: Duration = Duration::from_secs(15);
const REAP_BOUND: Duration = Duration::from_secs(10);
const TEST_WAIT_TIMEOUT_MS: u64 = 5_000;
const SHORT_GRACE_MS: u64 = 300;
#[cfg(unix)]
const INPUT_CLOSE_GRACE_MS: u64 = 2_000;
#[cfg(unix)]
const LONG_SLEEP_SECONDS: &str = "30";
#[cfg(windows)]
const PING_COUNT: &str = "30";
const EXIT_CODE: i32 = 7;

#[derive(Clone, Copy)]
enum ParentMode {
    Stay,
    ExitWithError,
    IgnoreTermStay,
}

struct TestCommand {
    program: String,
    arguments: Vec<String>,
}

fn resolve_program(name: &str) -> String {
    let path_value = std::env::var("PATH").expect("PATH is set");
    let current = std::env::current_dir().expect("current dir");
    let resolved = resolve_executable(name, &path_value, &[], &current, &current)
        .unwrap_or_else(|error| panic!("resolve {name}: {}", error.message()));
    assert!(resolved.is_absolute(), "resolved path is not absolute");
    resolved.to_string_lossy().into_owned()
}

fn start_request(
    command: TestCommand,
    working_folder: &Path,
    environment: Vec<EnvironmentVariable>,
) -> HostCall {
    HostCall::StartProcess(StartProcess {
        program: command.program,
        arguments: command.arguments,
        environment,
        remove_environment: Vec::new(),
        working_folder: working_folder.to_string_lossy().into_owned(),
    })
}

fn host_config() -> HostConfig {
    HostConfig {
        wait_timeout_ms: TEST_WAIT_TIMEOUT_MS,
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
        let event = timeout(CALL_TIMEOUT, events.recv())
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
                && let Some((agent, descendant)) = line.split_once(',')
                && let (Ok(agent), Ok(descendant)) = (
                    agent.trim().parse::<u32>(),
                    descendant.trim().parse::<u32>(),
                )
            {
                return (agent, descendant);
            }
        }
    }
}

async fn wait_until_gone(pids: &[u32]) {
    let deadline = tokio::time::Instant::now() + REAP_BOUND;
    loop {
        if pids.iter().all(|pid| !process_alive(*pid)) {
            return;
        }
        if tokio::time::Instant::now() >= deadline {
            let alive: Vec<u32> = pids
                .iter()
                .copied()
                .filter(|pid| process_alive(*pid))
                .collect();
            panic!("processes still alive after the bound: {alive:?}");
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[cfg(windows)]
fn process_alive(pid: u32) -> bool {
    let tasklist = resolve_program("tasklist.exe");
    let filter = format!("PID eq {pid}");
    let output = std::process::Command::new(tasklist)
        .args(["/FI", &filter, "/NH", "/FO", "CSV"])
        .output()
        .expect("tasklist runs");
    let text = String::from_utf8_lossy(&output.stdout);
    text.contains(&format!("\"{pid}\""))
}

#[cfg(unix)]
fn process_alive(pid: u32) -> bool {
    let shell = resolve_program("sh");
    std::process::Command::new(shell)
        .args(["-c", &format!("kill -0 {pid} 2>/dev/null")])
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

#[cfg(windows)]
fn quote_powershell(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

#[cfg(windows)]
fn descendant_command(descendant: &TestCommand) -> String {
    let program = quote_powershell(&descendant.program);
    let arguments = descendant
        .arguments
        .iter()
        .map(|argument| quote_powershell(argument))
        .collect::<Vec<_>>()
        .join(",");
    format!(
        "$d = Start-Process -FilePath {program} -ArgumentList @({arguments}) -PassThru -NoNewWindow"
    )
}

#[cfg(windows)]
fn descendant() -> TestCommand {
    TestCommand {
        program: resolve_program("ping.exe"),
        arguments: vec![
            "-n".to_string(),
            PING_COUNT.to_string(),
            "127.0.0.1".to_string(),
        ],
    }
}

#[cfg(unix)]
fn quote_shell(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

#[cfg(unix)]
fn descendant_command(descendant: &TestCommand) -> String {
    let program = quote_shell(&descendant.program);
    let arguments = descendant
        .arguments
        .iter()
        .map(|argument| quote_shell(argument))
        .collect::<Vec<_>>()
        .join(" ");
    format!("{program} {arguments}")
}

#[cfg(unix)]
fn descendant(ignore_term: bool) -> TestCommand {
    if ignore_term {
        let sleep = resolve_program("sleep");
        let script = format!(
            "trap '' TERM; exec {} {LONG_SLEEP_SECONDS}",
            quote_shell(&sleep)
        );
        TestCommand {
            program: resolve_program("sh"),
            arguments: vec!["-c".to_string(), script],
        }
    } else {
        TestCommand {
            program: resolve_program("sleep"),
            arguments: vec![LONG_SLEEP_SECONDS.to_string()],
        }
    }
}

#[cfg(windows)]
fn parent_with_descendant(mode: ParentMode) -> TestCommand {
    let start = descendant_command(&descendant());
    let tail = match mode {
        ParentMode::Stay | ParentMode::IgnoreTermStay => {
            "Wait-Process -Id $d.Id -ErrorAction SilentlyContinue".to_string()
        }
        ParentMode::ExitWithError => format!("exit {EXIT_CODE}"),
    };
    let script = format!(
        "{start}; [Console]::WriteLine(\"pids=$PID,$($d.Id)\"); [Console]::Out.Flush(); {tail}"
    );
    TestCommand {
        program: resolve_program("powershell.exe"),
        arguments: vec![
            "-NoProfile".to_string(),
            "-NonInteractive".to_string(),
            "-Command".to_string(),
            script,
        ],
    }
}

#[cfg(unix)]
fn parent_with_descendant(mode: ParentMode) -> TestCommand {
    let ignore_term = matches!(mode, ParentMode::IgnoreTermStay);
    let command = descendant_command(&descendant(ignore_term));
    let trap = if ignore_term { "trap '' TERM; " } else { "" };
    let tail = match mode {
        ParentMode::Stay | ParentMode::IgnoreTermStay => "wait $d".to_string(),
        ParentMode::ExitWithError => format!("exit {EXIT_CODE}"),
    };
    let script = format!("{trap}{command} & d=$!; printf 'pids=%s,%s\\n' \"$$\" \"$d\"; {tail}");
    TestCommand {
        program: resolve_program("sh"),
        arguments: vec!["-c".to_string(), script],
    }
}

#[cfg(unix)]
fn stdin_reader_with_descendant() -> TestCommand {
    let command = descendant_command(&descendant(false));
    let script = format!(
        "trap '' TERM; {command} & d=$!; printf 'pids=%s,%s\\n' \"$$\" \"$d\"; while IFS= read -r line; do :; done; exit 5"
    );
    TestCommand {
        program: resolve_program("sh"),
        arguments: vec!["-c".to_string(), script],
    }
}

#[test]
fn b108_default_stop_grace_is_five_seconds() {
    assert_eq!(DEFAULT_STOP_GRACE_MS, 5_000);
}

#[tokio::test]
async fn b93_b94_b100_b108_orderly_close_ends_agent_and_descendant() {
    let mut host = spawn_host(host_config());
    let folder = std::env::temp_dir();
    let process_id = started(
        &host.handle,
        start_request(
            parent_with_descendant(ParentMode::Stay),
            &folder,
            Vec::new(),
        ),
    )
    .await;
    let (agent, descendant) = wait_for_pids(&mut host.events, process_id).await;
    assert!(process_alive(agent), "agent stand-in exited early");
    assert!(process_alive(descendant), "descendant exited early");
    let reply = call(
        &host.handle,
        HostCall::StopProcess {
            process_id,
            grace_ms: DEFAULT_STOP_GRACE_MS,
        },
    )
    .await;
    assert_eq!(reply, HostReply::ProcessStopped);
    let exit = call(&host.handle, HostCall::WaitForExit { process_id }).await;
    assert!(matches!(exit, HostReply::ProcessExited { .. }), "{exit:?}");
    wait_until_gone(&[agent, descendant]).await;
}

#[tokio::test]
async fn force_end_all_ends_every_process_tree() {
    let mut host = spawn_host(host_config());
    let folder = std::env::temp_dir();
    let process_id = started(
        &host.handle,
        start_request(
            parent_with_descendant(ParentMode::Stay),
            &folder,
            Vec::new(),
        ),
    )
    .await;
    let (agent, descendant) = wait_for_pids(&mut host.events, process_id).await;
    assert!(process_alive(agent), "agent stand-in exited early");
    assert!(process_alive(descendant), "descendant exited early");
    let reply = timeout(CALL_TIMEOUT, host.force.force_end_all())
        .await
        .expect("force end call completed");
    assert_eq!(reply, HostReply::ProcessStopped);
    wait_until_gone(&[agent, descendant]).await;
}

#[tokio::test]
async fn b96_b97_b98_b109_failed_connection_ends_remaining_tree() {
    let mut host = spawn_host(host_config());
    let folder = std::env::temp_dir();
    let process_id = started(
        &host.handle,
        start_request(
            parent_with_descendant(ParentMode::ExitWithError),
            &folder,
            Vec::new(),
        ),
    )
    .await;
    let (agent, descendant) = wait_for_pids(&mut host.events, process_id).await;
    let exit = call(&host.handle, HostCall::WaitForExit { process_id }).await;
    assert_eq!(
        exit,
        HostReply::ProcessExited {
            exit_code: Some(EXIT_CODE)
        }
    );
    wait_until_gone(&[agent, descendant]).await;
}

#[tokio::test]
async fn b100_b103_b109_host_drop_ends_agent_and_descendant() {
    let mut host = spawn_host(host_config());
    let folder = std::env::temp_dir();
    let process_id = started(
        &host.handle,
        start_request(
            parent_with_descendant(ParentMode::Stay),
            &folder,
            Vec::new(),
        ),
    )
    .await;
    let (agent, descendant) = wait_for_pids(&mut host.events, process_id).await;
    assert!(process_alive(agent), "agent stand-in exited early");
    assert!(process_alive(descendant), "descendant exited early");
    drop(host);
    wait_until_gone(&[agent, descendant]).await;
}

#[tokio::test]
async fn b96_b108_stop_forces_tree_after_grace() {
    let mut host = spawn_host(host_config());
    let folder = std::env::temp_dir();
    let process_id = started(
        &host.handle,
        start_request(
            parent_with_descendant(ParentMode::IgnoreTermStay),
            &folder,
            Vec::new(),
        ),
    )
    .await;
    let (agent, descendant) = wait_for_pids(&mut host.events, process_id).await;
    let started_at = tokio::time::Instant::now();
    let reply = call(
        &host.handle,
        HostCall::StopProcess {
            process_id,
            grace_ms: SHORT_GRACE_MS,
        },
    )
    .await;
    let elapsed = started_at.elapsed();
    assert_eq!(reply, HostReply::ProcessStopped);
    let exit = call(&host.handle, HostCall::WaitForExit { process_id }).await;
    assert!(matches!(exit, HostReply::ProcessExited { .. }), "{exit:?}");
    wait_until_gone(&[agent, descendant]).await;
    #[cfg(unix)]
    assert!(
        elapsed >= Duration::from_millis(SHORT_GRACE_MS),
        "forced end ran before the grace limit: {elapsed:?}"
    );
    #[cfg(windows)]
    let _ = elapsed;
}

#[cfg(unix)]
#[tokio::test]
async fn b99_b107_stop_closes_input_at_the_end_signal() {
    let mut host = spawn_host(host_config());
    let folder = std::env::temp_dir();
    let process_id = started(
        &host.handle,
        start_request(stdin_reader_with_descendant(), &folder, Vec::new()),
    )
    .await;
    let (agent, descendant) = wait_for_pids(&mut host.events, process_id).await;
    let reply = call(
        &host.handle,
        HostCall::StopProcess {
            process_id,
            grace_ms: INPUT_CLOSE_GRACE_MS,
        },
    )
    .await;
    assert_eq!(reply, HostReply::ProcessStopped);
    let exit = call(&host.handle, HostCall::WaitForExit { process_id }).await;
    assert_eq!(exit, HostReply::ProcessExited { exit_code: Some(5) });
    wait_until_gone(&[agent, descendant]).await;
}
