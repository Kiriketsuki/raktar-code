use std::path::Path;
use std::time::Duration;

use raktar_host::{
    DEFAULT_STOP_GRACE_MS, EnvironmentVariable, HostCall, HostConfig, HostErrorTag, HostEvent,
    HostEvents, HostHandle, HostReply, OutputStream, ProcessId, StartProcess, resolve_executable,
    spawn_host,
};
use tokio::time::timeout;

const CALL_TIMEOUT: Duration = Duration::from_secs(10);
const TEST_WAIT_TIMEOUT_MS: u64 = 5_000;
const SHORT_WAIT_TIMEOUT_MS: u64 = 400;
const SHORT_CHUNK_BYTES: usize = 4;
const LARGE_INPUT_BYTES: usize = 1024 * 1024;
const INPUT_CALL_TIMEOUT: Duration = Duration::from_millis(200);
const OTHER_PROCESS_TIMEOUT: Duration = Duration::from_secs(2);
const DESCENDANT_WAIT_BOUND: Duration = Duration::from_secs(3);
const DESCENDANT_PING_COUNT: &str = "3";
const DESCENDANT_SLEEP_SECONDS: &str = "2";

struct TestCommand {
    program: String,
    arguments: Vec<String>,
}

fn shell(script: &str) -> TestCommand {
    if cfg!(windows) {
        TestCommand {
            program: resolve_program("cmd.exe"),
            arguments: vec!["/C".to_string(), script.to_string()],
        }
    } else {
        TestCommand {
            program: resolve_program("sh"),
            arguments: vec!["-c".to_string(), script.to_string()],
        }
    }
}

fn long_running() -> TestCommand {
    if cfg!(windows) {
        TestCommand {
            program: resolve_program("ping.exe"),
            arguments: vec!["-n".to_string(), "30".to_string(), "127.0.0.1".to_string()],
        }
    } else {
        TestCommand {
            program: resolve_program("sleep"),
            arguments: vec!["30".to_string()],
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

fn descendant_only() -> TestCommand {
    if cfg!(windows) {
        let ping = resolve_program("ping.exe");
        shell(&format!(
            "start /B {ping} -n {DESCENDANT_PING_COUNT} 127.0.0.1"
        ))
    } else {
        let sleep = resolve_program("sleep");
        shell(&format!("'{sleep}' {DESCENDANT_SLEEP_SECONDS} &"))
    }
}

fn parent_with_descendant() -> TestCommand {
    if cfg!(windows) {
        let ping = resolve_program("ping.exe");
        shell(&format!(
            "start /B {ping} -n {DESCENDANT_PING_COUNT} 127.0.0.1 & echo ready & {ping} -n {DESCENDANT_PING_COUNT} 127.0.0.1"
        ))
    } else {
        let sleep = resolve_program("sleep");
        shell(&format!(
            "'{sleep}' {DESCENDANT_SLEEP_SECONDS} & echo ready; '{sleep}' {DESCENDANT_SLEEP_SECONDS}"
        ))
    }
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
        remove_environment: vec!["RAKTAR_HOST_REMOVED".to_string()],
        working_folder: working_folder.to_string_lossy().into_owned(),
    })
}

fn host_config(wait_timeout_ms: u64) -> HostConfig {
    HostConfig {
        wait_timeout_ms,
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

async fn collect_events(
    events: &mut HostEvents,
    process_id: ProcessId,
) -> (Vec<u8>, Vec<u8>, Option<Option<i32>>) {
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let mut exit = None;
    while exit.is_none() {
        let event = timeout(CALL_TIMEOUT, events.recv())
            .await
            .expect("event arrived")
            .expect("event stream open");
        match event {
            HostEvent::Output {
                process_id: id,
                stream,
                bytes,
            } if id == process_id => match stream {
                OutputStream::StandardOutput => stdout.extend_from_slice(&bytes),
                OutputStream::StandardError => stderr.extend_from_slice(&bytes),
            },
            HostEvent::Exited {
                process_id: id,
                exit_code,
            } if id == process_id => exit = Some(exit_code),
            _ => {}
        }
    }
    (stdout, stderr, exit)
}

async fn write_until_queue_full(handle: &HostHandle, process_id: ProcessId) -> bool {
    let payload = vec![b'x'; LARGE_INPUT_BYTES];
    for _ in 0..4 {
        let write = HostCall::WriteInput {
            process_id,
            bytes: payload.clone(),
        };
        match timeout(INPUT_CALL_TIMEOUT, handle.call(write)).await {
            Ok(HostReply::Error { error })
                if error.tag() == HostErrorTag::ProcessInputQueueFull =>
            {
                return true;
            }
            Ok(_) | Err(_) => {}
        }
    }
    false
}

async fn wait_for_output(events: &mut HostEvents, process_id: ProcessId, needle: &str) {
    loop {
        let event = timeout(CALL_TIMEOUT, events.recv())
            .await
            .expect("event arrived")
            .expect("event stream open");
        if let HostEvent::Output {
            process_id: id,
            bytes,
            ..
        } = event
            && id == process_id
            && String::from_utf8_lossy(&bytes).contains(needle)
        {
            return;
        }
    }
}

#[tokio::test]
async fn process_spawns_with_environment_folder_arguments_and_exit_code() {
    let folder = std::env::current_dir().expect("current dir");
    let mut host = spawn_host(host_config(TEST_WAIT_TIMEOUT_MS));
    let script = if cfg!(windows) {
        r"echo %RAKTAR_HOST_TEST_VALUE% & echo [%RAKTAR_HOST_REMOVED%] & cd & exit /b 7"
    } else {
        r#"printf '%s\n' "$RAKTAR_HOST_TEST_VALUE"; printf '[%s]\n' "$RAKTAR_HOST_REMOVED"; pwd; exit 7"#
    };
    let environment = vec![
        EnvironmentVariable {
            name: "RAKTAR_HOST_TEST_VALUE".to_string(),
            value: "hello-env".to_string(),
        },
        EnvironmentVariable {
            name: "RAKTAR_HOST_REMOVED".to_string(),
            value: "secret-value".to_string(),
        },
    ];
    let process_id = started(
        &host.handle,
        start_request(shell(script), &folder, environment),
    )
    .await;
    let reply = call(&host.handle, HostCall::WaitForExit { process_id }).await;
    assert_eq!(reply, HostReply::ProcessExited { exit_code: Some(7) });
    let (stdout, _stderr, exit) = collect_events(&mut host.events, process_id).await;
    assert_eq!(exit, Some(Some(7)));
    let text = String::from_utf8_lossy(&stdout);
    assert!(text.contains("hello-env"), "{text}");
    assert!(!text.contains("secret-value"), "{text}");
    let folder_name = folder
        .file_name()
        .expect("folder name")
        .to_string_lossy()
        .into_owned();
    assert!(text.contains(&folder_name), "{text}");
}

#[tokio::test]
async fn process_pipes_write_input_close_and_read_stdout_stderr() {
    let mut host = spawn_host(HostConfig {
        wait_timeout_ms: TEST_WAIT_TIMEOUT_MS,
        output_chunk_bytes: SHORT_CHUNK_BYTES,
        ..HostConfig::default()
    });
    let folder = std::env::temp_dir();
    let script = if cfg!(windows) {
        r"echo out & echo err 1>&2 & findstr /R .*"
    } else {
        r#"printf 'out\n'; printf 'err\n' >&2; cat"#
    };
    let process_id = started(
        &host.handle,
        start_request(shell(script), &folder, Vec::new()),
    )
    .await;
    let reply = call(
        &host.handle,
        HostCall::WriteInput {
            process_id,
            bytes: b"hello\r\nworld\r\n".to_vec(),
        },
    )
    .await;
    assert_eq!(reply, HostReply::InputWritten);
    let reply = call(&host.handle, HostCall::CloseInput { process_id }).await;
    assert_eq!(reply, HostReply::InputClosed);
    let reply = call(&host.handle, HostCall::WaitForExit { process_id }).await;
    assert_eq!(reply, HostReply::ProcessExited { exit_code: Some(0) });
    let (stdout, stderr, exit) = collect_events(&mut host.events, process_id).await;
    assert_eq!(exit, Some(Some(0)));
    let stdout = String::from_utf8_lossy(&stdout);
    let stderr = String::from_utf8_lossy(&stderr);
    assert!(stdout.contains("out"), "{stdout}");
    assert!(stdout.contains("hello"), "{stdout}");
    assert!(stdout.contains("world"), "{stdout}");
    assert!(stderr.contains("err"), "{stderr}");
}

#[tokio::test]
async fn process_wait_times_out_and_stop_ends_process() {
    let host = spawn_host(host_config(SHORT_WAIT_TIMEOUT_MS));
    let folder = std::env::temp_dir();
    let process_id = started(
        &host.handle,
        start_request(long_running(), &folder, Vec::new()),
    )
    .await;
    let reply = call(&host.handle, HostCall::WaitForExit { process_id }).await;
    let HostReply::Error { error } = reply else {
        panic!("wait did not time out: {reply:?}");
    };
    assert_eq!(error.tag(), HostErrorTag::ProcessWaitTimeout);
    assert_eq!(error.tag().as_str(), "process-wait-timeout");
    let reply = call(
        &host.handle,
        HostCall::StopProcess {
            process_id,
            grace_ms: DEFAULT_STOP_GRACE_MS,
        },
    )
    .await;
    assert_eq!(reply, HostReply::ProcessStopped);
    let reply = call(&host.handle, HostCall::WaitForExit { process_id }).await;
    assert!(
        matches!(reply, HostReply::ProcessExited { .. }),
        "{reply:?}"
    );
}

#[tokio::test]
async fn process_input_queue_full_does_not_block_other_processes() {
    let host = spawn_host(HostConfig {
        wait_timeout_ms: TEST_WAIT_TIMEOUT_MS,
        input_capacity: 1,
        ..HostConfig::default()
    });
    let folder = std::env::temp_dir();
    let blocked = started(
        &host.handle,
        start_request(long_running(), &folder, Vec::new()),
    )
    .await;
    assert!(
        write_until_queue_full(&host.handle, blocked).await,
        "input queue did not report full"
    );
    let script = if cfg!(windows) { "exit /b 0" } else { "exit 0" };
    let second = timeout(
        OTHER_PROCESS_TIMEOUT,
        started(
            &host.handle,
            start_request(shell(script), &folder, Vec::new()),
        ),
    )
    .await
    .expect("second process starts in time");
    let reply = timeout(
        OTHER_PROCESS_TIMEOUT,
        host.handle
            .call(HostCall::WaitForExit { process_id: second }),
    )
    .await
    .expect("second process answers in time");
    assert_eq!(reply, HostReply::ProcessExited { exit_code: Some(0) });
    let stop = timeout(
        OTHER_PROCESS_TIMEOUT,
        host.handle.call(HostCall::StopProcess {
            process_id: blocked,
            grace_ms: DEFAULT_STOP_GRACE_MS,
        }),
    )
    .await
    .expect("stop call answers in time");
    assert_eq!(stop, HostReply::ProcessStopped);
}

#[tokio::test]
async fn a1_exit_report_waits_bounded_for_descendant_pipes() {
    let mut host = spawn_host(host_config(TEST_WAIT_TIMEOUT_MS));
    let folder = std::env::temp_dir();
    let process_id = started(
        &host.handle,
        start_request(descendant_only(), &folder, Vec::new()),
    )
    .await;
    let reply = timeout(
        DESCENDANT_WAIT_BOUND,
        host.handle.call(HostCall::WaitForExit { process_id }),
    )
    .await
    .expect("wait answers within the bound");
    assert_eq!(reply, HostReply::ProcessExited { exit_code: Some(0) });
    let (_stdout, _stderr, exit) = timeout(
        DESCENDANT_WAIT_BOUND,
        collect_events(&mut host.events, process_id),
    )
    .await
    .expect("exit event arrives");
    assert_eq!(exit, Some(Some(0)));
    let stop = timeout(
        OTHER_PROCESS_TIMEOUT,
        host.handle.call(HostCall::StopProcess {
            process_id,
            grace_ms: DEFAULT_STOP_GRACE_MS,
        }),
    )
    .await
    .expect("stop call gets a reply");
    assert!(
        matches!(stop, HostReply::ProcessStopped | HostReply::Error { .. }),
        "{stop:?}"
    );
}

#[tokio::test]
async fn a1_stop_with_descendant_gets_reply_and_exit_event() {
    let mut host = spawn_host(host_config(TEST_WAIT_TIMEOUT_MS));
    let folder = std::env::temp_dir();
    let process_id = started(
        &host.handle,
        start_request(parent_with_descendant(), &folder, Vec::new()),
    )
    .await;
    wait_for_output(&mut host.events, process_id, "ready").await;
    let reply = timeout(
        DESCENDANT_WAIT_BOUND,
        host.handle.call(HostCall::StopProcess {
            process_id,
            grace_ms: DEFAULT_STOP_GRACE_MS,
        }),
    )
    .await
    .expect("stop answers within the bound");
    assert_eq!(reply, HostReply::ProcessStopped);
    let (_stdout, _stderr, exit) = timeout(
        DESCENDANT_WAIT_BOUND,
        collect_events(&mut host.events, process_id),
    )
    .await
    .expect("exit event arrives within the bound");
    assert!(exit.is_some(), "missing terminal event");
}

#[tokio::test]
async fn a3_start_accepts_absolute_program_and_working_folder_only() {
    let host = spawn_host(host_config(TEST_WAIT_TIMEOUT_MS));
    let folder = std::env::current_dir().expect("current dir");
    let absolute_program = if cfg!(windows) {
        resolve_program("cmd.exe")
    } else {
        resolve_program("sh")
    };
    let arguments = if cfg!(windows) {
        vec!["/C".to_string(), "exit /b 0".to_string()]
    } else {
        vec!["-c".to_string(), "exit 0".to_string()]
    };
    let relative_program = if cfg!(windows) { "cmd.exe" } else { "sh" };
    let reply = call(
        &host.handle,
        HostCall::StartProcess(StartProcess {
            program: relative_program.to_string(),
            arguments: arguments.clone(),
            environment: Vec::new(),
            remove_environment: Vec::new(),
            working_folder: folder.to_string_lossy().into_owned(),
        }),
    )
    .await;
    let HostReply::Error { error } = reply else {
        panic!("relative program accepted: {reply:?}");
    };
    assert_eq!(error.tag(), HostErrorTag::InvalidProgram);
    let reply = call(
        &host.handle,
        HostCall::StartProcess(StartProcess {
            program: absolute_program,
            arguments,
            environment: Vec::new(),
            remove_environment: Vec::new(),
            working_folder: "relative-folder".to_string(),
        }),
    )
    .await;
    let HostReply::Error { error } = reply else {
        panic!("relative working folder accepted: {reply:?}");
    };
    assert_eq!(error.tag(), HostErrorTag::InvalidWorkingFolder);
}

#[cfg(windows)]
#[tokio::test]
async fn a3_start_refuses_windows_batch_files() {
    let host = spawn_host(host_config(TEST_WAIT_TIMEOUT_MS));
    let folder = std::env::current_dir().expect("current dir");
    let base = std::env::temp_dir().join(format!("raktar-host-batch-{}", std::process::id()));
    for extension in ["bat", "cmd"] {
        let path = base.with_extension(extension);
        std::fs::write(&path, b"@echo off\r\n").expect("write batch file");
        let reply = call(
            &host.handle,
            HostCall::StartProcess(StartProcess {
                program: path.to_string_lossy().into_owned(),
                arguments: Vec::new(),
                environment: Vec::new(),
                remove_environment: Vec::new(),
                working_folder: folder.to_string_lossy().into_owned(),
            }),
        )
        .await;
        let _ = std::fs::remove_file(&path);
        let HostReply::Error { error } = reply else {
            panic!("batch file accepted: {reply:?}");
        };
        assert_eq!(error.tag(), HostErrorTag::BatchFileUnsupported);
    }
}
