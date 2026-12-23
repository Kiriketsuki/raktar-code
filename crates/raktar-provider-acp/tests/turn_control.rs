mod support;

use std::path::Path;
use std::time::{Duration, Instant};

use agent_client_protocol::v1::schema::{
    Plan, PlanEntry, PlanEntryPriority, PlanEntryStatus, SessionUpdate, StopReason, ToolCall,
};
use raktar_provider_acp::{
    AcpConnection, AcpError, AcpOptions, ActivityBody, ActivityItemChange, ActivityKind,
    PermissionMode, TurnEnd, TurnEvent, TurnRequest, TurnStatus, WorkStyle,
};
use support::scripted::{ScriptOptions, run_scripted_scenario};
use support::timeout::TestTimeout;
use support::transport::run_raw_scenario;
use support::turn::{
    TurnScript, raw_bad_update_peer, raw_cancelled_exit_peer, raw_cancelled_plan_peer,
    raw_exit_during_turn_peer, run_turn_scenario, run_turn_scenario_with_limit, text_chunk,
};

fn normal(model: &str) -> TurnRequest {
    TurnRequest {
        message: "Hello".to_owned(),
        model: model.to_owned(),
        permission_mode: PermissionMode::Unrestricted,
        work_style: WorkStyle::Normal,
    }
}

async fn collect_events(connection: &mut AcpConnection) -> Vec<TurnEvent> {
    support::timeout::with_timeout(async {
        let mut events = Vec::new();
        loop {
            let event = connection.next_turn_event().await.expect("turn event");
            let is_end = matches!(event, TurnEvent::End(_));
            events.push(event);
            if is_end {
                return events;
            }
        }
    })
    .await
}

fn activities(events: &[TurnEvent]) -> Vec<&ActivityItemChange> {
    events
        .iter()
        .filter_map(|event| match event {
            TurnEvent::Activity(change) => Some(change),
            _ => None,
        })
        .collect()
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

fn text_of(change: &ActivityItemChange) -> &str {
    match &change.body {
        ActivityBody::TextPart { text } => text,
        other => panic!("expected text part body, got {other:?}"),
    }
}

fn error_tag(change: &ActivityItemChange) -> &str {
    match &change.body {
        ActivityBody::Error { tag, .. } => tag,
        other => panic!("expected error body, got {other:?}"),
    }
}

#[test]
fn f1_turn_that_never_ends_fails_with_timeout() {
    let script = ScriptOptions {
        turn: TurnScript::WaitCancel {
            before: vec![text_chunk("waiting")],
            after: Vec::new(),
            delay: None,
            stop_reason: StopReason::Cancelled,
            ignore_cancel: true,
        },
        ..ScriptOptions::default()
    };
    let started = Instant::now();
    let result = run_turn_scenario_with_limit(
        script,
        AcpOptions::default(),
        Duration::from_millis(50),
        async |connection, _| {
            connection
                .start_turn(normal("model"))
                .await
                .expect("start turn");
            collect_events(connection).await;
        },
    );
    assert!(matches!(result, Err(TestTimeout)));
    assert!(started.elapsed() < Duration::from_secs(2));
}
#[test]
fn a11_e5_stop_timeout_keeps_turn_open() {
    let options = AcpOptions {
        stop_confirmation_timeout: Duration::from_millis(20),
        ..AcpOptions::default()
    };
    let script = ScriptOptions {
        turn: TurnScript::WaitCancel {
            before: vec![text_chunk("working")],
            after: Vec::new(),
            delay: None,
            stop_reason: StopReason::Cancelled,
            ignore_cancel: true,
        },
        ..ScriptOptions::default()
    };
    let (error, log) = run_turn_scenario(script, options, async |connection, _| {
        connection
            .start_turn(normal("model"))
            .await
            .expect("start turn");
        let _first = connection.next_turn_event().await.expect("first event");
        let timeout = connection.stop_turn().await.expect_err("stop timeout");
        assert_eq!(timeout, AcpError::StopTimeout);
        assert_eq!(timeout.tag(), "stop-timeout");
        let second = connection
            .start_turn(normal("model"))
            .await
            .expect_err("turn stays active");
        assert_eq!(second, AcpError::TurnAlreadyActive);
        timeout
    });
    assert_eq!(error, AcpError::StopTimeout);
    assert_eq!(log.lock().expect("script log").cancel_notifications, 1);
}

#[test]
fn a11_e9_second_turn_start_fails_while_first_continues() {
    let script = ScriptOptions {
        turn: TurnScript::WaitCancel {
            before: vec![text_chunk("first")],
            after: Vec::new(),
            delay: None,
            stop_reason: StopReason::Cancelled,
            ignore_cancel: false,
        },
        ..ScriptOptions::default()
    };
    let (events, _log) = run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
        connection
            .start_turn(normal("model"))
            .await
            .expect("start first turn");
        let first = connection.next_turn_event().await.expect("first event");
        let error = connection
            .start_turn(normal("model"))
            .await
            .expect_err("second turn");
        assert_eq!(error, AcpError::TurnAlreadyActive);
        assert_eq!(error.tag(), "turn-already-active");
        connection.stop_turn().await.expect("stop first turn");
        let mut events = vec![first];
        events.extend(collect_events(connection).await);
        events
    });
    assert_eq!(turn_end(&events).status, TurnStatus::Interrupted);
}

#[test]
fn a11_e11_bad_session_update_is_ignored() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR"));
    let events = run_raw_scenario(raw_bad_update_peer, AcpOptions::default(), {
        let folder = folder.to_path_buf();
        async move |connection: Result<AcpConnection, AcpError>| {
            let mut connection = connection.expect("connection");
            let _initialize = connection.initialize().await.expect("initialize");
            let _session = connection.open_session(&folder).await.expect("session");
            connection
                .start_turn(normal("model"))
                .await
                .expect("start turn");
            collect_events(&mut connection).await
        }
    });
    assert_eq!(turn_end(&events).status, TurnStatus::Completed);
    let messages: Vec<&ActivityItemChange> = activities(&events)
        .into_iter()
        .filter(|change| change.kind == ActivityKind::Message)
        .collect();
    let text: String = messages.iter().map(|change| text_of(change)).collect();
    assert_eq!(text, "continued");
}

#[test]
fn b25_cancelled_plan_steps_drop() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR"));
    let events = run_raw_scenario(raw_cancelled_plan_peer, AcpOptions::default(), {
        let folder = folder.to_path_buf();
        async move |connection: Result<AcpConnection, AcpError>| {
            let mut connection = connection.expect("connection");
            let _initialize = connection.initialize().await.expect("initialize");
            let _session = connection.open_session(&folder).await.expect("session");
            connection
                .start_turn(normal("model"))
                .await
                .expect("start turn");
            collect_events(&mut connection).await
        }
    });
    let plan = activities(&events)
        .into_iter()
        .find(|change| change.kind == ActivityKind::Plan)
        .expect("plan item");
    match &plan.body {
        ActivityBody::Plan { steps } => {
            assert_eq!(steps.len(), 2);
            assert_eq!(steps[0].text, "first step");
            assert_eq!(steps[1].text, "last step");
        }
        other => panic!("expected plan body, got {other:?}"),
    }
}

#[test]
fn e8_agent_exit_during_cancel_wait_fails_turn() {
    let options = AcpOptions {
        cancelled_stop_wait: Duration::from_millis(200),
        ..AcpOptions::default()
    };
    let folder = Path::new(env!("CARGO_MANIFEST_DIR"));
    let end = run_raw_scenario(raw_cancelled_exit_peer, options, {
        let folder = folder.to_path_buf();
        async move |connection: Result<AcpConnection, AcpError>| {
            let mut connection = connection.expect("connection");
            let _initialize = connection.initialize().await.expect("initialize");
            let _session = connection.open_session(&folder).await.expect("session");
            connection
                .start_turn(normal("model"))
                .await
                .expect("start turn");
            let events = collect_events(&mut connection).await;
            turn_end(&events).clone()
        }
    });
    assert_eq!(end.status, TurnStatus::Failed);
    let error = end.error_item.expect("error item");
    assert_eq!(error_tag(&error), "transport-closed");
}

#[test]
fn e4_agent_exit_during_turn_fails_turn() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR"));
    let end = run_raw_scenario(raw_exit_during_turn_peer, AcpOptions::default(), {
        let folder = folder.to_path_buf();
        async move |connection: Result<AcpConnection, AcpError>| {
            let mut connection = connection.expect("connection");
            let _initialize = connection.initialize().await.expect("initialize");
            let _session = connection.open_session(&folder).await.expect("session");
            connection
                .start_turn(normal("model"))
                .await
                .expect("start turn");
            let events = collect_events(&mut connection).await;
            turn_end(&events).clone()
        }
    });
    assert_eq!(end.status, TurnStatus::Failed);
    assert_eq!(
        error_tag(&end.error_item.expect("error item")),
        "transport-closed"
    );
}

#[test]
fn e8_cancelled_without_stop_waits_then_cancels() {
    let options = AcpOptions {
        cancelled_stop_wait: Duration::from_millis(20),
        ..AcpOptions::default()
    };
    let script = ScriptOptions {
        turn: TurnScript::Updates {
            updates: vec![text_chunk("partial")],
            stop_reason: StopReason::Cancelled,
        },
        ..ScriptOptions::default()
    };
    let (end, _log) = run_turn_scenario(script, options, async |connection, _| {
        connection
            .start_turn(normal("model"))
            .await
            .expect("start turn");
        let events = collect_events(connection).await;
        turn_end(&events).clone()
    });
    assert_eq!(end.status, TurnStatus::Cancelled);
    assert!(end.error_item.is_none());
}

#[test]
fn b84_load_replay_makes_no_activity_item() {
    let script = ScriptOptions {
        load_session: true,
        replay_updates: vec![
            text_chunk("replayed"),
            SessionUpdate::ToolCall(ToolCall::new("old-tool", "Old tool")),
            SessionUpdate::Plan(Plan::new(vec![PlanEntry::new(
                "old step",
                PlanEntryPriority::High,
                PlanEntryStatus::Pending,
            )])),
        ],
        turn: TurnScript::Updates {
            updates: vec![text_chunk("new")],
            stop_reason: StopReason::EndTurn,
        },
        ..ScriptOptions::default()
    };
    let folder = Path::new(env!("CARGO_MANIFEST_DIR"));
    let (events, _log) = run_scripted_scenario(script, AcpOptions::default(), {
        let folder = folder.to_path_buf();
        async move |connection: Result<AcpConnection, AcpError>| {
            let mut connection = connection.expect("connection");
            let _initialize = connection.initialize().await.expect("initialize");
            let session = connection
                .reactivate_session("native-load", &folder, true)
                .await
                .expect("reactivate");
            assert_eq!(session.native_conversation_id, "native-load");
            connection
                .start_turn(normal("model"))
                .await
                .expect("start turn");
            collect_events(&mut connection).await
        }
    });
    let messages: Vec<&ActivityItemChange> = activities(&events)
        .into_iter()
        .filter(|change| change.kind == ActivityKind::Message)
        .collect();
    assert!(!messages.is_empty());
    let text: String = messages.iter().map(|change| text_of(change)).collect();
    assert_eq!(text, "new");
    assert!(
        messages
            .iter()
            .all(|change| change.item_id == messages[0].item_id)
    );
    assert_eq!(turn_end(&events).status, TurnStatus::Completed);
}
