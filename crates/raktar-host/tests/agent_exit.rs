use raktar_host::{DEFAULT_EXIT_READ_TIMEOUT_MS, DEFAULT_TREE_END_TOOL_TIMEOUT_MS};

#[test]
fn b151_default_exit_read_timeout_is_five_seconds() {
    assert_eq!(DEFAULT_EXIT_READ_TIMEOUT_MS, 5_000);
}

#[test]
fn b149_default_tree_end_tool_timeout_is_three_seconds() {
    assert_eq!(DEFAULT_TREE_END_TOOL_TIMEOUT_MS, 3_000);
}

#[cfg(unix)]
mod unix_tests {
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::time::Duration;

    use raktar_host::{
        EnvironmentVariable, HostCall, HostConfig, HostEvents, HostHandle, HostReply, ProcessId,
        StartProcess, resolve_executable, spawn_host,
    };
    use tokio::time::timeout;

    const CALL_TIMEOUT: Duration = Duration::from_secs(10);
    const REAP_BOUND: Duration = Duration::from_secs(5);
    const TEST_WAIT_TIMEOUT_MS: u64 = 5_000;
    const SHORT_EXIT_READ_TIMEOUT_MS: u64 = 800;
    const EXIT_WAIT_TOLERANCE_MS: u64 = 700;
    const ALIVE_CHECK_DELAY_MS: u64 = 100;
    const END_ON_TERM_LIMIT_MS: u64 = 2_000;
    const END_ON_TERM_EARLY_BOUND_MS: u64 = 1_200;
    const LONG_SLEEP_SECONDS: &str = "30";
    const PID_FILE_WAIT_STEPS: usize = 100;
    const EXIT_CODE_ZERO: i32 = 0;
    const EXIT_CODE_ONE: i32 = 1;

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

    fn shell_command(script: &str) -> TestCommand {
        TestCommand {
            program: resolve_program("sh"),
            arguments: vec!["-c".to_string(), script.to_string()],
        }
    }

    fn quote_shell(value: &str) -> String {
        format!("'{}'", value.replace('\'', "'\\''"))
    }

    fn group_agent(ignore_term: bool, tail: &str) -> TestCommand {
        let sleep = quote_shell(&resolve_program("sleep"));
        let prefix = if ignore_term { "trap '' TERM; " } else { "" };
        let child = format!("{sleep} {LONG_SLEEP_SECONDS} &");
        let script = format!("{prefix}{child} d=$!; printf 'pids=%s,%s\\n' \"$$\" \"$d\"; {tail}");
        shell_command(&script)
    }

    fn outside_group_agent(pid_file: &Path) -> Option<TestCommand> {
        let setsid = quote_shell(&try_resolve_program("setsid")?);
        let sh = quote_shell(&resolve_program("sh"));
        let sleep = quote_shell(&resolve_program("sleep"));
        let pid_file = quote_shell(&pid_file.to_string_lossy());
        let inner =
            format!("printf '%s\\n' \"$$\" > {pid_file}; exec {sleep} {LONG_SLEEP_SECONDS}");
        let script = format!(
            "{setsid} {sh} -c {} & i=0; while [ ! -s {pid_file} ] && [ $i -lt {PID_FILE_WAIT_STEPS} ]; do sleep 0.05; i=$((i+1)); done; d=$(cat {pid_file}); printf 'pids=%s,%s\\n' \"$$\" \"$d\"; exit 0",
            quote_shell(&inner)
        );
        Some(shell_command(&script))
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
            if let raktar_host::HostEvent::Output {
                process_id: id,
                stream: raktar_host::OutputStream::StandardOutput,
                bytes,
            } = event
                && id == process_id
            {
                buffer.extend_from_slice(&bytes);
                let text = String::from_utf8_lossy(&buffer);
                if let Some(rest) = text.split_once("pids=").map(|(_, rest)| rest)
                    && let Some((line, _)) = rest.split_once(['\r', '\n'])
                    && let Some((agent, child)) = line.split_once(',')
                    && let (Ok(agent), Ok(child)) =
                        (agent.trim().parse::<u32>(), child.trim().parse::<u32>())
                {
                    return (agent, child);
                }
            }
        }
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
        if status.is_err() {
            // Cleanup can race with process exit.
        }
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

    fn pid_file_path(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "raktar-host-agent-exit-{}-{tag}.pid",
            std::process::id()
        ))
    }

    #[tokio::test]
    async fn b143_b144_b151_a46_exit_with_ignoring_child_is_bounded_for_codes() {
        for code in [EXIT_CODE_ZERO, EXIT_CODE_ONE] {
            let mut host = spawn_host(host_config(SHORT_EXIT_READ_TIMEOUT_MS));
            let folder = std::env::temp_dir();
            let command = group_agent(true, &format!("exit {code}"));
            let process_id = started(&host.handle, start_request(command, &folder)).await;
            let (_, child) = wait_for_pids(&mut host.events, process_id).await;
            let guard = ProcessGuard::new(&[child]);
            tokio::time::sleep(Duration::from_millis(ALIVE_CHECK_DELAY_MS)).await;
            assert!(process_alive(child), "ignoring child ended before force");
            let exit_started = tokio::time::Instant::now();
            let exit = call(&host.handle, HostCall::WaitForExit { process_id }).await;
            let elapsed = exit_started.elapsed();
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
            wait_until_gone(&[child]).await;
            drop(guard);
        }
    }

    #[tokio::test]
    async fn b143_b144_b151_a46_exit_with_outside_signal_is_bounded() {
        let mut host = spawn_host(host_config(SHORT_EXIT_READ_TIMEOUT_MS));
        let folder = std::env::temp_dir();
        let command = group_agent(true, "wait $d");
        let process_id = started(&host.handle, start_request(command, &folder)).await;
        let (agent, child) = wait_for_pids(&mut host.events, process_id).await;
        let guard = ProcessGuard::new(&[child]);
        send_signal(agent, "KILL");
        let exit_started = tokio::time::Instant::now();
        let exit = call(&host.handle, HostCall::WaitForExit { process_id }).await;
        let elapsed = exit_started.elapsed();
        assert!(
            matches!(exit, HostReply::ProcessExited { exit_code: None }),
            "unexpected exit reply: {exit:?}"
        );
        assert!(
            elapsed <= bound_ms(SHORT_EXIT_READ_TIMEOUT_MS),
            "signal exit waited past the B151 bound: {elapsed:?}"
        );
        wait_until_gone(&[agent, child]).await;
        drop(guard);
    }

    #[tokio::test]
    async fn b144_b151_a46_exit_stops_wait_when_group_child_ends() {
        let mut host = spawn_host(host_config(END_ON_TERM_LIMIT_MS));
        let folder = std::env::temp_dir();
        let process_id = started(
            &host.handle,
            start_request(group_agent(false, "exit 0"), &folder),
        )
        .await;
        let (_, child) = wait_for_pids(&mut host.events, process_id).await;
        let guard = ProcessGuard::new(&[child]);
        let exit_started = tokio::time::Instant::now();
        let exit = call(&host.handle, HostCall::WaitForExit { process_id }).await;
        let elapsed = exit_started.elapsed();
        assert_eq!(
            exit,
            HostReply::ProcessExited {
                exit_code: Some(EXIT_CODE_ZERO)
            }
        );
        assert!(
            elapsed < Duration::from_millis(END_ON_TERM_EARLY_BOUND_MS),
            "host waited for the full limit after the group ended: {elapsed:?}"
        );
        wait_until_gone(&[child]).await;
        drop(guard);
    }

    #[tokio::test]
    async fn b151_a46_exit_read_bound_holds_for_process_outside_group() {
        let pid_file = pid_file_path("outside");
        // The test starts with no stale pid file.
        let _ = std::fs::remove_file(&pid_file);
        let Some(command) = outside_group_agent(&pid_file) else {
            // macOS has no setsid command, so the check runs only where setsid exists.
            return;
        };
        let mut host = spawn_host(host_config(SHORT_EXIT_READ_TIMEOUT_MS));
        let folder = std::env::temp_dir();
        let process_id = started(&host.handle, start_request(command, &folder)).await;
        let (_, child) = wait_for_pids(&mut host.events, process_id).await;
        let guard = ProcessGuard::new(&[child]);
        assert!(process_alive(child), "outside-group child exited early");
        let exit_started = tokio::time::Instant::now();
        let exit = call(&host.handle, HostCall::WaitForExit { process_id }).await;
        let elapsed = exit_started.elapsed();
        // A leftover temp file does not change the result.
        let _ = std::fs::remove_file(&pid_file);
        assert_eq!(
            exit,
            HostReply::ProcessExited {
                exit_code: Some(EXIT_CODE_ZERO)
            }
        );
        assert!(
            elapsed <= bound_ms(SHORT_EXIT_READ_TIMEOUT_MS),
            "outside-group output held the exit past the B151 bound: {elapsed:?}"
        );
        guard.kill();
        wait_until_gone(&[child]).await;
        drop(guard);
    }
}
