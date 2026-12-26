mod support;

use std::path::Path;
use std::time::{Duration, Instant};

use agent_client_protocol::v1::schema::StopReason;
use futures::channel::oneshot;
use raktar_provider_acp::{
    AcpConnection, AcpError, AcpOptions, ActivityBody, ActivityItemChange, PermissionMode, TurnEnd,
    TurnEvent, TurnRequest, TurnStatus, WorkStyle,
};
use support::scripted::ScriptOptions;
use support::timeout::{TestTimeout, timed, with_timeout};
use support::transport::{PipeEnd, run_raw_scenario, write_line};
use support::turn::{TurnScript, run_turn_scenario, text_chunk};

const CANCEL_WAIT_SHORT: Duration = Duration::from_millis(300);
const CANCEL_WAIT_LONG: Duration = Duration::from_millis(800);
const CANCEL_WAIT_FULL: Duration = Duration::from_secs(3);
const STOP_TIMEOUT_SHORT: Duration = Duration::from_millis(300);
const DROP_WAIT_SHORT: Duration = Duration::from_millis(50);
const DROP_WAIT_TWICE: Duration = Duration::from_millis(60);
const EXIT_DELAY: Duration = Duration::from_millis(150);
const MIN_CANCEL_ELAPSED: Duration = Duration::from_millis(250);
const MAX_STOP_ELAPSED: Duration = Duration::from_secs(1);
const DELAY_THREAD_NAME: &str = "test-cancel-exit-delay";
const SESSION_ID: &str = "native-delayed-exit";
const INITIALIZE_REPLY: &str = r#"{"jsonrpc":"2.0","id":"__ID__","result":{"protocolVersion":1,"agentCapabilities":{},"agentInfo":{"name":"raw-agent","version":"1.0.0"}}}"#;
const PARTIAL_UPDATE: &str = r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"native-delayed-exit","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"partial"}}}}"#;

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

async fn sleep_in_thread(delay: Duration) {
    let (done_tx, done_rx) = oneshot::channel();
    std::thread::Builder::new()
        .name(DELAY_THREAD_NAME.to_owned())
        .spawn(move || {
            std::thread::sleep(delay);
            // The peer future may already be dropped.
            let _ = done_tx.send(());
        })
        .expect("spawn delay thread");
    done_rx.await.expect("delay thread failed");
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

async fn collect_end(connection: &mut AcpConnection) -> TurnEnd {
    with_timeout(async {
        loop {
            if let TurnEvent::End(end) = connection.next_turn_event().await.expect("turn event") {
                return end;
            }
        }
    })
    .await
}

async fn raw_delayed_exit_peer(mut peer: PipeEnd) {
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
                sleep_in_thread(EXIT_DELAY).await;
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
        cancelled_stop_wait: CANCEL_WAIT_SHORT,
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
        let first_drop = timed(connection.next_turn_event(), DROP_WAIT_TWICE).await;
        assert!(matches!(first_drop, Err(TestTimeout)));
        let second_drop = timed(connection.next_turn_event(), DROP_WAIT_TWICE).await;
        assert!(matches!(second_drop, Err(TestTimeout)));
        let end = collect_end(connection).await;
        (end, started.elapsed())
    });
    assert_eq!(end.status, TurnStatus::Cancelled);
    assert!(end.error_item.is_none());
    assert!(elapsed >= MIN_CANCEL_ELAPSED);
}

#[test]
fn spec05_e8_next_turn_event_detects_agent_exit_after_drop_mid_wait() {
    let options = AcpOptions {
        cancelled_stop_wait: CANCEL_WAIT_LONG,
        ..AcpOptions::default()
    };
    let folder = Path::new(env!("CARGO_MANIFEST_DIR"));
    let end = run_raw_scenario(raw_delayed_exit_peer, options, {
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
        cancelled_stop_wait: CANCEL_WAIT_FULL,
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
