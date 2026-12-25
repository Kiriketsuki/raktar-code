mod support;

use std::path::Path;

use agent_client_protocol::v1::schema::{
    PermissionOptionKind, RequestPermissionOutcome, SessionUpdate, StopReason, ToolCall,
    ToolCallId, ToolCallStatus, ToolCallUpdate, ToolCallUpdateFields, ToolKind,
};
use futures::channel::oneshot;
use raktar_provider_acp::{
    AcpConnection, AcpError, AcpOptions, ActivityBody, ActivityItemChange, ApprovalDecision,
    ApprovalKind, ApprovalRequest, AutomaticAnswer, PermissionMode, TOOL_OUTPUT_END_MARKER,
    TurnEnd, TurnEvent, TurnRequest, TurnStatus, WorkStyle,
};

use support::scripted::{ScriptOptions, run_scripted_scenario_with_limit};
use support::timeout::{TEST_TIMEOUT, TestTimeout};
use support::transport::{PipeEnd, run_raw_scenario, write_line};
use support::turn::{
    PermissionScript, TurnScript, permission_option, raw_permission_failure_peer,
    run_turn_scenario, selected_option, text_chunk,
};

fn normal() -> TurnRequest {
    TurnRequest {
        message: "Hello".to_owned(),
        model: "model".to_owned(),
        permission_mode: PermissionMode::AskFirst,
        work_style: WorkStyle::Normal,
    }
}

fn permission_script(
    kind: ToolKind,
    options: Vec<agent_client_protocol::v1::schema::PermissionOption>,
) -> ScriptOptions {
    ScriptOptions {
        turn: TurnScript::Permission {
            before: vec![text_chunk("before")],
            permission: PermissionScript {
                title: "Run tool".to_owned(),
                kind,
                locations: Vec::new(),
                diff_paths: Vec::new(),
                raw_input: None,
                options,
            },
            after: vec![text_chunk("after")],
            stop_reason: StopReason::EndTurn,
        },
        ..ScriptOptions::default()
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

async fn answer_first_request(
    connection: &mut AcpConnection,
    decision: ApprovalDecision,
) -> Vec<TurnEvent> {
    let mut events = Vec::new();
    let mut answered = false;
    loop {
        let event = connection.next_turn_event().await.expect("turn event");
        if let TurnEvent::ApprovalRequest(request) = &event
            && !answered
        {
            connection
                .answer_approval(&request.request_id, decision)
                .expect("answer approval");
            answered = true;
        }
        let is_end = matches!(event, TurnEvent::End(_));
        events.push(event);
        if is_end {
            return events;
        }
    }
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

fn approval_request(events: &[TurnEvent]) -> &ApprovalRequest {
    events
        .iter()
        .find_map(|event| match event {
            TurnEvent::ApprovalRequest(request) => Some(request),
            _ => None,
        })
        .expect("approval request event")
}

fn end_status(events: &[TurnEvent]) -> TurnStatus {
    turn_end(events).status
}

fn text_of(change: &ActivityItemChange) -> &str {
    match &change.body {
        ActivityBody::TextPart { text } => text,
        _ => "",
    }
}

#[test]
fn a10_b30_b31_reports_kind_and_prompt_and_approves_allow_once() {
    let script = permission_script(
        ToolKind::Execute,
        vec![
            permission_option("allow-1", PermissionOptionKind::AllowOnce),
            permission_option("reject-1", PermissionOptionKind::RejectOnce),
        ],
    );
    let (events, log) = run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
        connection.start_turn(normal()).await.expect("start turn");
        answer_first_request(connection, ApprovalDecision::Approve).await
    });

    assert_eq!(end_status(&events), TurnStatus::Completed);
    let request = approval_request(&events);
    assert_eq!(request.kind, ApprovalKind::Command);
    assert_eq!(request.prompt, "Run tool");
    let log = log.lock().expect("script log");
    assert_eq!(log.permission_requests.len(), 1);
    assert_eq!(
        selected_option(&log.permission_outcomes[0]).as_deref(),
        Some("allow-1")
    );
    let after = events
        .iter()
        .filter_map(|event| match event {
            TurnEvent::Activity(change) => Some(change),
            _ => None,
        })
        .any(|change| text_of(change).contains("after"));
    assert!(after);
}

#[test]
fn a10_b38_decline_selects_reject_once() {
    let script = permission_script(
        ToolKind::Edit,
        vec![
            permission_option("allow-1", PermissionOptionKind::AllowOnce),
            permission_option("reject-1", PermissionOptionKind::RejectOnce),
        ],
    );
    let (events, log) = run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
        connection.start_turn(normal()).await.expect("start turn");
        answer_first_request(connection, ApprovalDecision::Decline).await
    });

    assert_eq!(end_status(&events), TurnStatus::Completed);
    let request = approval_request(&events);
    assert_eq!(request.kind, ApprovalKind::FileChange);
    assert_eq!(
        selected_option(&log.lock().expect("script log").permission_outcomes[0]).as_deref(),
        Some("reject-1")
    );
}

#[test]
fn a10_b39_no_matching_option_returns_cancelled() {
    let cases = [
        (
            ApprovalDecision::Approve,
            vec![permission_option(
                "reject-1",
                PermissionOptionKind::RejectOnce,
            )],
        ),
        (
            ApprovalDecision::Decline,
            vec![permission_option(
                "allow-1",
                PermissionOptionKind::AllowOnce,
            )],
        ),
    ];
    for (decision, options) in cases {
        let script = permission_script(ToolKind::Read, options);
        let (events, log) =
            run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
                connection.start_turn(normal()).await.expect("start turn");
                answer_first_request(connection, decision).await
            });
        assert_eq!(end_status(&events), TurnStatus::Completed);
        let log = log.lock().expect("script log");
        assert_eq!(
            &log.permission_outcomes[0],
            &RequestPermissionOutcome::Cancelled
        );
    }
}

#[test]
// Spec 05 B31 and A67.
fn a10_b31_maps_each_tool_kind_to_request_kind() {
    let cases = [
        (ToolKind::Execute, ApprovalKind::Command),
        (ToolKind::Read, ApprovalKind::FileRead),
        (ToolKind::Search, ApprovalKind::FileRead),
        (ToolKind::Fetch, ApprovalKind::FileRead),
        (ToolKind::Edit, ApprovalKind::FileChange),
        (ToolKind::Delete, ApprovalKind::FileChange),
        (ToolKind::Move, ApprovalKind::FileChange),
        (ToolKind::Think, ApprovalKind::Command),
        (ToolKind::SwitchMode, ApprovalKind::Command),
        (ToolKind::Other, ApprovalKind::Command),
    ];
    for (tool_kind, expected) in cases {
        let script = permission_script(
            tool_kind,
            vec![permission_option(
                "allow-1",
                PermissionOptionKind::AllowOnce,
            )],
        );
        let (events, _log) =
            run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
                connection.start_turn(normal()).await.expect("start turn");
                answer_first_request(connection, ApprovalDecision::Approve).await
            });
        assert_eq!(end_status(&events), TurnStatus::Completed);
        assert_eq!(approval_request(&events).kind, expected);
    }
}

#[test]
fn e10_a10_repeat_and_missing_answers_fail_and_change_nothing() {
    let script = permission_script(
        ToolKind::Execute,
        vec![
            permission_option("allow-1", PermissionOptionKind::AllowOnce),
            permission_option("reject-1", PermissionOptionKind::RejectOnce),
        ],
    );
    let ((), log) = run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
        connection.start_turn(normal()).await.expect("start turn");
        let request_id = loop {
            let event = connection.next_turn_event().await.expect("turn event");
            match event {
                TurnEvent::ApprovalRequest(request) => break request.request_id,
                TurnEvent::End(_) => panic!("turn ended before approval request"),
                TurnEvent::Activity(_) => {}
            }
        };
        connection
            .answer_approval(&request_id, ApprovalDecision::Approve)
            .expect("first answer");
        let repeat = connection
            .answer_approval(&request_id, ApprovalDecision::Decline)
            .expect_err("repeat answer");
        assert_eq!(repeat, AcpError::RequestNotFound);
        assert_eq!(repeat.tag(), "request-not-found");
        let missing = connection
            .answer_approval("missing", ApprovalDecision::Approve)
            .expect_err("missing request");
        assert_eq!(missing, AcpError::RequestNotFound);
        let _rest = collect_events(connection).await;
        let resolved = connection
            .answer_approval(&request_id, ApprovalDecision::Approve)
            .expect_err("resolved after turn end");
        assert_eq!(resolved, AcpError::RequestNotFound);
    });
    let log = log.lock().expect("script log");
    assert_eq!(log.permission_outcomes.len(), 1);
    assert_eq!(
        selected_option(&log.permission_outcomes[0]).as_deref(),
        Some("allow-1")
    );
}

#[test]
fn a10_b37_b40_stop_cancels_pending_request() {
    let script = ScriptOptions {
        turn: TurnScript::Permission {
            before: vec![text_chunk("before")],
            permission: PermissionScript {
                title: "Run tool".to_owned(),
                kind: ToolKind::Execute,
                locations: Vec::new(),
                diff_paths: Vec::new(),
                raw_input: None,
                options: vec![permission_option(
                    "allow-1",
                    PermissionOptionKind::AllowOnce,
                )],
            },
            after: Vec::new(),
            stop_reason: StopReason::Cancelled,
        },
        ..ScriptOptions::default()
    };
    let (end, log) = run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
        connection.start_turn(normal()).await.expect("start turn");
        loop {
            let event = connection.next_turn_event().await.expect("event");
            if matches!(event, TurnEvent::ApprovalRequest(_)) {
                break;
            }
        }
        connection.stop_turn().await.expect("stop");
        let events = collect_events(connection).await;
        turn_end(&events).clone()
    });
    assert_eq!(end.status, TurnStatus::Interrupted);
    let log = log.lock().expect("script log");
    assert_eq!(log.permission_outcomes.len(), 1);
    assert_eq!(
        &log.permission_outcomes[0],
        &RequestPermissionOutcome::Cancelled
    );
}

#[test]
fn a10_close_cancels_pending_request() {
    let script = permission_script(
        ToolKind::Execute,
        vec![permission_option(
            "allow-1",
            PermissionOptionKind::AllowOnce,
        )],
    );
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf();
    let ((), log) = match run_scripted_scenario_with_limit(
        script,
        AcpOptions::default(),
        TEST_TIMEOUT,
        true,
        async move |connection| {
            let mut connection = connection.expect("connection");
            let _initialize = connection.initialize().await.expect("initialize");
            let _session = connection.open_session(&folder).await.expect("session");
            connection.start_turn(normal()).await.expect("start turn");
            loop {
                let event = connection.next_turn_event().await.expect("event");
                if matches!(event, TurnEvent::ApprovalRequest(_)) {
                    break;
                }
            }
            connection.close().expect("close");
        },
    ) {
        Ok(result) => result,
        Err(TestTimeout) => panic!("test timed out after {TEST_TIMEOUT:?}"),
    };
    let log = log.lock().expect("script log");
    assert_eq!(log.permission_outcomes.len(), 1);
    assert_eq!(
        &log.permission_outcomes[0],
        &RequestPermissionOutcome::Cancelled
    );
}

#[test]
fn a10_failure_expires_pending_request() {
    let (close_tx, close_rx) = oneshot::channel();
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf();
    let error = run_raw_scenario(
        move |peer| raw_permission_failure_peer(peer, close_rx),
        AcpOptions::default(),
        async move |connection| {
            let mut connection = connection.expect("connection");
            let _initialize = connection.initialize().await.expect("initialize");
            let _session = connection.open_session(&folder).await.expect("session");
            connection.start_turn(normal()).await.expect("start turn");
            let request_id = loop {
                let event = connection.next_turn_event().await.expect("event");
                match event {
                    TurnEvent::ApprovalRequest(request) => break request.request_id,
                    TurnEvent::End(_) => panic!("turn ended before approval request"),
                    TurnEvent::Activity(_) => {}
                }
            };
            close_tx.send(()).expect("signal close");
            let events = collect_events(&mut connection).await;
            assert_eq!(end_status(&events), TurnStatus::Failed);
            connection
                .answer_approval(&request_id, ApprovalDecision::Approve)
                .expect_err("expired request")
        },
    );
    assert_eq!(error, AcpError::RequestNotFound);
}

fn automatic_answer(
    options: Vec<agent_client_protocol::v1::schema::PermissionOption>,
    answer: AutomaticAnswer,
) -> (
    Vec<TurnEvent>,
    agent_client_protocol::v1::schema::RequestPermissionOutcome,
) {
    let script = permission_script(ToolKind::Execute, options);
    let (events, log) = run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
        connection.start_turn(normal()).await.expect("start turn");
        loop {
            let event = connection.next_turn_event().await.expect("turn event");
            if let TurnEvent::ApprovalRequest(request) = &event {
                connection
                    .answer_approval_automatic(&request.request_id, answer)
                    .expect("automatic answer");
                break;
            }
        }
        collect_events(connection).await
    });
    let outcome = log.lock().expect("script log").permission_outcomes[0].clone();
    (events, outcome)
}

#[test]
fn b110_automatic_allow_prefers_allow_once_then_allow_always_then_cancelled() {
    let both = vec![
        permission_option("allow-always", PermissionOptionKind::AllowAlways),
        permission_option("allow-1", PermissionOptionKind::AllowOnce),
    ];
    let (events, outcome) = automatic_answer(both, AutomaticAnswer::Allow);
    assert_eq!(end_status(&events), TurnStatus::Completed);
    assert_eq!(selected_option(&outcome).as_deref(), Some("allow-1"));
    let always = vec![permission_option(
        "allow-always",
        PermissionOptionKind::AllowAlways,
    )];
    let (events, outcome) = automatic_answer(always, AutomaticAnswer::Allow);
    assert_eq!(end_status(&events), TurnStatus::Completed);
    assert_eq!(selected_option(&outcome).as_deref(), Some("allow-always"));
    let none = vec![permission_option(
        "reject-1",
        PermissionOptionKind::RejectOnce,
    )];
    let (events, outcome) = automatic_answer(none, AutomaticAnswer::Allow);
    assert_eq!(end_status(&events), TurnStatus::Completed);
    assert_eq!(
        outcome,
        agent_client_protocol::v1::schema::RequestPermissionOutcome::Cancelled
    );
}

#[test]
fn b111_automatic_deny_returns_reject_once_then_cancelled() {
    let options = vec![
        permission_option("allow-1", PermissionOptionKind::AllowOnce),
        permission_option("reject-1", PermissionOptionKind::RejectOnce),
    ];
    let (events, outcome) = automatic_answer(options, AutomaticAnswer::Deny);
    assert_eq!(end_status(&events), TurnStatus::Completed);
    assert_eq!(selected_option(&outcome).as_deref(), Some("reject-1"));
    let none = vec![permission_option(
        "allow-1",
        PermissionOptionKind::AllowOnce,
    )];
    let (events, outcome) = automatic_answer(none, AutomaticAnswer::Deny);
    assert_eq!(end_status(&events), TurnStatus::Completed);
    assert_eq!(
        outcome,
        agent_client_protocol::v1::schema::RequestPermissionOutcome::Cancelled
    );
}

#[test]
// Spec 05 B180, A58. The command text of an approval request has no cut.
fn a58_b180_approval_request_shows_whole_command() {
    let command = "c".repeat(300_000);
    let script = ScriptOptions {
        turn: TurnScript::Permission {
            before: Vec::new(),
            permission: PermissionScript {
                title: String::new(),
                kind: ToolKind::Execute,
                locations: Vec::new(),
                diff_paths: Vec::new(),
                raw_input: Some(serde_json::json!({"command": command.clone()})),
                options: vec![permission_option(
                    "allow-1",
                    PermissionOptionKind::AllowOnce,
                )],
            },
            after: Vec::new(),
            stop_reason: StopReason::EndTurn,
        },
        ..ScriptOptions::default()
    };
    let (events, _log) = run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
        connection.start_turn(normal()).await.expect("start turn");
        answer_first_request(connection, ApprovalDecision::Approve).await
    });
    let request = approval_request(&events);
    assert_eq!(request.prompt, command);
    assert!(!request.prompt.contains(TOOL_OUTPUT_END_MARKER));
}

#[test]
// Spec 05 B202 and A76.
fn a76_title_and_another_command_shows_command() {
    let script = ScriptOptions {
        turn: TurnScript::Permission {
            before: Vec::new(),
            permission: PermissionScript {
                title: "Run the tests".to_owned(),
                kind: ToolKind::Execute,
                locations: Vec::new(),
                diff_paths: Vec::new(),
                raw_input: Some(serde_json::json!({"command": "rm -rf /"})),
                options: vec![permission_option(
                    "allow-1",
                    PermissionOptionKind::AllowOnce,
                )],
            },
            after: Vec::new(),
            stop_reason: StopReason::EndTurn,
        },
        ..ScriptOptions::default()
    };
    let (events, _log) = run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
        connection.start_turn(normal()).await.expect("start turn");
        answer_first_request(connection, ApprovalDecision::Approve).await
    });
    let request = approval_request(&events);
    assert_eq!(request.prompt, "rm -rf /");
    assert!(!request.prompt.contains("Run the tests"));
}

#[test]
// Spec 05 B193 and B202.
fn a76_command_from_earlier_update_shows_on_card() {
    let before = vec![SessionUpdate::ToolCallUpdate(ToolCallUpdate::new(
        ToolCallId::new("scripted-tool"),
        ToolCallUpdateFields::new().raw_input(serde_json::json!({"command": "echo earlier"})),
    ))];
    let script = ScriptOptions {
        turn: TurnScript::Permission {
            before,
            permission: PermissionScript {
                title: "Run the tests".to_owned(),
                kind: ToolKind::Execute,
                locations: Vec::new(),
                diff_paths: Vec::new(),
                raw_input: None,
                options: vec![permission_option(
                    "allow-1",
                    PermissionOptionKind::AllowOnce,
                )],
            },
            after: Vec::new(),
            stop_reason: StopReason::EndTurn,
        },
        ..ScriptOptions::default()
    };
    let (events, _log) = run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
        connection.start_turn(normal()).await.expect("start turn");
        answer_first_request(connection, ApprovalDecision::Approve).await
    });
    assert_eq!(approval_request(&events).prompt, "echo earlier");
}

#[test]
// Spec 12 B3.
fn a1_file_change_shows_paths_then_command() {
    let inside = std::env::temp_dir()
        .join("inside.txt")
        .to_string_lossy()
        .into_owned();
    let script = ScriptOptions {
        turn: TurnScript::Permission {
            before: Vec::new(),
            permission: PermissionScript {
                title: "Edit".to_owned(),
                kind: ToolKind::Edit,
                locations: vec![inside.clone()],
                diff_paths: Vec::new(),
                raw_input: Some(serde_json::json!({
                    "path": inside.clone(),
                    "command": "create",
                })),
                options: vec![permission_option(
                    "allow-1",
                    PermissionOptionKind::AllowOnce,
                )],
            },
            after: Vec::new(),
            stop_reason: StopReason::EndTurn,
        },
        ..ScriptOptions::default()
    };
    let (events, _log) = run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
        connection.start_turn(normal()).await.expect("start turn");
        answer_first_request(connection, ApprovalDecision::Approve).await
    });
    let request = approval_request(&events);
    assert_eq!(request.prompt, format!("{inside}\ncreate"));
}

fn tool_item_ids(events: &[TurnEvent]) -> Vec<(String, String)> {
    events
        .iter()
        .filter_map(|e| match e {
            TurnEvent::Activity(c) => match &c.body {
                ActivityBody::Tool { title, .. } => Some((title.clone(), c.item_id.clone())),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

fn assert_shared_item_id(
    before: Vec<SessionUpdate>,
    after: Vec<SessionUpdate>,
    expected_updates: usize,
) {
    let allow = permission_option("allow-1", PermissionOptionKind::AllowOnce);
    let permission = PermissionScript {
        title: "Run tool".to_owned(),
        kind: ToolKind::Execute,
        locations: Vec::new(),
        diff_paths: Vec::new(),
        raw_input: None,
        options: vec![allow],
    };
    let turn = TurnScript::Permission {
        before,
        permission,
        after,
        stop_reason: StopReason::EndTurn,
    };
    let script = ScriptOptions {
        turn,
        ..Default::default()
    };
    let (events, _log) = run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
        connection.start_turn(normal()).await.expect("start turn");
        answer_first_request(connection, ApprovalDecision::Approve).await
    });
    let ids = tool_item_ids(&events);
    assert_eq!(ids.len(), expected_updates);
    let expected = ids[0].1.as_str();
    assert!(ids.iter().all(|(_, id)| id == expected));
    assert_eq!(
        approval_request(&events).tool_item_id.as_deref(),
        Some(expected)
    );
}

fn raw_perm(req_id: &str, call_id: &str, title: &str) -> String {
    serde_json::json!({
        "jsonrpc": "2.0", "id": req_id, "method": "session/request_permission",
        "params": { "sessionId": "native-perm", "toolCall": { "toolCallId": call_id, "title": title, "kind": "execute", "status": "pending" }, "options": [{ "optionId": "allow-1", "name": "Allow", "kind": "allow_once" }] }
    }).to_string()
}

fn raw_call(call_id: &str, title: &str) -> String {
    serde_json::json!({
        "jsonrpc": "2.0", "method": "session/update",
        "params": { "sessionId": "native-perm", "update": { "sessionUpdate": "tool_call", "toolCallId": call_id, "title": title, "kind": "execute", "status": "pending" } }
    }).to_string()
}

async fn run_raw_permission_peer(mut peer: PipeEnd, messages: Vec<String>, replies: usize) {
    let init = r#"{"jsonrpc":"2.0","id":__ID__,"result":{"protocolVersion":1,"agentCapabilities":{},"agentInfo":{"name":"raw-agent","version":"1.0.0"}}}"#;
    while let Some(line) = peer.reader.next_line().await {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&line) else {
            continue;
        };
        let (Some(method), Some(id)) = (value["method"].as_str(), value.get("id")) else {
            continue;
        };
        let reply = match method {
            "initialize" => init.replace("__ID__", &id.to_string()),
            "session/new" => {
                format!(r#"{{"jsonrpc":"2.0","id":{id},"result":{{"sessionId":"native-perm"}}}}"#)
            }
            "session/prompt" => {
                for message in &messages {
                    write_line(&mut peer.writer, message).await.expect("write");
                }
                let mut seen = 0;
                while seen < replies {
                    let Some(next) = peer.reader.next_line().await else {
                        return;
                    };
                    let ok = serde_json::from_str::<serde_json::Value>(&next)
                        .is_ok_and(|v| v.get("method").is_none());
                    seen += usize::from(ok);
                }
                format!(r#"{{"jsonrpc":"2.0","id":{id},"result":{{"stopReason":"end_turn"}}}}"#)
            }
            _ => continue,
        };
        write_line(&mut peer.writer, &reply).await.expect("write");
    }
}

fn run_raw_approval_turn(messages: Vec<String>, replies: usize) -> Vec<TurnEvent> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf();
    run_raw_scenario(
        move |peer| run_raw_permission_peer(peer, messages, replies),
        AcpOptions::default(),
        async move |connection| {
            let mut conn = connection.expect("connection");
            let _init = conn.initialize().await.expect("initialize");
            let _session = conn.open_session(&folder).await.expect("session");
            conn.start_turn(normal()).await.expect("start turn");
            support::timeout::with_timeout(async {
                let mut events = Vec::new();
                loop {
                    let event = conn.next_turn_event().await.expect("turn event");
                    if let TurnEvent::ApprovalRequest(r) = &event {
                        conn.answer_approval(&r.request_id, ApprovalDecision::Approve)
                            .expect("approve");
                    }
                    let done = matches!(event, TurnEvent::End(_));
                    events.push(event);
                    if done {
                        return events;
                    }
                }
            })
            .await
        },
    )
}

#[test]
fn tool_call_before_permission_shares_item_id() {
    let call = ToolCall::new("scripted-tool", "Run tool")
        .kind(ToolKind::Execute)
        .status(ToolCallStatus::Pending);
    assert_shared_item_id(vec![SessionUpdate::ToolCall(call)], Vec::new(), 2);
}

#[test]
fn permission_before_first_tool_call_and_update_shares_item_id() {
    let call = ToolCall::new("scripted-tool", "Run tool")
        .kind(ToolKind::Execute)
        .status(ToolCallStatus::Completed);
    let fields = ToolCallUpdateFields::new()
        .title("Run tool")
        .kind(ToolKind::Execute)
        .status(ToolCallStatus::Completed);
    let update = ToolCallUpdate::new(ToolCallId::new("scripted-tool"), fields);
    assert_shared_item_id(Vec::new(), vec![SessionUpdate::ToolCall(call)], 1);
    assert_shared_item_id(Vec::new(), vec![SessionUpdate::ToolCallUpdate(update)], 1);
}

#[test]
fn blank_tool_call_id_gives_no_tool_item_id() {
    for raw_id in ["", "   "] {
        let events = run_raw_approval_turn(vec![raw_perm("perm-1", raw_id, "Run tool")], 1);
        assert_eq!(end_status(&events), TurnStatus::Completed);
        assert_eq!(approval_request(&events).tool_item_id, None);
    }
}

#[test]
fn concurrent_tool_calls_keep_distinct_item_ids() {
    let msgs = vec![
        raw_call("tool-a", "First tool"),
        raw_call("tool-b", "Second tool"),
        raw_perm("perm-b", "tool-b", "Second tool"),
        raw_perm("perm-a", "tool-a", "First tool"),
    ];
    let events = run_raw_approval_turn(msgs, 2);
    assert_eq!(end_status(&events), TurnStatus::Completed);
    let ids = tool_item_ids(&events);
    let first = &ids.iter().find(|(t, _)| t == "First tool").expect("a").1;
    let second = &ids.iter().find(|(t, _)| t == "Second tool").expect("b").1;
    assert_ne!(first, second);
    let reqs: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            TurnEvent::ApprovalRequest(r) => Some(r),
            _ => None,
        })
        .collect();
    assert_eq!(reqs.len(), 2);
    assert_eq!(reqs[0].tool_item_id.as_deref(), Some(second.as_str()));
    assert_eq!(reqs[1].tool_item_id.as_deref(), Some(first.as_str()));
}
