mod support;

use std::path::Path;
use std::time::Duration;

use agent_client_protocol::v1::schema::{RequestPermissionOutcome, RequestPermissionResponse};
use futures::channel::oneshot;
use raktar_provider_acp::{
    AcpConnection, AcpError, AcpOptions, ActivityBody, ActivityItemChange, ActivityStatus,
    ApprovalDecision, ApprovalRequest, MAX_AGENT_LINE_BYTES, PermissionMode, TurnEnd, TurnEvent,
    TurnRequest, TurnStatus, WorkStyle,
};
use serde_json::{Value, json};

use support::timeout::{TestTimeout, timed, with_timeout};
use support::transport::{PipeEnd, run_raw_scenario, write_line};

const SESSION_ID: &str = "spec12-open";
const TOOL_CALL_ID: &str = "call-open-1";
const PERMISSION_ID: &str = "perm-1";
const ALLOW_OPTION_ID: &str = "allow-1";
const INIT_REPLY_TEMPLATE: &str = r#"{"jsonrpc":"2.0","id":__ID__,"result":{"protocolVersion":1,"agentCapabilities":{},"agentInfo":{"name":"raw-agent","version":"1.0.0"}}}"#;
const SHORT_TIMEOUT: Duration = Duration::from_millis(60);
const UNANSWERED_HOLD: Duration = Duration::from_millis(200);
const STOP_CONFIRM_TIMEOUT: Duration = Duration::from_secs(5);

enum PeerAfterPermission {
    ReplyOnAnswer {
        stop_reason: &'static str,
        outcome_tx: Option<oneshot::Sender<RequestPermissionOutcome>>,
    },
    CloseOnSignal {
        close_rx: oneshot::Receiver<()>,
    },
    RecordOutcomeThenDrain {
        outcome_tx: oneshot::Sender<RequestPermissionOutcome>,
    },
}

fn normal_turn() -> TurnRequest {
    TurnRequest {
        message: "Hello".to_owned(),
        model: "model".to_owned(),
        permission_mode: PermissionMode::AskFirst,
        work_style: WorkStyle::Normal,
    }
}

fn short_timeouts() -> AcpOptions {
    AcpOptions {
        initialize_timeout: SHORT_TIMEOUT,
        new_session_timeout: SHORT_TIMEOUT,
        load_session_timeout: SHORT_TIMEOUT,
        resume_session_timeout: SHORT_TIMEOUT,
        delete_timeout: SHORT_TIMEOUT,
        close_session_timeout: SHORT_TIMEOUT,
        stop_confirmation_timeout: SHORT_TIMEOUT,
        cancelled_stop_wait: SHORT_TIMEOUT,
        agent_program: None,
    }
}

fn permission_options() -> Value {
    json!([{
        "optionId": ALLOW_OPTION_ID,
        "name": "Allow once",
        "kind": "allow_once",
    }])
}

fn raw_permission_message(command: &str) -> String {
    json!({
        "jsonrpc": "2.0",
        "id": PERMISSION_ID,
        "method": "session/request_permission",
        "params": {
            "sessionId": SESSION_ID,
            "toolCall": {
                "toolCallId": TOOL_CALL_ID,
                "kind": "execute",
                "rawInput": {"command": command},
            },
            "options": permission_options(),
        },
    })
    .to_string()
}

fn parse_permission_outcome(line: &str) -> Option<RequestPermissionOutcome> {
    let value = serde_json::from_str::<Value>(line).ok()?;
    if value.get("method").is_some() {
        return None;
    }
    let id = value.get("id")?.as_str()?;
    if id != PERMISSION_ID {
        return None;
    }
    let response = serde_json::from_value::<RequestPermissionResponse>(value["result"].clone())
        .expect("permission response");
    Some(response.outcome)
}

async fn read_permission_outcome(peer: &mut PipeEnd) -> Option<RequestPermissionOutcome> {
    while let Some(line) = peer.reader.next_line().await {
        if let Some(outcome) = parse_permission_outcome(&line) {
            return Some(outcome);
        }
    }
    None
}

async fn handle_after_permission(peer: &mut PipeEnd, prompt_id: &Value, mode: PeerAfterPermission) {
    match mode {
        PeerAfterPermission::ReplyOnAnswer {
            stop_reason,
            outcome_tx,
        } => {
            if let Some(outcome) = read_permission_outcome(peer).await
                && let Some(sender) = outcome_tx
                && sender.send(outcome).is_err()
            {
                // The caller already stopped waiting for the outcome.
            }
            let reply = format!(
                r#"{{"jsonrpc":"2.0","id":{prompt_id},"result":{{"stopReason":"{stop_reason}"}}}}"#
            );
            write_line(&mut peer.writer, &reply)
                .await
                .expect("write prompt reply");
        }
        PeerAfterPermission::CloseOnSignal { close_rx } => {
            if close_rx.await.is_err() {
                return;
            }
            peer.writer.close();
        }
        PeerAfterPermission::RecordOutcomeThenDrain { outcome_tx } => {
            if let Some(outcome) = read_permission_outcome(peer).await
                && outcome_tx.send(outcome).is_err()
            {
                // The caller already stopped waiting for the outcome.
            }
        }
    }
    while peer.reader.next_line().await.is_some() {}
}

async fn run_permission_peer(mut peer: PipeEnd, message: String, mode: PeerAfterPermission) {
    let mut mode = Some(mode);
    while let Some(line) = peer.reader.next_line().await {
        let Ok(value) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let (Some(method), Some(id)) = (value["method"].as_str(), value.get("id")) else {
            continue;
        };
        match method {
            "initialize" => {
                let reply = INIT_REPLY_TEMPLATE.replace("__ID__", &id.to_string());
                write_line(&mut peer.writer, &reply)
                    .await
                    .expect("write initialize reply");
            }
            "session/new" => {
                let reply = format!(
                    r#"{{"jsonrpc":"2.0","id":{id},"result":{{"sessionId":"{SESSION_ID}"}}}}"#
                );
                write_line(&mut peer.writer, &reply)
                    .await
                    .expect("write session reply");
            }
            "session/prompt" => {
                write_line(&mut peer.writer, &message)
                    .await
                    .expect("write permission ask");
                if let Some(next_mode) = mode.take() {
                    handle_after_permission(&mut peer, id, next_mode).await;
                }
                return;
            }
            _ => {}
        }
    }
}

async fn start_pending_approval(conn: &mut AcpConnection) -> ApprovalRequest {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR"));
    let _init = conn.initialize().await.expect("initialize");
    let _session = conn.open_session(folder).await.expect("open session");
    conn.start_turn(normal_turn()).await.expect("start turn");
    with_timeout(async {
        loop {
            match conn.next_turn_event().await.expect("turn event") {
                TurnEvent::ApprovalRequest(request) => return request,
                TurnEvent::Activity(_) => {}
                TurnEvent::End(end) => panic!("turn ended before approval: {end:?}"),
            }
        }
    })
    .await
}

async fn assert_wait_stays_open(conn: &mut AcpConnection) {
    let result = timed(conn.next_turn_event(), UNANSWERED_HOLD).await;
    assert!(
        matches!(result, Err(TestTimeout)),
        "pending approval ended before any action"
    );
}

async fn collect_events(conn: &mut AcpConnection) -> Vec<TurnEvent> {
    with_timeout(async {
        let mut events = Vec::new();
        loop {
            let event = conn.next_turn_event().await.expect("turn event");
            let done = matches!(event, TurnEvent::End(_));
            events.push(event);
            if done {
                return events;
            }
        }
    })
    .await
}

fn turn_end(events: &[TurnEvent]) -> &TurnEnd {
    events
        .iter()
        .find_map(|event| match event {
            TurnEvent::End(end) => Some(end),
            _ => None,
        })
        .expect("turn end event")
}

fn error_tag(change: &ActivityItemChange) -> &str {
    match &change.body {
        ActivityBody::Error { tag, .. } => tag,
        other => panic!("expected error body, got {other:?}"),
    }
}

#[test]
// Spec 12 A10, B19, B21: command detail up to the 16 MiB line bound stays whole.
fn spec12_a10_approval_detail_command_at_line_bound_stays_whole() {
    let empty_line = raw_permission_message("");
    let command_len = MAX_AGENT_LINE_BYTES - empty_line.len();
    let long_command = "c".repeat(command_len);
    let line = raw_permission_message(&long_command);
    assert_eq!(line.len(), MAX_AGENT_LINE_BYTES);
    let mode = PeerAfterPermission::ReplyOnAnswer {
        stop_reason: "end_turn",
        outcome_tx: None,
    };
    let (request, end) = run_raw_scenario(
        move |peer| run_permission_peer(peer, line, mode),
        AcpOptions::default(),
        async move |connection| {
            let mut conn = connection.expect("connection");
            let request = start_pending_approval(&mut conn).await;
            conn.answer_approval(&request.request_id, ApprovalDecision::Approve)
                .expect("approve");
            let events = collect_events(&mut conn).await;
            let end = turn_end(&events).clone();
            conn.close().expect("close");
            (request, end)
        },
    );
    assert_eq!(end.status, TurnStatus::Completed);
    assert_eq!(request.prompt.len(), command_len);
    assert!(request.prompt.bytes().all(|byte| byte == b'c'));
}

#[test]
// Spec 12 A11, B22: unanswered approval waits past short timeouts until answered.
fn spec12_a11_pending_approval_waits_past_short_timeouts_then_answer_completes() {
    let mode = PeerAfterPermission::ReplyOnAnswer {
        stop_reason: "end_turn",
        outcome_tx: None,
    };
    let end = run_raw_scenario(
        move |peer| run_permission_peer(peer, raw_permission_message("echo wait"), mode),
        short_timeouts(),
        async move |connection| {
            let mut conn = connection.expect("connection");
            let request = start_pending_approval(&mut conn).await;
            assert_wait_stays_open(&mut conn).await;
            conn.answer_approval(&request.request_id, ApprovalDecision::Approve)
                .expect("approve");
            let events = collect_events(&mut conn).await;
            let end = turn_end(&events).clone();
            conn.close().expect("close");
            end
        },
    );
    assert_eq!(end.status, TurnStatus::Completed);
    assert!(end.error_item.is_none());
}

#[test]
// Spec 12 A11, B22: stop cancels a waiting approval and interrupts the turn.
fn spec12_a11_pending_approval_wait_ends_interrupted_on_stop_turn() {
    let (outcome_tx, outcome_rx) = oneshot::channel();
    let mode = PeerAfterPermission::ReplyOnAnswer {
        stop_reason: "cancelled",
        outcome_tx: Some(outcome_tx),
    };
    let mut options = short_timeouts();
    // Avoid a scheduling race during the stop confirmation reply.
    options.stop_confirmation_timeout = STOP_CONFIRM_TIMEOUT;
    let (end, outcome) = run_raw_scenario(
        move |peer| run_permission_peer(peer, raw_permission_message("echo stop"), mode),
        options,
        async move |connection| {
            let mut conn = connection.expect("connection");
            let _request = start_pending_approval(&mut conn).await;
            assert_wait_stays_open(&mut conn).await;
            conn.stop_turn().await.expect("stop turn");
            let events = collect_events(&mut conn).await;
            let end = turn_end(&events).clone();
            let outcome = with_timeout(outcome_rx).await.expect("cancelled outcome");
            conn.close().expect("close");
            (end, outcome)
        },
    );
    assert_eq!(end.status, TurnStatus::Interrupted);
    assert!(end.error_item.is_none());
    assert_eq!(outcome, RequestPermissionOutcome::Cancelled);
}

#[test]
// Spec 12 A11, B22: transport close ends a waiting approval as transport-closed.
fn spec12_a11_pending_approval_wait_ends_failed_on_transport_close() {
    let (close_tx, close_rx) = oneshot::channel();
    let mode = PeerAfterPermission::CloseOnSignal { close_rx };
    let (end, answer_error) = run_raw_scenario(
        move |peer| run_permission_peer(peer, raw_permission_message("echo exit"), mode),
        short_timeouts(),
        async move |connection| {
            let mut conn = connection.expect("connection");
            let request = start_pending_approval(&mut conn).await;
            assert_wait_stays_open(&mut conn).await;
            close_tx.send(()).expect("signal transport close");
            let events = collect_events(&mut conn).await;
            let end = turn_end(&events).clone();
            let answer_error = conn
                .answer_approval(&request.request_id, ApprovalDecision::Approve)
                .expect_err("closed approval must fail");
            (end, answer_error)
        },
    );
    assert_eq!(end.status, TurnStatus::Failed);
    let error = end.error_item.as_ref().expect("transport error item");
    assert_eq!(error_tag(error), "transport-closed");
    assert_eq!(answer_error, AcpError::RequestNotFound);
}

#[test]
// Driver close_active_turn cancels a waiting approval (not server orderly stop).
fn spec12_driver_close_active_turn_cancels_pending_approval() {
    let (outcome_tx, outcome_rx) = oneshot::channel();
    let mode = PeerAfterPermission::RecordOutcomeThenDrain { outcome_tx };
    let (cancel_error, answer_error, outcome) = run_raw_scenario(
        move |peer| run_permission_peer(peer, raw_permission_message("echo close"), mode),
        short_timeouts(),
        async move |connection| {
            let mut conn = connection.expect("connection");
            let request = start_pending_approval(&mut conn).await;
            assert_wait_stays_open(&mut conn).await;
            let (_changes, cancel_error) = conn.close_active_turn(ActivityStatus::Cancelled);
            let answer_error = conn
                .answer_approval(&request.request_id, ApprovalDecision::Approve)
                .expect_err("cancelled approval must fail");
            let outcome = with_timeout(outcome_rx).await.expect("cancelled outcome");
            conn.close().expect("close");
            (cancel_error, answer_error, outcome)
        },
    );
    assert!(cancel_error.is_none());
    assert_eq!(answer_error, AcpError::RequestNotFound);
    assert_eq!(outcome, RequestPermissionOutcome::Cancelled);
}
