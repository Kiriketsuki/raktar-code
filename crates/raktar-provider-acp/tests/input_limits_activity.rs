mod support;

use agent_client_protocol::v1::schema::{
    ContentBlock, ContentChunk, Plan, PlanEntry, PlanEntryPriority, PlanEntryStatus, PlanMarkdown,
    PlanRemoved, PlanUpdate, PlanUpdateContent, SessionUpdate, StopReason, TextContent, ToolCall,
    ToolCallId, ToolCallStatus, ToolCallUpdate, ToolCallUpdateFields, ToolKind,
};
use raktar_provider_acp::{
    AcpConnection, AcpOptions, ActivityBody, ActivityItemChange, ActivityKind, ActivityStatus,
    MAX_MESSAGE_CHUNK_CODE_UNITS, MAX_TOOL_OUTPUT_BYTES, PlanStepState, TOOL_OUTPUT_END_MARKER,
    TurnEvent, TurnRequest, WorkStyle,
};
use serde_json::{Value, json};

use support::scripted::ScriptOptions;
use support::turn::{TurnScript, run_turn_scenario, text_chunk, thought_chunk};

fn normal() -> TurnRequest {
    TurnRequest {
        message: "Hello".to_owned(),
        model: "model".to_owned(),
        permission_mode: raktar_provider_acp::PermissionMode::Unrestricted,
        work_style: WorkStyle::Normal,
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

fn run_updates(updates: Vec<SessionUpdate>) -> Vec<TurnEvent> {
    let script = updates_script(updates);
    let (events, _log) = run_turn_scenario(script, AcpOptions::default(), async |connection, _| {
        connection.start_turn(normal()).await.expect("start turn");
        collect_events(connection).await
    });
    events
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

fn changes_of(events: &[TurnEvent], kind: ActivityKind) -> Vec<&ActivityItemChange> {
    activities(events)
        .into_iter()
        .filter(|change| change.kind == kind)
        .collect()
}

fn text_of(change: &ActivityItemChange) -> &str {
    match &change.body {
        ActivityBody::TextPart { text } => text,
        other => panic!("expected text part body, got {other:?}"),
    }
}

fn tool_input_of(change: &ActivityItemChange) -> Option<&str> {
    match &change.body {
        ActivityBody::Tool { input, .. } => input.as_deref(),
        other => panic!("expected tool body, got {other:?}"),
    }
}

fn tool_input_for(kind: ToolKind, raw_input: Value) -> Option<String> {
    let events = run_updates(vec![SessionUpdate::ToolCall(
        ToolCall::new("t1", "Run")
            .kind(kind)
            .status(ToolCallStatus::Completed)
            .raw_input(raw_input),
    )]);
    let activity_kind = if kind == ToolKind::Execute {
        ActivityKind::Command
    } else {
        ActivityKind::OtherTool
    };
    let tools = changes_of(&events, activity_kind);
    tool_input_of(tools.last().expect("tool change")).map(str::to_owned)
}

fn message_text_of_block(block: ContentBlock) -> String {
    let events = run_updates(vec![SessionUpdate::AgentMessageChunk(ContentChunk::new(
        block,
    ))]);
    let changes = changes_of(&events, ActivityKind::Message);
    changes.iter().map(|change| text_of(change)).collect()
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

#[test]
// Spec 05 B152, B153, B155. Input limits row: Agent message chunk text.
fn message_chunk_at_bound_passes_and_one_over_is_cut() {
    let at_bound = "a".repeat(MAX_MESSAGE_CHUNK_CODE_UNITS);
    assert_eq!(
        message_text_of_block(ContentBlock::Text(TextContent::new(at_bound.clone()))),
        at_bound
    );

    let over = "a".repeat(MAX_MESSAGE_CHUNK_CODE_UNITS + 1);
    let cut = message_text_of_block(ContentBlock::Text(TextContent::new(over)));
    assert_eq!(utf16_len(&cut), MAX_MESSAGE_CHUNK_CODE_UNITS);
    assert_eq!(cut, "a".repeat(MAX_MESSAGE_CHUNK_CODE_UNITS));
}

#[test]
// Spec 05 B152, B153, B155. Input limits row: Agent message chunk text.
fn message_chunk_is_not_trimmed_and_empty_chunk_is_dropped() {
    assert_eq!(
        message_text_of_block(ContentBlock::Text(TextContent::new("  hi  "))),
        "  hi  "
    );
    let events = run_updates(vec![
        SessionUpdate::AgentMessageChunk(ContentChunk::new(ContentBlock::Text(TextContent::new(
            "",
        )))),
        text_chunk("ok"),
    ]);
    let changes = changes_of(&events, ActivityKind::Message);
    assert!(!changes.is_empty());
    let text: String = changes.iter().map(|change| text_of(change)).collect();
    assert_eq!(text, "ok");
}

#[test]
// Spec 05 B152, B153, B155. Edge rule: a cut inside a character of two code units drops it.
fn message_chunk_cut_drops_whole_edge_character() {
    let pair = "😀";
    let fitting = format!("{}{pair}", "a".repeat(MAX_MESSAGE_CHUNK_CODE_UNITS - 2));
    assert_eq!(
        message_text_of_block(ContentBlock::Text(TextContent::new(fitting.clone()))),
        fitting
    );

    let crossing = format!("{}{pair}", "a".repeat(MAX_MESSAGE_CHUNK_CODE_UNITS - 1));
    let cut = message_text_of_block(ContentBlock::Text(TextContent::new(crossing)));
    assert_eq!(cut, "a".repeat(MAX_MESSAGE_CHUNK_CODE_UNITS - 1));
    assert_eq!(utf16_len(&cut), MAX_MESSAGE_CHUNK_CODE_UNITS - 1);
}

#[test]
// Spec 05 B152, B153. Input limits row: Thought chunk text.
fn thought_chunk_drops_empty_and_keeps_long_text() {
    let long = "t".repeat(MAX_MESSAGE_CHUNK_CODE_UNITS + 1234);
    let events = run_updates(vec![thought_chunk(""), thought_chunk(&long)]);
    let changes = changes_of(&events, ActivityKind::Reasoning);
    let first = changes.first().expect("reasoning start");
    let last = changes.last().expect("reasoning end");
    assert_eq!(first.item_id, last.item_id);
    assert_eq!(first.status, ActivityStatus::Running);
    let full: String = changes.iter().map(|change| text_of(change)).collect();
    assert_eq!(full, long);
    assert_eq!(last.status, ActivityStatus::Completed);

    let empty_only = run_updates(vec![thought_chunk("")]);
    assert!(changes_of(&empty_only, ActivityKind::Reasoning).is_empty());
}

#[test]
// Spec 05 B152, B153. Input limits row: Tool call id and plan id.
fn tool_call_id_is_trimmed_and_blank_updates_are_dropped() {
    let events = run_updates(vec![
        SessionUpdate::ToolCall(ToolCall::new("   ", "Blank")),
        SessionUpdate::ToolCall(
            ToolCall::new("  t1  ", "First")
                .kind(ToolKind::Read)
                .status(ToolCallStatus::Pending),
        ),
        SessionUpdate::ToolCallUpdate(ToolCallUpdate::new(
            ToolCallId::new("t1"),
            ToolCallUpdateFields::new()
                .title("Updated")
                .status(ToolCallStatus::Completed),
        )),
    ]);
    let tools = changes_of(&events, ActivityKind::FileRead);
    assert!(!tools.is_empty());
    assert!(!tools.iter().any(|change| matches!(
        &change.body,
        ActivityBody::Tool { title, .. } if title == "Blank"
    )));
    let first = tools.first().expect("tool start");
    let last = tools.last().expect("tool end");
    assert_eq!(first.item_id, last.item_id);
    assert_eq!(last.status, ActivityStatus::Completed);
    assert!(matches!(
        &last.body,
        ActivityBody::Tool { title, .. } if title == "Updated"
    ));
}

#[test]
// Spec 05 B153. Blank tool call update changes nothing else.
fn blank_tool_call_update_does_not_close_open_text() {
    let events = run_updates(vec![
        text_chunk("a"),
        SessionUpdate::ToolCallUpdate(ToolCallUpdate::new(
            "   ",
            ToolCallUpdateFields::new()
                .title("Bad")
                .status(ToolCallStatus::InProgress),
        )),
        text_chunk("b"),
    ]);
    assert!(changes_of(&events, ActivityKind::OtherTool).is_empty());
    let messages = changes_of(&events, ActivityKind::Message);
    let last = messages.last().expect("message end");
    let text: String = messages.iter().map(|change| text_of(change)).collect();
    assert_eq!(text, "ab");
    assert!(messages.iter().all(|change| change.item_id == last.item_id));
}

#[test]
// Spec 05 B152, B153. Input limits row: Tool call id and plan id.
fn plan_ids_are_trimmed_and_blank_plan_updates_are_dropped() {
    let events = run_updates(vec![
        SessionUpdate::PlanUpdate(PlanUpdate::new(PlanUpdateContent::Markdown(
            PlanMarkdown::new("   ", "# dropped"),
        ))),
        SessionUpdate::PlanUpdate(PlanUpdate::new(PlanUpdateContent::items(
            "   ",
            vec![PlanEntry::new(
                "dropped step",
                PlanEntryPriority::High,
                PlanEntryStatus::Pending,
            )],
        ))),
        SessionUpdate::PlanUpdate(PlanUpdate::new(PlanUpdateContent::Markdown(
            PlanMarkdown::new("  p1  ", "# kept"),
        ))),
        SessionUpdate::PlanRemoved(PlanRemoved::new("p1")),
        SessionUpdate::PlanUpdate(PlanUpdate::new(PlanUpdateContent::items(
            "  i1  ",
            vec![PlanEntry::new(
                "good step",
                PlanEntryPriority::High,
                PlanEntryStatus::Pending,
            )],
        ))),
        SessionUpdate::PlanRemoved(PlanRemoved::new("   ")),
    ]);
    let proposed = changes_of(&events, ActivityKind::ProposedPlan);
    assert!(!proposed.is_empty());
    assert_eq!(proposed[0].item_id, proposed[1].item_id);
    assert_eq!(proposed[1].status, ActivityStatus::Superseded);
    assert!(proposed.iter().all(|change| match &change.body {
        ActivityBody::ProposedPlan { text, .. } => text == "# kept",
        _ => false,
    }));
    let plans = changes_of(&events, ActivityKind::Plan);
    let last = plans.last().expect("plan item");
    assert_eq!(last.status, ActivityStatus::Running);
    match &last.body {
        ActivityBody::Plan { steps } => assert_eq!(steps[0].text, "good step"),
        _ => panic!("expected plan body"),
    }
}

#[test]
// Spec 05 B152, B153. Input limits row: Plan update: step text.
fn plan_step_text_is_trimmed_and_blank_step_is_numbered() {
    let events = run_updates(vec![
        SessionUpdate::Plan(Plan::new(vec![
            PlanEntry::new(
                "  first  ",
                PlanEntryPriority::High,
                PlanEntryStatus::Pending,
            ),
            PlanEntry::new(
                "   ",
                PlanEntryPriority::Medium,
                PlanEntryStatus::InProgress,
            ),
            PlanEntry::new("third", PlanEntryPriority::Low, PlanEntryStatus::Completed),
        ])),
        SessionUpdate::PlanUpdate(PlanUpdate::new(PlanUpdateContent::items(
            "p2",
            vec![
                PlanEntry::new("  ", PlanEntryPriority::High, PlanEntryStatus::Pending),
                PlanEntry::new(
                    "  second  ",
                    PlanEntryPriority::Low,
                    PlanEntryStatus::Completed,
                ),
            ],
        ))),
    ]);
    let plans = changes_of(&events, ActivityKind::Plan);
    let legacy = plans
        .iter()
        .find(|change| matches!(&change.body, ActivityBody::Plan { steps } if steps.first().is_some_and(|step| step.text == "first")))
        .expect("legacy plan");
    match &legacy.body {
        ActivityBody::Plan { steps } => {
            let texts: Vec<&str> = steps.iter().map(|step| step.text.as_str()).collect();
            assert_eq!(texts, ["first", "Step 2", "third"]);
            assert_eq!(steps[0].state, PlanStepState::Pending);
        }
        _ => panic!("expected plan body"),
    }
    let updated = plans
        .iter()
        .find(|change| matches!(&change.body, ActivityBody::Plan { steps } if steps.iter().any(|step| step.text == "second")))
        .expect("updated plan");
    match &updated.body {
        ActivityBody::Plan { steps } => {
            let texts: Vec<&str> = steps.iter().map(|step| step.text.as_str()).collect();
            assert_eq!(texts, ["Step 1", "second"]);
        }
        _ => panic!("expected plan body"),
    }
}

#[test]
// Spec 05 B154. Input limits rows: Tool call command and input, Plan update text.
fn tool_call_input_and_plan_text_have_no_bound() {
    let long_input = "i".repeat(70_000);
    let long_step = "s".repeat(70_000);
    let long_markdown = "m".repeat(70_000);
    let long_path = "a".repeat(1_000);
    let events = run_updates(vec![
        SessionUpdate::ToolCall(
            ToolCall::new("t1", "Run")
                .kind(ToolKind::Execute)
                .status(ToolCallStatus::InProgress)
                .raw_input(json!({"command": long_input.clone()})),
        ),
        SessionUpdate::PlanUpdate(PlanUpdate::new(PlanUpdateContent::items(
            "p2",
            vec![PlanEntry::new(
                long_step.clone(),
                PlanEntryPriority::High,
                PlanEntryStatus::Pending,
            )],
        ))),
        SessionUpdate::PlanUpdate(PlanUpdate::new(PlanUpdateContent::Markdown(
            PlanMarkdown::new("p3", long_markdown.clone())
                .path(std::path::PathBuf::from(long_path.clone())),
        ))),
    ]);
    let tools = changes_of(&events, ActivityKind::Command);
    let input = tool_input_of(tools.last().expect("tool change")).expect("tool input");
    assert_eq!(input, long_input);
    let plans = changes_of(&events, ActivityKind::Plan);
    let steps = match &plans.last().expect("plan change").body {
        ActivityBody::Plan { steps } => steps,
        _ => panic!("expected plan body"),
    };
    assert_eq!(steps[0].text, long_step);
    let proposed = changes_of(&events, ActivityKind::ProposedPlan);
    match &proposed.last().expect("proposed plan").body {
        ActivityBody::ProposedPlan { text, path } => {
            assert_eq!(text, &long_markdown);
            assert_eq!(path.as_deref(), Some(long_path.as_str()));
        }
        _ => panic!("expected proposed plan body"),
    }
}

#[test]
// Spec 05 B180, A58. Tool input text keeps at most 262,144 bytes from the start.
fn a58_b180_tool_input_cut_keeps_start_and_end_marker() {
    let prefix_len = MAX_TOOL_OUTPUT_BYTES - TOOL_OUTPUT_END_MARKER.len();
    let at_bound = "a".repeat(MAX_TOOL_OUTPUT_BYTES);
    let one_past = "a".repeat(MAX_TOOL_OUTPUT_BYTES + 1);
    let prefix = "a".repeat(prefix_len);
    assert_eq!(
        tool_input_for(ToolKind::Other, json!(at_bound.clone())).expect("at bound input"),
        at_bound
    );
    let generic = tool_input_for(ToolKind::Other, json!(one_past.clone())).expect("one past input");
    assert_eq!(generic.len(), MAX_TOOL_OUTPUT_BYTES);
    assert!(generic.ends_with(TOOL_OUTPUT_END_MARKER));
    assert_eq!(generic.get(..prefix_len).expect("prefix"), prefix.as_str());
    assert_eq!(
        tool_input_for(ToolKind::Execute, json!({"command": at_bound.clone()}))
            .expect("command at bound"),
        at_bound
    );
    let command_over = tool_input_for(ToolKind::Execute, json!({"command": one_past.clone()}))
        .expect("command over");
    assert_eq!(command_over.len(), MAX_TOOL_OUTPUT_BYTES);
    assert!(command_over.ends_with(TOOL_OUTPUT_END_MARKER));
    assert_eq!(
        command_over.get(..prefix_len).expect("prefix"),
        prefix.as_str()
    );
    let command = format!("START{}", "c".repeat(300_000));
    let input =
        tool_input_for(ToolKind::Execute, json!({"command": command})).expect("command input");
    assert!(input.starts_with("START"));
    assert_eq!(input.len(), MAX_TOOL_OUTPUT_BYTES);
    assert!(input.ends_with(TOOL_OUTPUT_END_MARKER));
}

#[test]
// Spec 05 B180, A58. A tool input that is not text is cut as its JSON text.
fn a58_b180_tool_input_record_is_cut_as_json_text() {
    let prefix_len = MAX_TOOL_OUTPUT_BYTES - TOOL_OUTPUT_END_MARKER.len();
    let overhead = json!({"x": ""}).to_string().len();
    let raw = json!({"x": "r".repeat(300_000 - overhead)});
    let json_text = raw.to_string();
    assert_eq!(json_text.len(), 300_000);
    let input = tool_input_for(ToolKind::Other, raw).expect("record input");
    assert_eq!(input.len(), MAX_TOOL_OUTPUT_BYTES);
    assert!(input.ends_with(TOOL_OUTPUT_END_MARKER));
    let expected = format!(
        "{}{TOOL_OUTPUT_END_MARKER}",
        json_text.get(..prefix_len).expect("json prefix")
    );
    assert_eq!(input, expected);
}
