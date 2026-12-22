use std::path::Path;
use std::time::Duration;

use raktar_host::{
    EnvironmentVariable, HostCall, HostConfig, HostErrorTag, HostEvent, HostEvents, HostHandle,
    HostReply, OutputStream, ProcessId, StartProcess, spawn_host,
};
use tokio::time::timeout;

const CALL_TIMEOUT: Duration = Duration::from_secs(10);
const TEST_WAIT_TIMEOUT_MS: u64 = 5_000;
const SHORT_WAIT_TIMEOUT_MS: u64 = 400;
const SHORT_CHUNK_BYTES: usize = 4;

struct TestCommand {
    program: String,
    arguments: Vec<String>,
}

fn shell(script: &str) -> TestCommand {
    if cfg!(windows) {
        TestCommand {
            program: "cmd.exe".to_string(),
            arguments: vec!["/C".to_string(), script.to_string()],
        }
    } else {
        TestCommand {
            program: "sh".to_string(),
            arguments: vec!["-c".to_string(), script.to_string()],
        }
    }
}

fn long_running() -> TestCommand {
    if cfg!(windows) {
        TestCommand {
            program: "ping.exe".to_string(),
            arguments: vec!["-n".to_string(), "30".to_string(), "127.0.0.1".to_string()],
        }
    } else {
        TestCommand {
            program: "sleep".to_string(),
            arguments: vec!["30".to_string()],
        }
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

#[tokio::test]
async fn process_spawns_with_environment_folder_arguments_and_exit_code() {
    let folder = std::env::current_dir().expect("current dir");
    let mut host = spawn_host(host_config(TEST_WAIT_TIMEOUT_MS));
    let script = if cfg!(windows) {
        r"echo %RAKTAR_HOST_TEST_VALUE% & cd & exit /b 7"
    } else {
        r#"printf '%s\n' "$RAKTAR_HOST_TEST_VALUE"; pwd; exit 7"#
    };
    let environment = vec![EnvironmentVariable {
        name: "RAKTAR_HOST_TEST_VALUE".to_string(),
        value: "hello-env".to_string(),
    }];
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
    let reply = call(&host.handle, HostCall::StopProcess { process_id }).await;
    assert_eq!(reply, HostReply::ProcessStopped);
    let reply = call(&host.handle, HostCall::WaitForExit { process_id }).await;
    assert!(
        matches!(reply, HostReply::ProcessExited { .. }),
        "{reply:?}"
    );
}
