mod support;

use agent_client_protocol::v1::schema::{
    SessionUpdate, StopReason, ToolCall, ToolCallContent, ToolCallStatus, ToolKind,
};
use raktar_provider_acp::{
    AcpConnection, AcpOptions, ActivityBody, ActivityItemChange, ActivityKind,
    MAX_TOOL_OUTPUT_CODE_UNITS, PermissionMode, TOOL_OUTPUT_TAIL_MARKER, TurnEvent, TurnRequest,
    WorkStyle,
};
use serde_json::{Value, json};

use support::scripted::ScriptOptions;
use support::turn::{TurnScript, run_turn_scenario};

fn normal() -> TurnRequest {
    TurnRequest {
        message: "Hello".to_owned(),
        model: "model".to_owned(),
        permission_mode: PermissionMode::Unrestricted,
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

fn outputs_of(events: &[TurnEvent], kind: ActivityKind) -> Vec<Option<String>> {
    events
        .iter()
        .filter_map(|event| match event {
            TurnEvent::Activity(ActivityItemChange {
                kind: change_kind,
                body: ActivityBody::Tool { output, .. },
                ..
            }) if *change_kind == kind => Some(output.clone()),
            _ => None,
        })
        .collect()
}

fn last_output(events: &[TurnEvent], kind: ActivityKind) -> Option<String> {
    outputs_of(events, kind).into_iter().last().flatten()
}

fn tool_call_update(
    kind: ToolKind,
    raw: Option<Value>,
    content: Vec<ToolCallContent>,
) -> SessionUpdate {
    let mut call = ToolCall::new("t1", "Tool")
        .kind(kind)
        .status(ToolCallStatus::Completed);
    call.raw_output = raw;
    call.content = content;
    SessionUpdate::ToolCall(call)
}

fn run_command(raw: Option<Value>, content: Vec<ToolCallContent>) -> Option<String> {
    let events = run_updates(vec![tool_call_update(ToolKind::Execute, raw, content)]);
    last_output(&events, ActivityKind::Command)
}

fn run_generic(raw: Option<Value>, content: Vec<ToolCallContent>) -> Option<String> {
    let events = run_updates(vec![tool_call_update(ToolKind::Other, raw, content)]);
    last_output(&events, ActivityKind::OtherTool)
}

fn raw_field_with_extra(field: &str, value: String) -> Value {
    let mut map = serde_json::Map::new();
    map.insert(field.to_owned(), json!(value));
    map.insert("foo".to_owned(), json!("extra"));
    Value::Object(map)
}

#[test]
// Spec 05 B179, A56. MCP result records show content text first.
fn b179_mcp_result_record_prefers_content_text() {
    assert_eq!(
        run_generic(
            Some(json!({
                "content": [{"type": "text", "text": "mcp text"}],
                "structuredContent": {"answer": 42},
                "isError": false,
                "_meta": {"source": "test"}
            })),
            vec![]
        ),
        Some("mcp text".to_owned())
    );
}

#[test]
// Spec 05 B179, A56. MCP result records use structured content when content has no text.
fn b179_mcp_result_record_falls_back_to_structured_content() {
    let structured = json!({"answer": 42});
    assert_eq!(
        run_generic(
            Some(json!({
                "content": [{"type": "text", "text": " "}],
                "structuredContent": structured.clone()
            })),
            vec![]
        ),
        Some(structured.to_string())
    );
    assert_eq!(
        run_generic(
            Some(json!({"content": [], "structuredContent": {}})),
            vec![]
        ),
        None
    );
}

#[test]
// Spec 05 B179, A56. MCP result wrappers prefer structured content over content text.
fn b179_mcp_result_wrapper_prefers_structured_content() {
    assert_eq!(
        run_generic(
            Some(json!({
                "result": {
                    "content": [{"type": "text", "text": "mcp text"}],
                    "structuredContent": {"answer": 42}
                }
            })),
            vec![]
        ),
        Some(json!({"answer": 42}).to_string())
    );
    assert_eq!(
        run_generic(
            Some(json!({
                "result": {"content": [{"type": "text", "text": "mcp text"}]}
            })),
            vec![]
        ),
        Some("mcp text".to_owned())
    );
    assert_eq!(
        run_generic(
            Some(json!({
                "result": {
                    "content": [{"type": "text", "text": "mcp text"}],
                    "structuredContent": {}
                }
            })),
            vec![]
        ),
        Some("mcp text".to_owned())
    );
}

#[test]
// Spec 05 B179, A56. MCP result non-text blocks show their kind.
fn b179_mcp_result_non_text_block_shows_kind() {
    let image = run_generic(
        Some(json!({
            "content": [{"type": "image", "data": "AAAA", "mimeType": "image/png"}]
        })),
        vec![],
    )
    .expect("non-text block output");
    assert!(image.contains("image"));
}

#[test]
// Spec 05 B175, B179, A59. Content with a field outside the result record shows JSON text.
fn b179_a59_content_with_extra_field_shows_json_text() {
    let raw = json!({"content": "short", "foo": "bar"});
    let output = run_generic(Some(raw.clone()), vec![]).expect("json output");
    let parsed: Value = serde_json::from_str(&output).expect("json text");
    assert_eq!(parsed, raw);
    let wrapped = json!({"result": {"content": "short", "foo": "bar"}});
    let output = run_generic(Some(wrapped.clone()), vec![]).expect("wrapped json output");
    let parsed: Value = serde_json::from_str(&output).expect("wrapped json text");
    assert_eq!(parsed, wrapped);
}

#[test]
// Spec 05 B179. The four result record fields keep the record form.
fn b179_result_record_allows_the_four_fields() {
    let raw = json!({
        "content": [{"type": "text", "text": "mcp text"}],
        "structuredContent": {"answer": 42},
        "isError": false,
        "_meta": {"source": "test"}
    });
    assert_eq!(run_generic(Some(raw), vec![]), Some("mcp text".to_owned()));
}

#[test]
// Spec 05 B177, B179, A59. Generic JSON text cuts each raw output field before encoding.
fn a59_b177_generic_raw_output_fields_keep_tail_in_json_text() {
    let at_bound = "a".repeat(MAX_TOOL_OUTPUT_CODE_UNITS);
    let over = format!("x{}", "a".repeat(MAX_TOOL_OUTPUT_CODE_UNITS));
    let cut = format!(
        "{TOOL_OUTPUT_TAIL_MARKER}{}",
        "a".repeat(MAX_TOOL_OUTPUT_CODE_UNITS)
    );
    for field in ["content", "stdout", "stderr", "output"] {
        let output = run_generic(Some(raw_field_with_extra(field, at_bound.clone())), vec![])
            .expect("at bound json output");
        let parsed: Value = serde_json::from_str(&output).expect("at bound json text");
        assert_eq!(
            parsed.get(field).and_then(Value::as_str),
            Some(at_bound.as_str())
        );
        assert_eq!(parsed.get("foo").and_then(Value::as_str), Some("extra"));
        let output = run_generic(Some(raw_field_with_extra(field, over.clone())), vec![])
            .expect("cut json output");
        let parsed: Value = serde_json::from_str(&output).expect("cut json text");
        assert_eq!(
            parsed.get(field).and_then(Value::as_str),
            Some(cut.as_str())
        );
        assert_eq!(parsed.get("foo").and_then(Value::as_str), Some("extra"));
    }
}

#[test]
// Spec 05 B177, B179, A59. A raw output with only content cuts its string text.
fn a59_b177_content_only_string_keeps_tail() {
    let at_bound = "a".repeat(MAX_TOOL_OUTPUT_CODE_UNITS);
    assert_eq!(
        run_generic(Some(json!({"content": at_bound.clone()})), vec![]),
        Some(at_bound)
    );
    let text = format!("z{}", "a".repeat(9_000));
    let expected = format!(
        "{TOOL_OUTPUT_TAIL_MARKER}{}",
        "a".repeat(MAX_TOOL_OUTPUT_CODE_UNITS)
    );
    assert_eq!(
        run_generic(Some(json!({"content": text.clone()})), vec![]),
        Some(expected)
    );
}

#[test]
// Spec 05 B177, B179, A59. The content list of an MCP result record has no cut.
fn a59_b179_mcp_result_list_content_has_no_cut() {
    let text = "t".repeat(9_000);
    let raw = json!({"content": [{"type": "text", "text": text.clone()}]});
    assert_eq!(run_generic(Some(raw), vec![]), Some(text));
}

#[test]
// Spec 05 B175, B177, B179, A59. A record inside result has no field cut.
fn a59_b177_nested_result_record_has_no_cut() {
    let stdout = "s".repeat(9_000);
    let raw = json!({"result": {"stdout": stdout}});
    let output = run_generic(Some(raw.clone()), vec![]).expect("json output");
    let parsed: Value = serde_json::from_str(&output).expect("json text");
    assert_eq!(
        parsed.pointer("/result/stdout").and_then(Value::as_str),
        Some(stdout.as_str())
    );
    assert!(!output.contains(TOOL_OUTPUT_TAIL_MARKER));
    assert_eq!(run_command(Some(raw), vec![]), Some(stdout));
    let content = "m".repeat(9_000);
    assert_eq!(
        run_generic(
            Some(json!({"result": {"content": content.clone()}})),
            vec![]
        ),
        Some(content)
    );
}
