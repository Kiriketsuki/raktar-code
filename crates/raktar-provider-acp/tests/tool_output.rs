mod support;

use agent_client_protocol::v1::schema::{
    Content, ContentBlock, Diff, ImageContent, SessionUpdate, StopReason, Terminal, TextContent,
    ToolCall, ToolCallContent, ToolCallId, ToolCallStatus, ToolCallUpdate, ToolCallUpdateFields,
    ToolKind,
};
use raktar_provider_acp::{
    AcpConnection, AcpOptions, ActivityBody, ActivityItemChange, ActivityKind,
    MAX_TOOL_OUTPUT_BYTES, MAX_TOOL_OUTPUT_CODE_UNITS, TOOL_OUTPUT_END_MARKER,
    TOOL_OUTPUT_TAIL_MARKER, TurnEvent, TurnRequest, WorkStyle,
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

fn text_entry(text: &str) -> ToolCallContent {
    ToolCallContent::Content(Content::new(ContentBlock::Text(TextContent::new(text))))
}

fn diff_entry() -> ToolCallContent {
    ToolCallContent::Diff(Diff::new("src/lib.rs", "new"))
}

fn terminal_entry() -> ToolCallContent {
    ToolCallContent::Terminal(Terminal::new("term-7"))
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

fn run_tool(command: bool, raw: Option<Value>, content: Vec<ToolCallContent>) -> Option<String> {
    if command {
        run_command(raw, content)
    } else {
        run_generic(raw, content)
    }
}

fn update_fields(fields: ToolCallUpdateFields) -> SessionUpdate {
    SessionUpdate::ToolCallUpdate(ToolCallUpdate::new(ToolCallId::new("t1"), fields))
}

fn raw_field(field: &str, value: String) -> Value {
    match field {
        "stdout" => json!({"stdout": value}),
        "stderr" => json!({"stderr": value}),
        "output" => json!({"output": value}),
        _ => json!({"content": value}),
    }
}

fn raw_field_with_extra(field: &str, value: String) -> Value {
    let mut map = serde_json::Map::new();
    map.insert(field.to_owned(), json!(value));
    map.insert("foo".to_owned(), json!("extra"));
    Value::Object(map)
}

#[test]
// Spec 05 B171, A55. Updates replace only the output source that they carry.
fn b171_command_update_keeps_omitted_source() {
    let mut call = ToolCall::new("t1", "Run")
        .kind(ToolKind::Execute)
        .status(ToolCallStatus::Completed);
    call.raw_output = Some(json!("raw one"));
    call.content = vec![text_entry("entry one")];
    let events = run_updates(vec![
        SessionUpdate::ToolCall(call),
        update_fields(ToolCallUpdateFields::new().content(vec![text_entry("entry two")])),
        update_fields(ToolCallUpdateFields::new().raw_output(json!("raw two"))),
    ]);
    assert_eq!(
        outputs_of(&events, ActivityKind::Command),
        vec![
            Some("raw one".to_owned()),
            Some("raw one".to_owned()),
            Some("raw two".to_owned()),
        ]
    );
}

#[test]
// Spec 05 B171, B172, A55. Command output uses the latest raw output over content entries.
fn b171_b172_command_both_sources_prefer_raw_output() {
    let mut call = ToolCall::new("t1", "Run")
        .kind(ToolKind::Execute)
        .status(ToolCallStatus::Completed);
    call.raw_output = Some(json!("raw"));
    call.content = vec![text_entry("entry")];
    let events = run_updates(vec![
        SessionUpdate::ToolCall(call),
        update_fields(
            ToolCallUpdateFields::new()
                .raw_output(json!("new raw"))
                .content(vec![text_entry("new entry")]),
        ),
    ]);
    assert_eq!(
        outputs_of(&events, ActivityKind::Command),
        vec![Some("raw".to_owned()), Some("new raw".to_owned())]
    );
}

#[test]
// Spec 05 B172, B174, A55. Command raw output text and list forms.
fn b174_command_raw_output_text_and_list_forms() {
    assert_eq!(
        run_command(Some(json!("  line one  ")), vec![text_entry("entry")]),
        Some("  line one  ".to_owned())
    );
    assert_eq!(
        run_command(Some(json!(["one", "two"])), vec![]),
        Some("one\ntwo".to_owned())
    );
}

#[test]
// Spec 05 B172, B174, A55. Command raw output record fields and result.
fn b174_command_raw_output_record_fields_and_result() {
    assert_eq!(
        run_command(Some(json!({"stdout": "out", "stderr": "err"})), vec![]),
        Some("out\nerr".to_owned())
    );
    assert_eq!(
        run_command(Some(json!({"stdout": "out"})), vec![]),
        Some("out".to_owned())
    );
    assert_eq!(
        run_command(Some(json!({"stderr": "err"})), vec![]),
        Some("err".to_owned())
    );
    assert_eq!(
        run_command(Some(json!({"output": "o", "content": "c"})), vec![]),
        Some("o".to_owned())
    );
    assert_eq!(
        run_command(
            Some(json!({"content": "c", "text": "t", "message": "m"})),
            vec![]
        ),
        Some("c".to_owned())
    );
    assert_eq!(
        run_command(Some(json!({"text": "t", "message": "m"})), vec![]),
        Some("t".to_owned())
    );
    assert_eq!(
        run_command(Some(json!({"message": "m"})), vec![]),
        Some("m".to_owned())
    );
    assert_eq!(
        run_command(
            Some(json!({"result": {"stdout": "inner", "stderr": "inner err"}})),
            vec![]
        ),
        Some("inner\ninner err".to_owned())
    );
    assert_eq!(
        run_command(Some(json!({"stdout": "   ", "stderr": "err"})), vec![]),
        Some("err".to_owned())
    );
}

#[test]
// Spec 05 B172, B176, A55. A command with no raw text uses its content entries.
fn b172_b176_command_content_entries_and_raw_fallback() {
    assert_eq!(
        run_command(None, vec![text_entry("  one  "), text_entry("two")]),
        Some("  one  \ntwo".to_owned())
    );
    assert_eq!(
        run_command(
            None,
            vec![text_entry("one"), text_entry(""), text_entry("two")]
        ),
        Some("one\ntwo".to_owned())
    );
    assert_eq!(
        run_command(
            None,
            vec![ToolCallContent::Content(Content::new(ContentBlock::Image(
                ImageContent::new("AAAA", "image/png")
            )))]
        ),
        Some("image: image/png".to_owned())
    );
    assert_eq!(
        run_command(Some(json!({"exitCode": 1})), vec![text_entry("fallback")]),
        Some("fallback".to_owned())
    );
    assert_eq!(
        run_command(None, vec![diff_entry(), terminal_entry()]),
        None
    );
    assert_eq!(
        run_command(
            Some(json!({"exitCode": 1})),
            vec![diff_entry(), terminal_entry()]
        ),
        None
    );
    assert_eq!(
        run_command(Some(json!("raw")), vec![diff_entry(), terminal_entry()]),
        Some("raw".to_owned())
    );
}

#[test]
// Spec 05 B173, B175, A56. Generic raw output forms and blank values.
fn b173_b175_generic_raw_output_forms() {
    assert_eq!(
        run_generic(Some(json!("hello")), vec![text_entry("entry")]),
        Some("hello".to_owned())
    );
    assert_eq!(
        run_generic(
            Some(json!([
                {"type": "text", "text": "one"},
                {"type": "text", "text": "two"}
            ])),
            vec![]
        ),
        Some("one\ntwo".to_owned())
    );
    assert_eq!(
        run_generic(Some(json!(["one", "two"])), vec![]),
        Some("one\ntwo".to_owned())
    );
    let raw = json!({"alpha": 1, "beta": "x"});
    let output = run_generic(Some(raw.clone()), vec![]).expect("json output");
    let parsed: Value = serde_json::from_str(&output).expect("json text");
    assert_eq!(parsed, raw);
    assert_eq!(
        run_generic(Some(json!("   ")), vec![text_entry("entry")]),
        None
    );
    assert_eq!(
        run_generic(Some(json!({})), vec![text_entry("entry")]),
        None
    );
    assert_eq!(run_generic(Some(json!([])), vec![]), None);
    assert_eq!(
        run_generic(None, vec![text_entry("entry")]),
        Some("entry".to_owned())
    );
}

#[test]
// Spec 05 B176, A56. A generic item shows the kind and details of other entries.
fn b176_generic_content_entries_show_kind_and_details() {
    let diff = run_generic(None, vec![diff_entry()]).expect("diff output");
    assert!(diff.to_lowercase().contains("diff"));
    assert!(diff.contains("src/lib.rs"));
    let terminal = run_generic(None, vec![terminal_entry()]).expect("terminal output");
    assert!(terminal.to_lowercase().contains("terminal"));
    assert!(terminal.contains("term-7"));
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

#[test]
// Spec 05 B177, A57. Content text counts trimmed lines and keeps a tail of 8,000 code units.
fn a57_b177_content_text_cut_keeps_tail_for_command_and_generic() {
    let first = "a".repeat(5_000);
    let second = "b".repeat(5_000);
    let joined = format!("{first}\n{second}");
    let tail = &joined[joined.len() - MAX_TOOL_OUTPUT_CODE_UNITS..];
    let expected = format!("{TOOL_OUTPUT_TAIL_MARKER}{tail}");
    for command in [true, false] {
        assert_eq!(
            run_tool(command, None, vec![text_entry(&first), text_entry(&second)]),
            Some(expected.clone())
        );
    }
}

#[test]
// Spec 05 B177, A57. One long text block above 8,000 code units loses outer white space.
fn a57_b177_content_text_at_bound_outside_whitespace_and_trim() {
    let core = "a".repeat(7_990);
    let padded = format!("{}{core}{}", " ".repeat(10), " ".repeat(10));
    for command in [true, false] {
        assert_eq!(
            run_tool(command, None, vec![text_entry(&padded)]),
            Some(core.clone())
        );
    }
    let at_bound = "a".repeat(MAX_TOOL_OUTPUT_CODE_UNITS);
    let over = format!("x{}", "a".repeat(MAX_TOOL_OUTPUT_CODE_UNITS));
    let expected_over = format!(
        "{TOOL_OUTPUT_TAIL_MARKER}{}",
        "a".repeat(MAX_TOOL_OUTPUT_CODE_UNITS)
    );
    for command in [true, false] {
        assert_eq!(
            run_tool(command, None, vec![text_entry(&at_bound)]),
            Some(at_bound.clone())
        );
        assert_eq!(
            run_tool(command, None, vec![text_entry(&over)]),
            Some(expected_over.clone())
        );
    }
}

#[test]
// Spec 05 B155, B177, A57. A tail cut drops a whole character at the edge.
fn b155_b177_content_text_tail_cut_drops_edge_character() {
    let text = format!("😀{}", "a".repeat(7_999));
    let expected = format!("{TOOL_OUTPUT_TAIL_MARKER}{}", "a".repeat(7_999));
    for command in [true, false] {
        assert_eq!(
            run_tool(command, None, vec![text_entry(&text)]),
            Some(expected.clone())
        );
    }
}

#[test]
// Spec 05 B177, B178, A57. Raw text is not cut at 8,000 code units.
fn a57_b177_raw_output_text_has_no_code_unit_cut() {
    let text = "z".repeat(9_000);
    for command in [true, false] {
        assert_eq!(
            run_tool(
                command,
                Some(json!(text.clone())),
                vec![text_entry("ignored entry")]
            ),
            Some(text.clone())
        );
    }
    let list_item = "z".repeat(9_001);
    assert_eq!(
        run_tool(false, Some(json!([list_item.clone()])), vec![]),
        Some(list_item)
    );
}

#[test]
// Spec 05 B177, A57. Each named raw output field keeps its own tail of 8,000 code units.
fn a57_b177_raw_output_named_fields_keep_their_own_tail() {
    for field in ["stdout", "stderr", "output", "content"] {
        let at_bound = "a".repeat(MAX_TOOL_OUTPUT_CODE_UNITS);
        assert_eq!(
            run_command(Some(raw_field(field, at_bound.clone())), vec![]),
            Some(at_bound)
        );
        let over = format!("x{}", "a".repeat(MAX_TOOL_OUTPUT_CODE_UNITS));
        let expected = format!(
            "{TOOL_OUTPUT_TAIL_MARKER}{}",
            "a".repeat(MAX_TOOL_OUTPUT_CODE_UNITS)
        );
        assert_eq!(
            run_command(Some(raw_field(field, over)), vec![]),
            Some(expected)
        );
    }
    let stdout = format!("{} ", "a".repeat(MAX_TOOL_OUTPUT_CODE_UNITS));
    let stdout_tail = format!("{} ", "a".repeat(MAX_TOOL_OUTPUT_CODE_UNITS - 1));
    assert_eq!(
        run_command(Some(json!({"stdout": stdout})), vec![]),
        Some(format!("{TOOL_OUTPUT_TAIL_MARKER}{stdout_tail}"))
    );
    let stdout_over = format!("o{}", "a".repeat(MAX_TOOL_OUTPUT_CODE_UNITS));
    let stderr_over = format!("e{}", "b".repeat(MAX_TOOL_OUTPUT_CODE_UNITS));
    assert_eq!(
        run_command(
            Some(json!({"stdout": stdout_over, "stderr": stderr_over})),
            vec![]
        ),
        Some(format!(
            "{marker}{stdout}\n{marker}{stderr}",
            marker = TOOL_OUTPUT_TAIL_MARKER,
            stdout = "a".repeat(MAX_TOOL_OUTPUT_CODE_UNITS),
            stderr = "b".repeat(MAX_TOOL_OUTPUT_CODE_UNITS)
        ))
    );
    let message = "m".repeat(MAX_TOOL_OUTPUT_CODE_UNITS + 1);
    assert_eq!(
        run_command(Some(json!({"message": message.clone()})), vec![]),
        Some(message)
    );
}

#[test]
// Spec 05 B178, A57. One output never exceeds 262,144 UTF-8 bytes.
fn a57_b178_output_byte_limit_at_bound_one_past_and_large() {
    let prefix_len = MAX_TOOL_OUTPUT_BYTES - TOOL_OUTPUT_END_MARKER.len();
    for command in [true, false] {
        let at_bound = "a".repeat(MAX_TOOL_OUTPUT_BYTES);
        let output =
            run_tool(command, Some(json!(at_bound.clone())), vec![]).expect("at bound output");
        assert_eq!(output.len(), MAX_TOOL_OUTPUT_BYTES);
        assert!(!output.ends_with(TOOL_OUTPUT_END_MARKER));

        let one_past = "a".repeat(MAX_TOOL_OUTPUT_BYTES + 1);
        let output = run_tool(command, Some(json!(one_past)), vec![]).expect("cut output");
        assert_eq!(output.len(), MAX_TOOL_OUTPUT_BYTES);
        assert!(output.ends_with(TOOL_OUTPUT_END_MARKER));
        assert_eq!(&output[..prefix_len], "a".repeat(prefix_len).as_str());

        let large = format!("START{}", "a".repeat(300_000));
        let output = run_tool(command, Some(json!(large)), vec![]).expect("large output");
        assert!(output.len() <= MAX_TOOL_OUTPUT_BYTES);
        assert!(output.starts_with("START"));
        assert!(output.ends_with(TOOL_OUTPUT_END_MARKER));
    }
    let multibyte = "😀".repeat(70_000);
    let output = run_generic(Some(json!(multibyte)), vec![]).expect("multibyte output");
    assert!(output.len() <= MAX_TOOL_OUTPUT_BYTES);
    assert!(output.starts_with("😀"));
    assert!(output.ends_with(TOOL_OUTPUT_END_MARKER));
}
