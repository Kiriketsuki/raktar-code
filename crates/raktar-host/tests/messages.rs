use std::fmt::Debug;

use raktar_host::{
    DEFAULT_STOP_GRACE_MS, EnvironmentVariable, HostCall, HostError, HostErrorTag as Tag,
    HostEvent, HostReply, OutputStream, ProcessId, StartProcess,
};
use serde::Serialize;
use serde::de::DeserializeOwned;

fn assert_round_trip<T>(value: &T)
where
    T: Serialize + DeserializeOwned + PartialEq + Debug,
{
    let text = serde_json::to_string(value).expect("serialize message");
    let decoded: T = serde_json::from_str(&text).expect("deserialize message");
    assert_eq!(&decoded, value, "{text}");
}

#[test]
fn host_messages_survive_json_round_trip() {
    check_calls();
    check_replies();
    check_events();
}

fn check_calls() {
    let process_id = ProcessId(7);
    let calls = vec![
        HostCall::StartProcess(StartProcess {
            program: "agent".to_string(),
            arguments: vec!["--flag".to_string(), "value".to_string()],
            environment: vec![EnvironmentVariable {
                name: "PATH".to_string(),
                value: "/bin".to_string(),
            }],
            working_folder: "/work".to_string(),
        }),
        HostCall::WriteInput {
            process_id,
            bytes: vec![0, 1, 255],
        },
        HostCall::CloseInput { process_id },
        HostCall::StopProcess {
            process_id,
            grace_ms: DEFAULT_STOP_GRACE_MS,
        },
        HostCall::WaitForExit { process_id },
    ];
    for call in &calls {
        assert_round_trip(call);
    }
}

fn check_replies() {
    let process_id = ProcessId(7);
    let replies = vec![
        HostReply::ProcessStarted { process_id },
        HostReply::InputWritten,
        HostReply::InputClosed,
        HostReply::ProcessStopped,
        HostReply::ProcessExited { exit_code: Some(0) },
        HostReply::ProcessExited { exit_code: None },
        HostReply::Error {
            error: HostError::new(Tag::ProcessWaitTimeout),
        },
    ];
    for reply in &replies {
        assert_round_trip(reply);
    }
}

fn check_events() {
    let process_id = ProcessId(7);
    let events = vec![
        HostEvent::Output {
            process_id,
            stream: OutputStream::StandardOutput,
            bytes: vec![104, 105],
        },
        HostEvent::Output {
            process_id,
            stream: OutputStream::StandardError,
            bytes: vec![0, 255],
        },
        HostEvent::Exited {
            process_id,
            exit_code: Some(7),
        },
        HostEvent::Exited {
            process_id,
            exit_code: None,
        },
    ];
    for event in &events {
        assert_round_trip(event);
    }
}

#[test]
fn host_error_tags_are_stable_kebab_case_values() {
    let cases = [
        (Tag::InvalidProgram, "invalid-program"),
        (Tag::InvalidArgument, "invalid-argument"),
        (Tag::InvalidEnvironment, "invalid-environment"),
        (Tag::InvalidWorkingFolder, "invalid-working-folder"),
        (Tag::HostUnavailable, "host-unavailable"),
        (Tag::ProcessNotFound, "process-not-found"),
        (Tag::ProcessStartFailed, "process-start-failed"),
        (Tag::ProcessInputClosed, "process-input-closed"),
        (Tag::ProcessInputQueueFull, "process-input-queue-full"),
        (Tag::ProcessInputWriteFailed, "process-input-write-failed"),
        (Tag::ProcessStopFailed, "process-stop-failed"),
        (Tag::ProcessWaitFailed, "process-wait-failed"),
        (Tag::ProcessWaitTimeout, "process-wait-timeout"),
        (Tag::ExecutableEmpty, "executable-empty"),
        (Tag::ExecutableNotFound, "executable-not-found"),
        (Tag::ExecutableNotRunnable, "executable-not-runnable"),
        (Tag::BatchFileUnsupported, "batch-file-unsupported"),
        (Tag::ExecutableCheckFailed, "executable-check-failed"),
    ];
    for (tag, expected) in cases {
        assert_eq!(tag.as_str(), expected);
        let json = serde_json::to_string(&tag).expect("serialize error tag");
        assert_eq!(json, format!("\"{expected}\""));
        let error = HostError::new(tag);
        assert_eq!(error.tag(), tag);
        assert_eq!(error.message(), tag.message());
        assert!(!error.message().is_empty());
        assert_round_trip(&error);
    }
}

#[test]
fn debug_text_redacts_environment_values() {
    const SECRET: &str = "secret-value-for-debug";
    let variable = EnvironmentVariable {
        name: "API_KEY".to_string(),
        value: SECRET.to_string(),
    };
    let request = StartProcess {
        program: "agent".to_string(),
        arguments: vec!["--flag".to_string()],
        environment: vec![variable.clone()],
        working_folder: "/work".to_string(),
    };
    let call = HostCall::StartProcess(request.clone());
    for text in [
        format!("{variable:?}"),
        format!("{request:?}"),
        format!("{call:?}"),
    ] {
        assert!(text.contains("API_KEY"), "{text}");
        assert!(text.contains("[redacted]"), "{text}");
        assert!(!text.contains(SECRET), "{text}");
    }
    const OUTPUT: &[u8] = b"secret-tool-output-bytes";
    let event = HostEvent::Output {
        process_id: ProcessId(7),
        stream: OutputStream::StandardOutput,
        bytes: OUTPUT.to_vec(),
    };
    let text = format!("{event:?}");
    assert!(text.contains("ProcessId(7)"), "{text}");
    assert!(text.contains("StandardOutput"), "{text}");
    assert!(text.contains(&OUTPUT.len().to_string()), "{text}");
    assert!(!text.contains("secret-tool-output-bytes"), "{text}");
}
