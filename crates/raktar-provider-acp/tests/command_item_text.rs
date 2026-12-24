mod support;

use agent_client_protocol::v1::schema::{
    SessionUpdate, StopReason, ToolCall, ToolCallId, ToolCallStatus, ToolCallUpdate,
    ToolCallUpdateFields, ToolKind,
};
use raktar_provider_acp::{
    AcpConnection, AcpOptions, ActivityBody, ActivityItemChange, ActivityKind,
    MAX_TOOL_OUTPUT_BYTES, TOOL_OUTPUT_END_MARKER, TurnEvent, TurnRequest, WorkStyle,
};
use serde_json::{Value, json};

use support::scripted::ScriptOptions;
use support::turn::{TurnScript, run_turn_scenario};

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

fn last_tool(events: &[TurnEvent], kind: ActivityKind) -> (&str, Option<&str>) {
    let change = activities(events)
        .into_iter()
        .filter(|change| change.kind == kind)
        .next_back()
        .expect("tool change");
    match &change.body {
        ActivityBody::Tool { title, input, .. } => (title.as_str(), input.as_deref()),
        other => panic!("expected tool body, got {other:?}"),
    }
}

fn command_call(title: &str, kind: ToolKind, raw_input: Option<Value>) -> SessionUpdate {
    let mut call = ToolCall::new("t1", title)
        .kind(kind)
        .status(ToolCallStatus::InProgress);
    if let Some(input) = raw_input {
        call = call.raw_input(input);
    }
    SessionUpdate::ToolCall(call)
}

#[test]
// Spec 05 B202 and B180: a command item shows the command text of its input record.
fn b202_b180_command_item_input_is_the_command_text() {
    let events = run_updates(vec![command_call(
        "Run the tests",
        ToolKind::Execute,
        Some(json!({"command": "  npm test  "})),
    )]);
    let (title, input) = last_tool(&events, ActivityKind::Command);
    assert_eq!(title, "Run the tests");
    assert_eq!(input, Some("npm test"));
}

#[test]
// Spec 05 B202 and B180: a command list joins its non-blank text parts.
fn b202_b180_command_item_input_joins_a_list_of_words() {
    let events = run_updates(vec![command_call(
        "Run the tests",
        ToolKind::Execute,
        Some(json!({"command": ["  cargo  ", " ", "test", "", 7, " --all "]})),
    )]);
    let (_, input) = last_tool(&events, ActivityKind::Command);
    assert_eq!(input, Some("cargo test --all"));
}

#[test]
// Spec 05 B202 and B180: a program and its arguments become the command input.
fn b202_b180_command_item_input_shows_a_program_with_arguments() {
    let inputs = [
        json!({"executable": "  cargo  ", "args": ["  test  ", " --all "]}),
        json!({"executable": "cargo", "args": "  test --all  "}),
    ];
    for raw_input in inputs {
        let events = run_updates(vec![command_call(
            "Run the tests",
            ToolKind::Execute,
            Some(raw_input),
        )]);
        let (_, input) = last_tool(&events, ActivityKind::Command);
        assert_eq!(input, Some("cargo test --all"));
    }
}

#[test]
// Spec 05 B202 and A76: an update without command text keeps the earlier command.
fn b202_a76_update_without_command_text_keeps_the_earlier_command() {
    let events = run_updates(vec![
        command_call(
            "Run the tests",
            ToolKind::Execute,
            Some(json!({"command": "  npm test  "})),
        ),
        SessionUpdate::ToolCallUpdate(ToolCallUpdate::new(
            ToolCallId::new("t1"),
            ToolCallUpdateFields::new().raw_input(json!({"path": "src/lib.rs"})),
        )),
        SessionUpdate::ToolCallUpdate(ToolCallUpdate::new(
            ToolCallId::new("t1"),
            ToolCallUpdateFields::new().raw_input(json!({"command": "   "})),
        )),
        SessionUpdate::ToolCallUpdate(ToolCallUpdate::new(
            ToolCallId::new("t1"),
            ToolCallUpdateFields::new().raw_input(json!({})),
        )),
    ]);
    let (title, input) = last_tool(&events, ActivityKind::Command);
    assert_eq!(title, "Run the tests");
    assert_eq!(input, Some("npm test"));
}

#[test]
// Spec 05 B202 and A76: a command item without command text has no input and keeps its title.
fn b202_a76_command_item_without_command_text_has_no_input() {
    let inputs = [
        Some(json!({"path": "src/lib.rs"})),
        Some(json!({"args": ["test"]})),
        Some(json!({"command": "   "})),
        None,
    ];
    for raw_input in inputs {
        let events = run_updates(vec![command_call(
            "Run the tests",
            ToolKind::Execute,
            raw_input,
        )]);
        let (title, input) = last_tool(&events, ActivityKind::Command);
        assert_eq!(title, "Run the tests");
        assert_eq!(input, None);
    }
}

#[test]
// Spec 05 B202: an execute title with backticks gives the command item its input.
fn b202_command_item_uses_the_title_command_for_execute() {
    let events = run_updates(vec![command_call(
        "Run `  cargo test  ` now",
        ToolKind::Execute,
        None,
    )]);
    let (title, input) = last_tool(&events, ActivityKind::Command);
    assert_eq!(title, "Run `  cargo test  ` now");
    assert_eq!(input, Some("cargo test"));
}

#[test]
// Spec 05 B180: a generic tool item keeps its input as text or JSON text.
fn b180_generic_tool_item_keeps_its_input() {
    let record = json!({"command": "npm test", "x": 1});
    let expected = record.to_string();
    let events = run_updates(vec![command_call("Other", ToolKind::Other, Some(record))]);
    let (_, input) = last_tool(&events, ActivityKind::OtherTool);
    assert_eq!(input, Some(expected.as_str()));
    let events = run_updates(vec![command_call(
        "Other",
        ToolKind::Other,
        Some(json!("plain text")),
    )]);
    let (_, input) = last_tool(&events, ActivityKind::OtherTool);
    assert_eq!(input, Some("plain text"));
}

#[test]
// Spec 05 B180 and A58: both item kinds keep the limit with the end marker.
fn b180_tool_input_limit_keeps_the_start_and_the_end_marker() {
    let prefix_len = MAX_TOOL_OUTPUT_BYTES - TOOL_OUTPUT_END_MARKER.len();
    let prefix = "a".repeat(prefix_len);
    let at_bound = "a".repeat(MAX_TOOL_OUTPUT_BYTES);
    let one_past = "a".repeat(MAX_TOOL_OUTPUT_BYTES + 1);
    let events = run_updates(vec![command_call(
        "Run",
        ToolKind::Execute,
        Some(json!({"command": at_bound.clone()})),
    )]);
    assert_eq!(
        last_tool(&events, ActivityKind::Command).1,
        Some(at_bound.as_str())
    );

    let events = run_updates(vec![command_call(
        "Run",
        ToolKind::Execute,
        Some(json!({"command": one_past.clone()})),
    )]);
    let input = last_tool(&events, ActivityKind::Command)
        .1
        .expect("command input");
    assert_eq!(input.len(), MAX_TOOL_OUTPUT_BYTES);
    assert!(input.ends_with(TOOL_OUTPUT_END_MARKER));
    assert_eq!(input.get(..prefix_len), Some(prefix.as_str()));

    let record = json!({"command": one_past});
    let record_text = record.to_string();
    let expected = format!(
        "{}{TOOL_OUTPUT_END_MARKER}",
        record_text.get(..prefix_len).expect("prefix")
    );
    let events = run_updates(vec![command_call("Other", ToolKind::Other, Some(record))]);
    let input = last_tool(&events, ActivityKind::OtherTool)
        .1
        .expect("generic input");
    assert_eq!(input, expected);
}
