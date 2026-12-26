mod support;

use std::path::Path;
use std::time::{Duration, Instant};

use agent_client_protocol::v1::schema::{SessionUpdate, StopReason, ToolCall, ToolCallStatus};
use futures::channel::oneshot;
use raktar_provider_acp::{
    AcpConnection, AcpError, AcpOptions, ActivityBody, ActivityItemChange, ActivityKind,
    ActivityStatus, PermissionMode, TurnEnd, TurnEvent, TurnRequest, TurnStatus, WorkStyle,
};
use support::scripted::ScriptOptions;
use support::timeout::{TestTimeout, WAIT_PAST_TEST_TIMEOUT, timed, with_timeout};
use support::transport::{PipeEnd, run_raw_scenario, write_line};
use support::turn::{TurnScript, run_turn_scenario, text_chunk};

// Four second wait with two 1.2 second drops gives wide margin and catches reset timers.
const CANCEL_WAIT_DEADLINE: Duration = Duration::from_secs(4);
const DROP_WAIT_DEADLINE: Duration = Duration::from_millis(1_200);
const MIN_DEADLINE_ELAPSED: Duration = Duration::from_millis(3_500);
const MAX_DEADLINE_ELAPSED: Duration = Duration::from_millis(5_600);
// Long enough for one 50 ms drop to run with wide headroom before completion.
const CANCEL_WAIT_TOOL: Duration = Duration::from_secs(2);
const STOP_TIMEOUT_SHORT: Duration = Duration::from_millis(300);
const DROP_WAIT_SHORT: Duration = Duration::from_millis(50);
const MAX_STOP_ELAPSED: Duration = Duration::from_secs(10);
const TRANSPORT_POLL_DELAY: Duration = Duration::from_millis(5);
const SESSION_ID: &str = "native-gated-exit";
const TOOL_ID: &str = "tool-cancel-1";
const TOOL_TITLE: &str = "Running tool";
const INITIALIZE_REPLY: &str = r#"{"jsonrpc":"2.0","id":"__ID__","result":{"protocolVersion":1,"agentCapabilities":{},"agentInfo":{"name":"raw-agent","version":"1.0.0"}}}"#;
const PARTIAL_UPDATE: &str = r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"native-gated-exit","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"partial"}}}}"#;

fn normal(model: &str) -> TurnRequest {
    TurnRequest {
        message: "Hello".to_owned(),
        model: model.to_owned(),
        permission_mode: PermissionMode::Unrestricted,
        work_style: WorkStyle::Normal,
    }
}

fn error_tag(change: &ActivityItemChange) -> &str {
    match &change.body {
        ActivityBody::Error { tag, .. } => tag,
        other => panic!("expected error body, got {other:?}"),
    }
}

fn extract_json_string<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let needle = format!("\"{key}\":\"");
    let start = line.find(&needle)? + needle.len();
    let rest = &line[start..];
    let end = rest.find('"')?;
    Some(&rest[..end])
}

async fn read_partial_event(connection: &mut AcpConnection) {
    let event = with_timeout(connection.next_turn_event())
        .await
        .expect("partial turn event");
    match event {
        TurnEvent::Activity(change) => match change.body {
            ActivityBody::TextPart { text } => assert_eq!(text, "partial"),
            other => panic!("expected text part body, got {other:?}"),
        },
        other => panic!("expected activity event, got {other:?}"),
    }
}

async fn read_tool_start_id(connection: &mut AcpConnection) -> String {
    let event = with_timeout(connection.next_turn_event())
        .await
        .expect("tool start event");
    match event {
        TurnEvent::Activity(change) => {
            assert_eq!(change.kind, ActivityKind::OtherTool);
            assert_eq!(change.status, ActivityStatus::Running);
            change.item_id
        }
        other => panic!("expected tool activity event, got {other:?}"),
    }
}

async fn collect_events(connection: &mut AcpConnection) -> (Vec<TurnEvent>, TurnEnd) {
    with_timeout(async {
        let mut events = Vec::new();
        loop {
            let event = connection.next_turn_event().await.expect("turn event");
            if let TurnEvent::End(end) = event {
                return (events, end);
            }
            events.push(event);
        }
    })
    .await
}

async fn collect_end(connection: &mut AcpConnection) -> TurnEnd {
    collect_events(connection).await.1
}

async fn wait_transport_closed(connection: &AcpConnection) {
    with_timeout(async {
        while !connection.is_transport_closed() {
            let (done_tx, done_rx) = oneshot::channel();
            std::thread::spawn(move || {
                std::thread::sleep(TRANSPORT_POLL_DELAY);
                let _ = done_tx.send(());
            });
            let _ = done_rx.await;
        }
    })
    .await;
}

fn assert_tool_closed(events: &[TurnEvent], item_id: &str, expected: ActivityStatus) {
    let closed = events.iter().find_map(|event| match event {
        TurnEvent::Activity(change) if change.item_id == item_id => Some(change),
        _ => None,
    });
    let change = closed.expect("closing tool activity item");
    assert_eq!(change.kind, ActivityKind::OtherTool);
    assert_eq!(change.status, expected);
    assert!(!change.streaming);
}

fn open_tool_script() -> ScriptOptions {
    ScriptOptions {
        turn: TurnScript::Updates {
            updates: vec![SessionUpdate::ToolCall(
                ToolCall::new(TOOL_ID, TOOL_TITLE).status(ToolCallStatus::InProgress),
            )],
            stop_reason: StopReason::Cancelled,
        },
        ..ScriptOptions::default()
    }
}

async fn raw_gated_exit_peer(mut peer: PipeEnd, close_rx: oneshot::Receiver<()>) {
    while let Some(line) = peer.reader.next_line().await {
        let (Some(method), Some(id)) = (
            extract_json_string(&line, "method"),
            extract_json_string(&line, "id"),
        ) else {
            continue;
        };
        match method {
            "initialize" => {
                let response = INITIALIZE_REPLY.replace("__ID__", id);
                write_line(&mut peer.writer, &response)
                    .await
                    .expect("write initialize response");
            }
            "session/new" => {
                let response = format!(
                    "{{\"jsonrpc\":\"2.0\",\"id\":\"{id}\",\"result\":{{\"sessionId\":\"{SESSION_ID}\"}}}}"
                );
                write_line(&mut peer.writer, &response)
                    .await
                    .expect("write session response");
            }
            "session/prompt" => {
                write_line(&mut peer.writer, PARTIAL_UPDATE)
                    .await
                    .expect("write partial update");
                let response = format!(
                    "{{\"jsonrpc\":\"2.0\",\"id\":\"{id}\",\"result\":{{\"stopReason\":\"cancelled\"}}}}"
                );
                write_line(&mut peer.writer, &response)
                    .await
                    .expect("write prompt response");
                let _ = close_rx.await;
                peer.writer.close();
                while peer.reader.next_line().await.is_some() {}
                return;
            }
            _ => {}
        }
    }
}

#[test]
fn spec05_e8_next_turn_event_keeps_cancelled_reply_after_drop_mid_wait() {
    let options = AcpOptions {
        cancelled_stop_wait: CANCEL_WAIT_DEADLINE,
        ..AcpOptions::default()
    };
    let script = ScriptOptions {
        turn: TurnScript::Updates {
            updates: vec![text_chunk("partial")],
            stop_reason: StopReason::Cancelled,
        },
        ..ScriptOptions::default()
    };
    let ((end, elapsed), _log) = run_turn_scenario(script, options, async |connection, _| {
        connection
            .start_turn(normal("model"))
            .await
            .expect("start turn");
        read_partial_event(connection).await;
        let started = Instant::now();
        let first_drop = timed(connection.next_turn_event(), DROP_WAIT_DEADLINE).await;
        assert!(matches!(first_drop, Err(TestTimeout)));
        let second_drop = timed(connection.next_turn_event(), DROP_WAIT_DEADLINE).await;
        assert!(matches!(second_drop, Err(TestTimeout)));
        let end = collect_end(connection).await;
        (end, started.elapsed())
    });
    assert_eq!(end.status, TurnStatus::Cancelled);
    assert!(end.error_item.is_none());
    assert!(elapsed >= MIN_DEADLINE_ELAPSED);
    // Fails if each drop starts a fresh cancel wait timer.
    assert!(elapsed <= MAX_DEADLINE_ELAPSED);
}

#[test]
fn spec05_e8_next_turn_event_detects_agent_exit_after_drop_mid_wait() {
    let options = AcpOptions {
        cancelled_stop_wait: WAIT_PAST_TEST_TIMEOUT,
        ..AcpOptions::default()
    };
    let (close_tx, close_rx) = oneshot::channel();
    let folder = Path::new(env!("CARGO_MANIFEST_DIR"));
    let end = run_raw_scenario(move |peer| raw_gated_exit_peer(peer, close_rx), options, {
        let folder = folder.to_path_buf();
        async move |connection: Result<AcpConnection, AcpError>| {
            let mut connection = connection.expect("connection");
            let _initialize = connection.initialize().await.expect("initialize");
            let _session = connection.open_session(&folder).await.expect("session");
            connection
                .start_turn(normal("model"))
                .await
                .expect("start turn");
            read_partial_event(&mut connection).await;
            let dropped = timed(connection.next_turn_event(), DROP_WAIT_SHORT).await;
            assert!(matches!(dropped, Err(TestTimeout)));
            close_tx.send(()).expect("signal peer exit");
            collect_end(&mut connection).await
        }
    });
    assert_eq!(end.status, TurnStatus::Failed);
    let error = end.error_item.expect("error item");
    assert_eq!(error_tag(&error), "transport-closed");
}

#[test]
fn spec05_a8_b28_e8_stop_turn_during_cancelled_wait_ends_turn_interrupted() {
    let options = AcpOptions {
        cancelled_stop_wait: WAIT_PAST_TEST_TIMEOUT,
        stop_confirmation_timeout: STOP_TIMEOUT_SHORT,
        ..AcpOptions::default()
    };
    let script = ScriptOptions {
        turn: TurnScript::Updates {
            updates: vec![text_chunk("partial")],
            stop_reason: StopReason::Cancelled,
        },
        ..ScriptOptions::default()
    };
    let ((end, stop_elapsed), _log) = run_turn_scenario(script, options, async |connection, _| {
        connection
            .start_turn(normal("model"))
            .await
            .expect("start turn");
        read_partial_event(connection).await;
        let dropped = timed(connection.next_turn_event(), DROP_WAIT_SHORT).await;
        assert!(matches!(dropped, Err(TestTimeout)));
        let stop_started = Instant::now();
        connection
            .stop_turn()
            .await
            .expect("stop during cancelled wait");
        let end = collect_end(connection).await;
        (end, stop_started.elapsed())
    });
    assert_eq!(end.status, TurnStatus::Interrupted);
    assert!(end.error_item.is_none());
    assert!(stop_elapsed < MAX_STOP_ELAPSED);
}

#[test]
fn spec05_b29_e8_cancelled_wait_closes_open_tool() {
    let options = AcpOptions {
        cancelled_stop_wait: CANCEL_WAIT_TOOL,
        ..AcpOptions::default()
    };
    let ((item_id, events, end), _log) =
        run_turn_scenario(open_tool_script(), options, async |connection, _| {
            connection
                .start_turn(normal("model"))
                .await
                .expect("start turn");
            let item_id = read_tool_start_id(connection).await;
            let dropped = timed(connection.next_turn_event(), DROP_WAIT_SHORT).await;
            assert!(matches!(dropped, Err(TestTimeout)));
            let (events, end) = collect_events(connection).await;
            (item_id, events, end)
        });
    assert_eq!(end.status, TurnStatus::Cancelled);
    assert!(end.error_item.is_none());
    assert_tool_closed(&events, &item_id, ActivityStatus::Cancelled);
}

#[test]
fn spec05_b29_e8_stop_during_cancelled_wait_closes_open_tool() {
    let options = AcpOptions {
        cancelled_stop_wait: WAIT_PAST_TEST_TIMEOUT,
        stop_confirmation_timeout: STOP_TIMEOUT_SHORT,
        ..AcpOptions::default()
    };
    let ((item_id, events, end), _log) =
        run_turn_scenario(open_tool_script(), options, async |connection, _| {
            connection
                .start_turn(normal("model"))
                .await
                .expect("start turn");
            let item_id = read_tool_start_id(connection).await;
            let dropped = timed(connection.next_turn_event(), DROP_WAIT_SHORT).await;
            assert!(matches!(dropped, Err(TestTimeout)));
            connection
                .stop_turn()
                .await
                .expect("stop during cancelled wait");
            let (events, end) = collect_events(connection).await;
            (item_id, events, end)
        });
    assert_eq!(end.status, TurnStatus::Interrupted);
    assert!(end.error_item.is_none());
    assert_tool_closed(&events, &item_id, ActivityStatus::Interrupted);
}

#[test]
fn spec05_e8_stop_during_cancelled_wait_after_agent_exit_returns_transport_closed() {
    let options = AcpOptions {
        cancelled_stop_wait: WAIT_PAST_TEST_TIMEOUT,
        stop_confirmation_timeout: STOP_TIMEOUT_SHORT,
        ..AcpOptions::default()
    };
    let (close_tx, close_rx) = oneshot::channel();
    let folder = Path::new(env!("CARGO_MANIFEST_DIR"));
    let (stop_error, end) =
        run_raw_scenario(move |peer| raw_gated_exit_peer(peer, close_rx), options, {
            let folder = folder.to_path_buf();
            async move |connection: Result<AcpConnection, AcpError>| {
                let mut connection = connection.expect("connection");
                let _initialize = connection.initialize().await.expect("initialize");
                let _session = connection.open_session(&folder).await.expect("session");
                connection
                    .start_turn(normal("model"))
                    .await
                    .expect("start turn");
                read_partial_event(&mut connection).await;
                let dropped = timed(connection.next_turn_event(), DROP_WAIT_SHORT).await;
                assert!(matches!(dropped, Err(TestTimeout)));
                close_tx.send(()).expect("signal peer exit");
                wait_transport_closed(&connection).await;
                let stop_error = connection
                    .stop_turn()
                    .await
                    .expect_err("stop after agent exit");
                let end = collect_end(&mut connection).await;
                (stop_error, end)
            }
        });
    assert_eq!(stop_error, AcpError::TransportClosed);
    assert_eq!(end.status, TurnStatus::Failed);
    let error = end.error_item.expect("error item");
    assert_eq!(error_tag(&error), "transport-closed");
}
