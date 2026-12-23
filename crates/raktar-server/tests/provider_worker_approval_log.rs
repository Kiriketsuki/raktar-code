mod common;
mod provider_worker_support;

use std::io;
use std::sync::{Arc, Mutex};

use provider_worker_support::*;
use raktar_messages::{
    ApprovalDecision, PermissionMode, RequestAnswer, RequestAnswerReply, WorkStyle,
};
use raktar_server::provider_worker::{ProviderEvent, ProviderTurnStatus};
use serde_json::json;

#[derive(Clone)]
struct CaptureWriter(Arc<Mutex<Vec<u8>>>);

impl io::Write for CaptureWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().expect("log buffer").extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for CaptureWriter {
    type Writer = CaptureWriter;

    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

fn capture_tracing() -> Arc<Mutex<Vec<u8>>> {
    let captured = Arc::new(Mutex::new(Vec::new()));
    let subscriber = tracing_subscriber::fmt()
        .json()
        .flatten_event(true)
        .with_current_span(false)
        .with_span_list(false)
        .with_target(false)
        .with_ansi(false)
        .with_max_level(tracing::Level::TRACE)
        .with_writer(CaptureWriter(Arc::clone(&captured)))
        .finish();
    tracing::subscriber::set_global_default(subscriber).expect("set tracing subscriber");
    captured
}

async fn save_secret_agent(rig: &WorkerRig, command: &str, input_field: &str) {
    let tool_call = json!({
        "toolCallId": "scripted-tool",
        "title": "Run the tests",
        "kind": "execute",
        "rawInput": {"command": command, "secret": input_field},
    });
    let tool_call_text = tool_call.to_string();
    save_agent(
        rig,
        "cmd-log",
        agent_settings(
            &fake_agent_path(),
            &args(&[
                "--turn-script",
                "full",
                "--raw-permission-tool-call",
                tool_call_text.as_str(),
            ]),
        ),
    )
    .await;
}

async fn run_secret_turn(rig: &WorkerRig, command: &str, input_field: &str) -> String {
    save_secret_agent(rig, command, input_field).await;
    let request = turn_request(
        "thread-log",
        &rig.workspace,
        PermissionMode::AskFirst,
        WorkStyle::Normal,
    );
    let mut events = rig.workers.subscribe();
    let (turn_id, _) = start_accepted(rig, &mut events, request).await;
    let event = next_event(&mut events, |event| {
        matches!(event, ProviderEvent::ApprovalRequested(_))
    })
    .await;
    let ProviderEvent::ApprovalRequested(record) = event else {
        panic!("expected approval record");
    };
    let prompt = record.prompt;
    let reply = rig
        .workers
        .answer_request(RequestAnswer {
            request_id: record.request_id,
            decision: ApprovalDecision::Decline,
        })
        .await;
    assert_eq!(reply, RequestAnswerReply::Answered);
    let (status, error, _items) = wait_turn_end(&mut events, &turn_id).await;
    assert_eq!(status, ProviderTurnStatus::Completed);
    assert!(error.is_none());
    prompt
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 B30, 12 B7 and AGENTS.md: no log line holds the command text or the input.
async fn card_command_and_input_never_reach_a_log_line() {
    let captured = capture_tracing();
    let command = "secret-command-404";
    let input_field = "secret-input-404";
    let rig = start_rig("worker-404-log", fast_config()).await;
    let prompt = run_secret_turn(&rig, command, input_field).await;
    assert_eq!(prompt, command);
    stop_rig(rig).await;
    let text =
        String::from_utf8(captured.lock().expect("log buffer").clone()).expect("log text is utf8");
    for line in text.lines() {
        assert!(!line.contains(command), "log line holds command: {line}");
        assert!(!line.contains(input_field), "log line holds input: {line}");
    }
}
