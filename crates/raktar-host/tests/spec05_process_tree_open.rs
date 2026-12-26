#[cfg(unix)]
mod unix_tests {
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::time::{Duration, Instant};

    use raktar_host::{
        DEFAULT_STOP_GRACE_MS, EnvironmentVariable, HostCall, HostConfig, HostEvent, HostEvents,
        HostHandle, HostReply, OutputStream, ProcessId, StartProcess, resolve_executable,
        spawn_host,
    };
    use tokio::time::timeout;

    const CALL_TIMEOUT: Duration = Duration::from_secs(10);
    const REAP_BOUND: Duration = Duration::from_secs(5);
    const POLL_INTERVAL: Duration = Duration::from_millis(20);
    const TEST_WAIT_TIMEOUT_MS: u64 = 5_000;
    const SHORT_EXIT_READ_TIMEOUT_MS: u64 = 400;
    const PRE_RELEASE_HOLD: Duration = Duration::from_millis(500);
    const MIN_GRACE_AFTER_EXIT: Duration = Duration::from_millis(350);
    const MAX_GRACE_AFTER_EXIT: Duration = Duration::from_secs(3);
    const LONG_SLEEP_SECONDS: &str = "30";
    const PID_FILE_WAIT_STEPS: usize = 100;
    const EXIT_CODE_ZERO: i32 = 0;
    const RELEASE_LINE: &[u8] = b"go\n";

    struct TestCommand {
        program: String,
        arguments: Vec<String>,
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
                send_signal(*pid, "KILL");
            }
        }
    }

    impl Drop for ProcessGuard {
        fn drop(&mut self) {
            self.kill();
        }
    }

    struct PidFileGuard {
        paths: Vec<PathBuf>,
    }

    impl PidFileGuard {
        fn new(paths: Vec<PathBuf>) -> Self {
            Self { paths }
        }
    }

    impl Drop for PidFileGuard {
        fn drop(&mut self) {
            for path in &self.paths {
                remove_file_if_present(path);
            }
        }
    }

    fn remove_file_if_present(path: &Path) {
        if let Err(error) = std::fs::remove_file(path)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            eprintln!(
                "failed to remove temporary pid file {}: {error}",
                path.display()
            );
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

    fn try_resolve_program(name: &str) -> Option<String> {
        let path_value = std::env::var("PATH").ok()?;
        let current = std::env::current_dir().ok()?;
        let resolved = resolve_executable(name, &path_value, &[], &current, &current).ok()?;
        Some(resolved.to_string_lossy().into_owned())
    }

    fn quote_shell(value: &str) -> String {
        format!("'{}'", value.replace('\'', "'\\''"))
    }

    fn shell_command(script: &str) -> TestCommand {
        TestCommand {
            program: resolve_program("sh"),
            arguments: vec!["-c".to_string(), script.to_string()],
        }
    }

    // Linux hosts must provide setsid. Other Unix hosts may skip this test.
    fn setsid_program() -> Option<String> {
        let resolved = try_resolve_program("setsid");
        #[cfg(target_os = "linux")]
        return Some(resolved.expect("setsid must be available on Linux"));
        #[cfg(not(target_os = "linux"))]
        resolved
    }

    fn detached_child_agent(pid_file: &Path, tmp_file: &Path) -> Option<TestCommand> {
        let setsid = quote_shell(&setsid_program()?);
        let sh = quote_shell(&resolve_program("sh"));
        let sleep = quote_shell(&resolve_program("sleep"));
        let pid_quoted = quote_shell(&pid_file.to_string_lossy());
        let tmp_quoted = quote_shell(&tmp_file.to_string_lossy());
        let inner = format!(
            "printf '%s\\n' \"$$\" > {tmp_quoted} && mv {tmp_quoted} {pid_quoted}; exec {sleep} {LONG_SLEEP_SECONDS}"
        );
        let script = format!(
            "{setsid} {sh} -c {} </dev/null >/dev/null 2>&1 & i=0; while [ ! -s {pid_quoted} ] && [ $i -lt {PID_FILE_WAIT_STEPS} ]; do sleep 0.05; i=$((i+1)); done; d=$(cat {pid_quoted}); [ -n \"$d\" ] && printf 'pids=%s,%s\\n' \"$$\" \"$d\"; exec {sleep} {LONG_SLEEP_SECONDS}",
            quote_shell(&inner)
        );
        Some(shell_command(&script))
    }

    fn stdin_gated_ignoring_child_agent() -> TestCommand {
        let sh = quote_shell(&resolve_program("sh"));
        let sleep = quote_shell(&resolve_program("sleep"));
        let child = format!("trap '' TERM; exec {sleep} {LONG_SLEEP_SECONDS}");
        let script = format!(
            "{sh} -c {} & d=$!; printf 'pids=%s,%s\\n' \"$$\" \"$d\"; IFS= read -r _; exit {EXIT_CODE_ZERO}",
            quote_shell(&child)
        );
        shell_command(&script)
    }

    fn start_request(command: TestCommand, folder: &Path) -> HostCall {
        HostCall::StartProcess(StartProcess {
            program: command.program,
            arguments: command.arguments,
            environment: Vec::<EnvironmentVariable>::new(),
            remove_environment: Vec::new(),
            working_folder: folder.to_string_lossy().into_owned(),
        })
    }

    fn host_config(exit_read_timeout_ms: u64) -> HostConfig {
        HostConfig {
            wait_timeout_ms: TEST_WAIT_TIMEOUT_MS,
            exit_read_timeout_ms,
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
                if let Some(pids) = parse_pids(&text) {
                    return pids;
                }
            }
        }
    }

    fn parse_pids(text: &str) -> Option<(u32, u32)> {
        let rest = text.split_once("pids=")?.1;
        let line = rest.split_once(['\r', '\n'])?.0;
        let (agent, child) = line.split_once(',')?;
        let agent = agent.trim().parse::<u32>().ok()?;
        let child = child.trim().parse::<u32>().ok()?;
        Some((agent, child))
    }

    fn process_alive(pid: u32) -> bool {
        Command::new(resolve_program("sh"))
            .args(["-c", &format!("kill -0 {pid} 2>/dev/null")])
            .status()
            .map(|status| status.success())
            .unwrap_or(false)
    }

    fn send_signal(pid: u32, signal: &str) {
        let status = Command::new(resolve_program("sh"))
            .args(["-c", &format!("kill -{signal} {pid} 2>/dev/null")])
            .status();
        if let Err(error) = status {
            eprintln!("cleanup signal failed for pid {pid}: {error}");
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
            tokio::time::sleep(POLL_INTERVAL).await;
        }
    }

    fn pid_file_path(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "raktar-host-spec05-{}-{tag}.pid",
            std::process::id()
        ))
    }

    async fn stop_and_assert_stopped(handle: &HostHandle, process_id: ProcessId) {
        let stop = HostCall::StopProcess {
            process_id,
            grace_ms: DEFAULT_STOP_GRACE_MS,
        };
        assert_eq!(call(handle, stop).await, HostReply::ProcessStopped);
    }

    async fn release_and_wait_exit(handle: &HostHandle, process_id: ProcessId) -> Duration {
        let released = Instant::now();
        let write = HostCall::WriteInput {
            process_id,
            bytes: RELEASE_LINE.to_vec(),
        };
        assert_eq!(call(handle, write).await, HostReply::InputWritten);
        let exit = call(handle, HostCall::WaitForExit { process_id }).await;
        let elapsed = released.elapsed();
        assert_eq!(
            exit,
            HostReply::ProcessExited {
                exit_code: Some(EXIT_CODE_ZERO)
            }
        );
        elapsed
    }

    #[tokio::test]
    // Spec 05 A26 and B95: stopping the agent leaves a setsid detached process alive.
    async fn spec05_a26_b95_stop_leaves_detached_process_alive() {
        let pid_file = pid_file_path("detached");
        let tmp_file = pid_file_path("detached-tmp");
        remove_file_if_present(&pid_file);
        remove_file_if_present(&tmp_file);
        let _files = PidFileGuard::new(vec![pid_file.clone(), tmp_file.clone()]);
        let Some(command) = detached_child_agent(&pid_file, &tmp_file) else {
            // Non-Linux Unix hosts without setsid on PATH skip this test.
            return;
        };
        let mut host = spawn_host(host_config(HostConfig::default().exit_read_timeout_ms));
        let folder = std::env::temp_dir();
        let process_id = started(&host.handle, start_request(command, &folder)).await;
        let (agent, detached) = wait_for_pids(&mut host.events, process_id).await;
        let guard = ProcessGuard::new(&[detached]);
        assert!(process_alive(agent), "agent exited before stop");
        assert!(process_alive(detached), "detached process exited early");
        stop_and_assert_stopped(&host.handle, process_id).await;
        wait_until_gone(&[agent]).await;
        assert!(
            process_alive(detached),
            "detached process ended with the agent process group"
        );
        guard.kill();
        wait_until_gone(&[detached]).await;
        drop(guard);
    }

    #[tokio::test]
    // Spec 05 A46 and B144: the exit grace wait starts at agent exit, not process start.
    async fn spec05_a46_b144_exit_grace_starts_at_agent_exit() {
        let mut host = spawn_host(host_config(SHORT_EXIT_READ_TIMEOUT_MS));
        let folder = std::env::temp_dir();
        let command = stdin_gated_ignoring_child_agent();
        let process_id = started(&host.handle, start_request(command, &folder)).await;
        let (_, child) = wait_for_pids(&mut host.events, process_id).await;
        let guard = ProcessGuard::new(&[child]);
        assert!(process_alive(child), "ignoring child exited early");
        tokio::time::sleep(PRE_RELEASE_HOLD).await;
        assert!(
            process_alive(child),
            "ignoring child ended before the agent exited"
        );
        let elapsed = release_and_wait_exit(&host.handle, process_id).await;
        assert!(
            elapsed >= MIN_GRACE_AFTER_EXIT,
            "grace wait ended before the post-exit window: {elapsed:?}"
        );
        assert!(
            elapsed < MAX_GRACE_AFTER_EXIT,
            "grace wait exceeded the upper bound: {elapsed:?}"
        );
        wait_until_gone(&[child]).await;
        drop(guard);
    }
}
