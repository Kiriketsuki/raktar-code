mod support;

use agent_client_protocol::v1::schema::{
    Content, ContentBlock, Plan, PlanEntry, PlanEntryPriority, PlanEntryStatus, PlanMarkdown,
    PlanRemoved, PlanUpdate, PlanUpdateContent, SessionUpdate, StopReason, TextContent, ToolCall,
    ToolCallContent, ToolCallId, ToolCallStatus, ToolCallUpdate, ToolCallUpdateFields, ToolKind,
};
use raktar_provider_acp::{
    AcpConnection, AcpError, AcpOptions, ActivityBody, ActivityItemChange, ActivityKind,
    ActivityStatus, PermissionMode, PlanStepState, TurnEnd, TurnEvent, TurnRequest, TurnStatus,
    WorkStyle,
};

use support::scripted::{ScriptOptions, flat_model_options};
use support::turn::{TurnScript, run_turn_scenario, text_chunk, thought_chunk};

fn normal(model: &str) -> TurnRequest {
    TurnRequest {
        message: "Hello".to_owned(),
        model: model.to_owned(),
        permission_mode: PermissionMode::Unrestricted,
        work_style: WorkStyle::Normal,
    }
}

fn plan_only(model: &str) -> TurnRequest {
    TurnRequest {
        model: model.to_owned(),
        work_style: WorkStyle::PlanOnly,
        ..normal(model)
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

fn error_message(change: &ActivityItemChange) -> &str {
    match &change.body {
        ActivityBody::Error { message, .. } => message,
        other => panic!("expected error body, got {other:?}"),
    }
}

fn updates_script(updates: Vec<SessionUpdate>) -> ScriptOptions {
    ScriptOptions {
        turn: TurnScript::Updates {
            updates,
            stop_reason: StopReason::EndTurn,
        },
        ..ScriptOptions::default()
    }
}

fn changes_of(events: &[TurnEvent], kind: ActivityKind) -> Vec<&ActivityItemChange> {
    activities(events)
        .into_iter()
        .filter(|change| change.kind == kind)
        .collect()
}

fn assert_text_item(events: &[TurnEvent], kind: ActivityKind, start: &str, end: &str) {
    let changes = changes_of(events, kind);
    let first = changes.first().expect("text start");
    let last = changes.last().expect("text end");
    assert_eq!(first.item_id, last.item_id);
    assert_eq!(text_of(first), start);
    assert!(first.streaming);
    let full: String = changes.iter().map(|change| text_of(change)).collect();
    assert_eq!(full, end);
    assert!(!last.streaming);
    assert_eq!(last.status, ActivityStatus::Completed);
    assert_eq!(text_of(last), "");
}

#[test]
fn a6_applies_turn_model_before_prompt() {
    let script = ScriptOptions {
        config_options: flat_model_options("model-b", &[("model-a", "Alpha"), ("model-b", "Beta")]),
        ..ScriptOptions::default()
    };
    let (end, log) = run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
        connection
            .start_turn(normal("model-a"))
            .await
            .expect("start turn");
        let events = collect_events(connection).await;
        turn_end(&events).clone()
    });

    assert_eq!(end.status, TurnStatus::Completed);
    let log = log.lock().expect("script log");
    assert_eq!(log.prompt_requests.len(), 1);
    assert_eq!(
        log.prompt_requests[0].session_id.to_string(),
        "scripted-session"
    );
    match &log.prompt_requests[0].prompt[0] {
        ContentBlock::Text(text) => assert_eq!(text.text, "Hello"),
        other => panic!("expected text prompt, got {other:?}"),
    }
    assert_eq!(log.set_config_requests.len(), 1);
    assert_eq!(log.set_config_requests[0].config_id.to_string(), "model");
    let value = log.set_config_requests[0]
        .value
        .as_value_id()
        .expect("model value");
    assert_eq!(value.to_string(), "model-a");
}

#[test]
fn a6_unlisted_model_fails_the_turn_start() {
    let script = ScriptOptions {
        config_options: flat_model_options("model-a", &[("model-a", "Alpha")]),
        ..ScriptOptions::default()
    };
    let (error, log) = run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
        connection
            .start_turn(normal("model-other"))
            .await
            .expect_err("unlisted model")
    });

    assert_eq!(
        error,
        AcpError::ModelNotAdvertised {
            model: "model-other".to_owned()
        }
    );
    assert_eq!(error.tag(), "model-not-advertised");
    assert!(error.message().contains("model-other"));
    assert!(error.message().contains("another model"));
    let log = log.lock().expect("script log");
    assert!(log.prompt_requests.is_empty());
    assert!(log.set_config_requests.is_empty());
}

#[test]
fn a6_plan_only_selects_an_advertised_plan_mode() {
    let modes = agent_client_protocol::v1::schema::SessionModeState::new(
        "code",
        vec![
            agent_client_protocol::v1::schema::SessionMode::new("code", "Code"),
            agent_client_protocol::v1::schema::SessionMode::new("plan", "Plan"),
        ],
    );
    let script = ScriptOptions {
        config_options: flat_model_options("model-a", &[("model-a", "Alpha")]),
        modes: Some(modes),
        ..ScriptOptions::default()
    };
    let (end, log) = run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
        connection
            .start_turn(plan_only("model-a"))
            .await
            .expect("start plan turn");
        let events = collect_events(connection).await;
        turn_end(&events).clone()
    });

    assert_eq!(end.status, TurnStatus::Completed);
    let log = log.lock().expect("script log");
    assert_eq!(log.set_mode_requests.len(), 1);
    assert_eq!(log.set_mode_requests[0].mode_id.to_string(), "plan");
    assert_eq!(log.prompt_requests.len(), 1);
}

#[test]
// Spec 05 B180 and B202: a command item shows its command text as input.
fn a7_streams_text_reasoning_and_tool_items() {
    let script = updates_script(stream_updates());
    let (events, _log) = run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
        connection
            .start_turn(normal("model"))
            .await
            .expect("start turn");
        collect_events(connection).await
    });

    assert_eq!(turn_end(&events).status, TurnStatus::Completed);
    assert_text_item(&events, ActivityKind::Message, "Hel", "Hello");
    assert_text_item(&events, ActivityKind::Reasoning, "Think ", "Think more");
    let tools = changes_of(&events, ActivityKind::Command);
    let tool_first = tools.first().expect("tool start");
    let tool_last = tools.last().expect("tool end");
    assert_eq!(tool_first.item_id, tool_last.item_id);
    assert_eq!(tool_first.status, ActivityStatus::Pending);
    assert_eq!(tool_last.status, ActivityStatus::Completed);
    assert!(!tool_last.streaming);
    match &tool_last.body {
        ActivityBody::Tool {
            title,
            input,
            output,
            ..
        } => {
            assert_eq!(title, "Run command");
            assert_eq!(input.as_deref(), Some("echo hi"));
            assert_eq!(output.as_deref(), Some("hi"));
        }
        other => panic!("expected tool body, got {other:?}"),
    }
}

fn stream_updates() -> Vec<SessionUpdate> {
    vec![
        text_chunk("Hel"),
        text_chunk("lo"),
        thought_chunk("Think "),
        thought_chunk("more"),
        SessionUpdate::ToolCall(
            ToolCall::new("tool-1", "Run command")
                .kind(ToolKind::Execute)
                .status(ToolCallStatus::Pending)
                .raw_input(serde_json::json!({"command": "echo hi"})),
        ),
        SessionUpdate::ToolCallUpdate(ToolCallUpdate::new(
            ToolCallId::new("tool-1"),
            ToolCallUpdateFields::new().status(ToolCallStatus::InProgress),
        )),
        SessionUpdate::ToolCallUpdate(ToolCallUpdate::new(
            ToolCallId::new("tool-1"),
            ToolCallUpdateFields::new()
                .status(ToolCallStatus::Completed)
                .content(vec![ToolCallContent::Content(Content::new(
                    ContentBlock::Text(TextContent::new("hi")),
                ))]),
        )),
    ]
}

#[test]
fn a7_plan_updates_and_removal_become_plan_items() {
    let script = updates_script(plan_updates());
    let (events, _log) = run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
        connection
            .start_turn(normal("model"))
            .await
            .expect("start turn");
        collect_events(connection).await
    });

    assert_legacy_plan(&events);
    assert_updated_plan(&events);
    let proposed = changes_of(&events, ActivityKind::ProposedPlan);
    assert_eq!(proposed.len(), 2);
    assert_eq!(proposed[0].item_id, proposed[1].item_id);
    match &proposed[0].body {
        ActivityBody::ProposedPlan { text, path } => {
            assert_eq!(text, "# Proposed");
            assert_eq!(path.as_deref(), Some("C:/plan.md"));
        }
        other => panic!("expected proposed plan body, got {other:?}"),
    }
    assert_eq!(proposed[1].status, ActivityStatus::Superseded);
}

fn plan_updates() -> Vec<SessionUpdate> {
    vec![
        SessionUpdate::Plan(Plan::new(vec![
            PlanEntry::new("first", PlanEntryPriority::High, PlanEntryStatus::Pending),
            PlanEntry::new("second", PlanEntryPriority::Low, PlanEntryStatus::Completed),
        ])),
        SessionUpdate::PlanUpdate(PlanUpdate::new(PlanUpdateContent::items(
            "p2",
            vec![PlanEntry::new(
                "third",
                PlanEntryPriority::Medium,
                PlanEntryStatus::InProgress,
            )],
        ))),
        SessionUpdate::PlanUpdate(PlanUpdate::new(PlanUpdateContent::Markdown(
            PlanMarkdown::new("p3", "# Proposed").path("C:/plan.md"),
        ))),
        SessionUpdate::PlanRemoved(PlanRemoved::new("p3")),
        SessionUpdate::PlanRemoved(PlanRemoved::new("missing")),
    ]
}

fn assert_legacy_plan(events: &[TurnEvent]) {
    let legacy = changes_of(events, ActivityKind::Plan)
        .into_iter()
        .find(|change| match &change.body {
            ActivityBody::Plan { steps } => steps.first().is_some_and(|step| step.text == "first"),
            _ => false,
        })
        .expect("legacy plan");
    match &legacy.body {
        ActivityBody::Plan { steps } => {
            assert_eq!(steps.len(), 2);
            assert_eq!(steps[0].text, "first");
            assert_eq!(steps[0].state, PlanStepState::Pending);
            assert_eq!(steps[1].text, "second");
            assert_eq!(steps[1].state, PlanStepState::Completed);
        }
        other => panic!("expected plan body, got {other:?}"),
    }
}

fn assert_updated_plan(events: &[TurnEvent]) {
    let plan = changes_of(events, ActivityKind::Plan)
        .into_iter()
        .find(|change| match &change.body {
            ActivityBody::Plan { steps } => steps.first().is_some_and(|step| step.text == "third"),
            _ => false,
        })
        .expect("updated plan");
    match &plan.body {
        ActivityBody::Plan { steps } => {
            assert_eq!(steps[0].state, PlanStepState::InProgress);
        }
        other => panic!("expected plan body, got {other:?}"),
    }
}

#[test]
fn a8_end_turn_closes_open_tools_completed() {
    let updates = vec![SessionUpdate::ToolCall(
        ToolCall::new("tool-1", "Running tool").status(ToolCallStatus::InProgress),
    )];
    let script = ScriptOptions {
        turn: TurnScript::Updates {
            updates,
            stop_reason: StopReason::EndTurn,
        },
        ..ScriptOptions::default()
    };
    let (events, _log) = run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
        connection
            .start_turn(normal("model"))
            .await
            .expect("start turn");
        collect_events(connection).await
    });
    let end = turn_end(&events);
    assert_eq!(end.status, TurnStatus::Completed);
    assert!(end.error_item.is_none());
    let tools: Vec<&ActivityItemChange> = activities(&events)
        .into_iter()
        .filter(|change| change.kind == ActivityKind::OtherTool)
        .collect();
    assert_eq!(
        tools.last().expect("tool end").status,
        ActivityStatus::Completed
    );
}

#[test]
fn a8_stop_reasons_fail_with_named_error_items() {
    for (reason, tag) in [
        (StopReason::MaxTokens, "max-tokens"),
        (StopReason::MaxTurnRequests, "max-turn-requests"),
        (StopReason::Refusal, "refusal"),
    ] {
        let script = ScriptOptions {
            turn: TurnScript::Updates {
                updates: Vec::new(),
                stop_reason: reason,
            },
            ..ScriptOptions::default()
        };
        let (end, _log) =
            run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
                connection
                    .start_turn(normal("model"))
                    .await
                    .expect("start turn");
                let events = collect_events(connection).await;
                turn_end(&events).clone()
            });
        assert_eq!(end.status, TurnStatus::Failed);
        let error = end.error_item.expect("error item");
        assert_eq!(error.kind, ActivityKind::Error);
        assert_eq!(error_tag(&error), tag);
        if reason == StopReason::Refusal {
            assert!(error_message(&error).contains("excludes"));
        }
    }
}

#[test]
fn a8_prompt_error_fails_turn_with_safe_agent_message() {
    let script = ScriptOptions {
        turn: TurnScript::PromptError("The agent could not continue.".to_owned()),
        ..ScriptOptions::default()
    };
    let (end, _log) = run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
        connection
            .start_turn(normal("model"))
            .await
            .expect("start turn");
        let events = collect_events(connection).await;
        turn_end(&events).clone()
    });
    assert_eq!(end.status, TurnStatus::Failed);
    let error = end.error_item.expect("error item");
    assert_eq!(error_tag(&error), "prompt-error");
    assert_eq!(error_message(&error), "The agent could not continue.");
}

#[test]
fn a8_stop_interrupts_turn_and_closes_tools() {
    let script = ScriptOptions {
        turn: TurnScript::WaitCancel {
            before: vec![SessionUpdate::ToolCall(
                ToolCall::new("tool-1", "Running tool").status(ToolCallStatus::InProgress),
            )],
            after: Vec::new(),
            delay: None,
            stop_reason: StopReason::Cancelled,
            ignore_cancel: false,
        },
        ..ScriptOptions::default()
    };
    let (events, log) = run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
        connection
            .start_turn(normal("model"))
            .await
            .expect("start turn");
        let first = connection.next_turn_event().await.expect("tool start");
        assert!(matches!(
            first,
            TurnEvent::Activity(ActivityItemChange { .. })
        ));
        connection.stop_turn().await.expect("stop");
        let mut events = vec![first];
        events.extend(collect_events(connection).await);
        events
    });
    let end = turn_end(&events);
    assert_eq!(end.status, TurnStatus::Interrupted);
    assert!(end.error_item.is_none());
    let tools = changes_of(&events, ActivityKind::OtherTool);
    assert!(tools.len() >= 2, "tool start and tool end");
    assert_eq!(
        tools.first().map(|tool| &tool.item_id),
        tools.last().map(|tool| &tool.item_id)
    );
    assert_eq!(
        tools.last().expect("tool end").status,
        ActivityStatus::Interrupted
    );
    let log = log.lock().expect("script log");
    assert_eq!(log.cancel_notifications, 1);
}

#[test]
// Spec 05 B29 and A8. A failed turn closes an open tool as failed.
fn spec05_a8_b29_failed_turn_closes_open_tool_as_failed() {
    let script = ScriptOptions {
        turn: TurnScript::Updates {
            updates: vec![SessionUpdate::ToolCall(
                ToolCall::new("tool-1", "Running tool").status(ToolCallStatus::InProgress),
            )],
            stop_reason: StopReason::MaxTokens,
        },
        ..ScriptOptions::default()
    };
    let (events, _log) = run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
        connection
            .start_turn(normal("model"))
            .await
            .expect("start turn");
        collect_events(connection).await
    });
    let end = turn_end(&events);
    assert_eq!(end.status, TurnStatus::Failed);
    let tools = changes_of(&events, ActivityKind::OtherTool);
    assert!(tools.len() >= 2, "tool start and tool end");
    assert_eq!(
        tools.first().map(|tool| &tool.item_id),
        tools.last().map(|tool| &tool.item_id)
    );
    assert_eq!(
        tools.last().expect("tool end").status,
        ActivityStatus::Failed
    );
}
