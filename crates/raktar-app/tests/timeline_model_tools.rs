mod support;
use support::timeline_model::*;

#[test]
fn b14_b15_b16_b17_b22_b63_b67_a6_a18_tool_plan_error_and_notice_rows() {
    let items = vec![
        item(
            "r1",
            "r1",
            1,
            "reasoning",
            "completed",
            json!({"text": "**think**"}),
        ),
        item(
            "c1",
            "r1",
            2,
            "command",
            "completed",
            json!({"title": "Run tests", "input": "cargo\u{1B}test", "output": "ok"}),
        ),
        item("c2", "r1", 3, "command", "failed", json!({"title": ""})),
        item(
            "p1",
            "r1",
            4,
            "plan",
            "running",
            json!({"steps": [
                {"text": "one", "state": "completed"},
                {"text": "two", "state": "running"},
                {"text": "three", "state": "pending"},
                {"text": "four", "state": "pending"}
            ]}),
        ),
        item(
            "e1",
            "r1",
            5,
            "error",
            "failed",
            json!({"tag": "mystery", "message": "gone"}),
        ),
        item(
            "n1",
            "r1",
            6,
            "notice",
            "completed",
            json!({"text": "Server restarted"}),
        ),
    ];
    let rows = timeline_rows(&Value::Null, &[run("r1", "completed")], &[], &items, None);
    let tools = tool_rows(&rows);
    assert_eq!(tools.len(), 6);
    assert_eq!(tools[0].kind, ToolRowKind::Reasoning);
    assert!(tools[0].has_detail);
    assert_eq!(tools[1].label, "Run tests");
    assert_eq!(tools[1].state_mark, None);
    assert!(tools[1].has_detail);
    assert_eq!(tools[2].label, "Command");
    assert_eq!(tools[2].state_mark, Some(ToolStateMark::Failed));
    assert_eq!(tools[3].kind, ToolRowKind::Plan);
    assert!(tools[3].label.contains('1') && tools[3].label.contains('4'));
    assert!(tools[3].label.contains("two"));
    assert_eq!(tools[4].label, "Agent error");
    assert_eq!(tools[4].text.as_deref(), Some("gone"));
    assert_eq!(tools[5].kind, ToolRowKind::Notice);
    assert_eq!(tools[5].text.as_deref(), Some("Server restarted"));
    assert!(!tools[5].has_detail);
}

#[test]
fn b16_b21_h3_a6_approval_wait_makes_tool_row_waiting_and_hides_thinking() {
    let items = vec![
        item(
            "c1",
            "r1",
            1,
            "command",
            "running",
            json!({"title": "echo hello"}),
        ),
        item(
            "req",
            "r1",
            2,
            "approval_request",
            "waiting",
            json!({"request_id": "req-1", "kind": "command", "detail": "echo hello"}),
        ),
    ];
    let pending = vec![json!({"request_id": "req-1", "kind": "command", "answer_state": "live"})];
    let rows = timeline_rows(
        &Value::Null,
        &[run("r1", "running")],
        &pending,
        &items,
        None,
    );
    let tools = tool_rows(&rows);
    let command = tools
        .iter()
        .find(|tool| tool.item_id == "c1")
        .expect("command row");
    assert_eq!(command.kind, ToolRowKind::Command);
    assert_eq!(command.state_mark, Some(ToolStateMark::Waiting));
    assert!(!tools.iter().any(|tool| tool.kind == ToolRowKind::Thinking));
    assert!(tools.iter().any(|tool| tool.kind == ToolRowKind::Status));
}

#[test]
fn b16_g5_two_running_calls_mark_only_the_newest_row_waiting() {
    let items = vec![
        item("c1", "r1", 1, "command", "running", json!({"title": "old"})),
        item("c2", "r1", 2, "command", "running", json!({"title": "new"})),
        item(
            "req",
            "r1",
            3,
            "approval_request",
            "waiting",
            json!({"request_id": "req-1", "kind": "command", "detail": "new"}),
        ),
    ];
    let pending = vec![json!({"request_id": "req-1", "kind": "command", "answer_state": "live"})];
    let rows = timeline_rows(
        &Value::Null,
        &[run("r1", "running")],
        &pending,
        &items,
        None,
    );
    let tools = tool_rows(&rows);
    let old = tools.iter().find(|tool| tool.item_id == "c1").expect("old");
    let new = tools.iter().find(|tool| tool.item_id == "c2").expect("new");
    assert_eq!(old.state_mark, Some(ToolStateMark::Running));
    assert_eq!(new.state_mark, Some(ToolStateMark::Waiting));
}

#[test]
fn b21_a6_elapsed_time_is_a_value_and_one_status_row_shows() {
    let data = thread_data(
        1,
        vec![json!({"run_id": "r1", "ordinal": 1, "status": "running",
            "started_at": "2026-01-15T17:00:00Z"})],
        vec![item(
            "m1",
            "r1",
            1,
            "message",
            "completed",
            json!({"role": "assistant", "maker": "agent", "text": "one\ntwo", "created_at": "t"}),
        )],
    );
    let mut model = TimelineModel::new().with_clock_source(
        LocalZone::named("UTC").expect("zone"),
        PresentTime::from_unix_seconds(1_768_496_412),
        stand_in_time,
    );
    let _ = model.open_thread(Some("t1".to_string()));
    let _ = model.apply_thread_data(Some(&data));
    let tools = tool_rows(model.rows());
    assert_eq!(
        tools
            .iter()
            .filter(|tool| tool.kind == ToolRowKind::Status)
            .count(),
        1
    );
    let status = tools
        .iter()
        .find(|tool| tool.kind == ToolRowKind::Status)
        .expect("status row");
    assert_eq!(status.label, "Working for 12s");
    let thinking = tools
        .iter()
        .find(|tool| tool.kind == ToolRowKind::Thinking)
        .expect("thinking row");
    assert_eq!(thinking.label, "The agent is working");
}

#[test]
fn b21_h5_status_row_stays_after_the_starting_message() {
    let runs = [json!({"run_id": "r1", "ordinal": 1, "status": "running",
        "user_message_id": "u1"})];
    let items = vec![
        message("u1", "user", 1, "completed", "start", "t", "t"),
        message("u2", "user", 2, "completed", "steer", "t", "t"),
    ];
    let rows = timeline_rows(&Value::Null, &runs, &[], &items, None);
    let ids: Vec<&str> = rows.iter().map(TimelineRow::item_id).collect();
    assert_eq!(ids, vec!["u1", "run-status:r1", "u2", "run-thinking:r1"]);
    let ended = [json!({"run_id": "r1", "ordinal": 1, "status": "completed",
        "user_message_id": "u1"})];
    let rows = timeline_rows(&Value::Null, &ended, &[], &items, None);
    let ids: Vec<&str> = rows.iter().map(TimelineRow::item_id).collect();
    assert_eq!(ids, vec!["u1", "u2"]);
}

#[test]
fn b21_h7_run_that_starts_in_a_third_of_a_second_never_shows_the_start_label() {
    let base = PresentTime::from_unix_seconds(1_768_496_400);
    let items = vec![message("u1", "user", 1, "completed", "start", "t", "t")];
    let starting = thread_data(
        1,
        vec![json!({"run_id": "r1", "ordinal": 1, "status": "starting",
            "requested_at": "2026-01-15T17:00:00Z"})],
        items.clone(),
    );
    let mut model = TimelineModel::new().with_clock_source(
        LocalZone::named("UTC").expect("zone"),
        base,
        stand_in_time,
    );
    let _ = model.open_thread(Some("t1".to_string()));
    let _ = model.apply_thread_data(Some(&starting));
    let label = |rows: &[TimelineRow]| {
        tool_rows(rows)
            .iter()
            .find(|tool| tool.kind == ToolRowKind::Thinking)
            .map(|tool| tool.label.clone())
    };
    assert_eq!(label(model.rows()).as_deref(), Some("The agent is working"));
    let running = thread_data(
        2,
        vec![json!({"run_id": "r1", "ordinal": 1, "status": "running",
            "started_at": "2026-01-15T17:00:00Z"})],
        items,
    );
    let _ = model.apply_thread_data(Some(&running));
    assert_eq!(label(model.rows()).as_deref(), Some("The agent is working"));
}

#[test]
fn b76_h8_active_mark_stays_on_the_last_well_ended_row() {
    let items = vec![
        message("u1", "user", 1, "completed", "start", "t", "t"),
        item(
            "c1",
            "r1",
            2,
            "command",
            "completed",
            json!({"title": "cmd", "output": "ok"}),
        ),
    ];
    let running = [json!({"run_id": "r1", "ordinal": 1, "status": "running"})];
    let rows = timeline_rows(&Value::Null, &running, &[], &items, None);
    let tools = tool_rows(&rows);
    let command = tools
        .iter()
        .find(|tool| tool.item_id == "c1")
        .expect("command");
    assert_eq!(command.state_mark, Some(ToolStateMark::Running));
    assert!(!tools.iter().any(|tool| tool.kind == ToolRowKind::Thinking));
    let mut next_items = items.clone();
    next_items.push(message("u2", "user", 3, "completed", "next", "t", "t"));
    let rows = timeline_rows(&Value::Null, &running, &[], &next_items, None);
    let tools = tool_rows(&rows);
    assert_eq!(
        tools
            .iter()
            .find(|tool| tool.item_id == "c1")
            .map(|tool| tool.state_mark),
        Some(None)
    );
    assert!(tools.iter().any(|tool| tool.kind == ToolRowKind::Thinking));
    let ended = [json!({"run_id": "r1", "ordinal": 1, "status": "completed"})];
    let rows = timeline_rows(&Value::Null, &ended, &[], &items, None);
    let tools = tool_rows(&rows);
    assert_eq!(
        tools
            .iter()
            .find(|tool| tool.item_id == "c1")
            .map(|tool| tool.state_mark),
        Some(None)
    );
    let failed_items = vec![
        message("u1", "user", 1, "completed", "start", "t", "t"),
        item("c1", "r1", 2, "command", "failed", json!({"title": "cmd"})),
    ];
    let rows = timeline_rows(&Value::Null, &running, &[], &failed_items, None);
    let tools = tool_rows(&rows);
    assert_eq!(
        tools
            .iter()
            .find(|tool| tool.item_id == "c1")
            .map(|tool| tool.state_mark),
        Some(Some(ToolStateMark::Failed))
    );
    assert!(tools.iter().any(|tool| tool.kind == ToolRowKind::Thinking));
}

#[test]
fn b76_h8_short_way_gives_the_same_rows_as_a_full_build() {
    let base = thread_data(
        1,
        vec![run("r1", "running")],
        vec![
            message("u1", "user", 1, "completed", "start", "t", "t"),
            item(
                "a1",
                "r1",
                2,
                "message",
                "completed",
                json!({"role": "assistant", "maker": "agent", "text": "old",
                    "created_at": "t"}),
            ),
            item(
                "c1",
                "r1",
                3,
                "command",
                "completed",
                json!({"title": "cmd"}),
            ),
        ],
    );
    let mut model = model_with(base.clone());
    let changed = item(
        "a1",
        "r1",
        2,
        "message",
        "completed",
        json!({"role": "assistant", "maker": "agent", "text": "new",
            "created_at": "t"}),
    );
    let mut overrides = ItemOverrides::new();
    overrides.insert(Arc::new(ItemOverride {
        item_id: "a1".to_string(),
        item: changed.clone(),
    }));
    let mut with_override = base;
    with_override.revision = 2;
    with_override.item_overrides = Some(Arc::new(overrides));
    let _ = model.apply_thread_data(Some(&with_override));
    let full = thread_data(
        2,
        vec![run("r1", "running")],
        vec![
            message("u1", "user", 1, "completed", "start", "t", "t"),
            changed,
            item(
                "c1",
                "r1",
                3,
                "command",
                "completed",
                json!({"title": "cmd"}),
            ),
        ],
    );
    let expected = model_with(full);
    assert_eq!(model.rows(), expected.rows());
}

#[test]
fn b76_h9_active_thought_row_shows_first_sentence_label() {
    let items = vec![
        message("u1", "user", 1, "completed", "start", "t", "t"),
        item(
            "r1",
            "r1",
            2,
            "reasoning",
            "completed",
            json!({"text": "# Heading\nBody text. More."}),
        ),
    ];
    let running = [json!({"run_id": "r1", "ordinal": 1, "status": "running"})];
    let rows = timeline_rows(&Value::Null, &running, &[], &items, None);
    let tools = tool_rows(&rows);
    let thought = tools
        .iter()
        .find(|tool| tool.item_id == "r1")
        .expect("thought");
    assert_eq!(thought.label, "Heading");
    assert_eq!(thought.state_mark, Some(ToolStateMark::Running));
    let mut next_items = items.clone();
    next_items.push(message("u2", "user", 3, "completed", "next", "t", "t"));
    let rows = timeline_rows(&Value::Null, &running, &[], &next_items, None);
    let tools = tool_rows(&rows);
    let thought = tools
        .iter()
        .find(|tool| tool.item_id == "r1")
        .expect("thought");
    assert_eq!(thought.label, "Reasoning");
    assert_eq!(thought.state_mark, None);
    let ended = [json!({"run_id": "r1", "ordinal": 1, "status": "completed"})];
    let rows = timeline_rows(&Value::Null, &ended, &[], &items, None);
    let tools = tool_rows(&rows);
    let thought = tools
        .iter()
        .find(|tool| tool.item_id == "r1")
        .expect("thought");
    assert_eq!(thought.label, "Reasoning");
    assert_eq!(thought.state_mark, None);
}

#[test]
fn b64_a18_interrupted_run_row_stands_at_run_end_and_stays_later() {
    let runs = vec![
        json!({"run_id": "r1", "ordinal": 1, "status": "interrupted", "stopped_by": "person"}),
        run("r2", "completed"),
    ];
    let items = vec![
        item(
            "m1",
            "r1",
            1,
            "message",
            "completed",
            json!({"role": "assistant", "maker": "agent", "text": "cut", "created_at": "t"}),
        ),
        item(
            "m2",
            "r2",
            2,
            "message",
            "completed",
            json!({"role": "assistant", "maker": "agent", "text": "next", "created_at": "t"}),
        ),
    ];
    let rows = timeline_rows(&Value::Null, &runs, &[], &items, None);
    assert_eq!(rows.len(), 3);
    assert!(matches!(&rows[0], TimelineRow::Assistant(_)));
    assert!(matches!(
        &rows[1],
        TimelineRow::Tool(tool) if tool.kind == ToolRowKind::InterruptedRun
    ));
    assert!(matches!(&rows[2], TimelineRow::Assistant(_)));
}

#[test]
fn b17_a6_open_row_detail_keeps_open_on_update_and_closes_when_detail_goes() {
    let data = thread_data(
        1,
        vec![run("r1", "completed")],
        vec![item(
            "c1",
            "r1",
            1,
            "command",
            "completed",
            json!({"title": "cmd", "output": "first"}),
        )],
    );
    let mut model = model_with(data.clone());
    model.toggle_open_row("c1");
    let mut changed = data.clone();
    changed.revision = 2;
    changed.projection = Some(Arc::new(json!({
        "thread": {"thread_id": "t1"},
        "runs": [run("r1", "completed")],
        "pending_requests": [],
        "items": [item("c1", "r1", 1, "command", "completed",
            json!({"title": "cmd", "output": "second"}))]
    })));
    let _ = model.apply_thread_data(Some(&changed));
    assert!(model.is_row_open("c1"));
    assert!(
        model
            .tool_detail("c1")
            .is_some_and(|detail| detail.iter().any(|part| part.text.contains("second")))
    );
    let mut gone = changed;
    gone.revision = 3;
    gone.projection = Some(Arc::new(json!({
        "thread": {"thread_id": "t1"},
        "runs": [run("r1", "completed")],
        "pending_requests": [],
        "items": [item("c1", "r1", 1, "command", "completed", json!({"title": "cmd"}))]
    })));
    let _ = model.apply_thread_data(Some(&gone));
    assert!(!model.is_row_open("c1"));
    assert!(model.tool_detail("c1").is_none());
}

#[test]
fn b21_g6_ending_the_streaming_answer_takes_the_full_build() {
    let base = thread_data(
        1,
        vec![run("r1", "running")],
        vec![message("a1", "assistant", 1, "running", "part", "x", "t1")],
    );
    let mut model = model_with(base.clone());
    assert!(
        !tool_rows(model.rows())
            .iter()
            .any(|tool| tool.kind == ToolRowKind::Thinking)
    );
    let mut overrides = ItemOverrides::new();
    overrides.insert(Arc::new(ItemOverride {
        item_id: "a1".to_string(),
        item: message("a1", "assistant", 1, "completed", "part two", "x", "t2"),
    }));
    let mut next = base;
    next.revision = 2;
    next.item_overrides = Some(Arc::new(overrides));
    let _ = model.apply_thread_data(Some(&next));
    assert!(
        tool_rows(model.rows())
            .iter()
            .any(|tool| tool.kind == ToolRowKind::Thinking)
    );
}

#[test]
fn b25_g4_open_row_stays_open_when_content_arrives_after_return() {
    let data = thread_data(
        1,
        vec![run("r1", "completed")],
        vec![item(
            "c1",
            "r1",
            1,
            "command",
            "completed",
            json!({"title": "cmd", "output": "first"}),
        )],
    );
    let mut model = model_with(data.clone());
    model.toggle_open_row("c1");
    model.leave_thread("c1", None, 0);
    let _ = model.open_thread(Some("t2".to_string()));
    let _ = model.open_thread(Some("t1".to_string()));
    let mut pending = data.clone();
    pending.revision = 2;
    pending.projection = None;
    let _ = model.apply_thread_data(Some(&pending));
    assert!(model.is_row_open("c1"));
    let mut loaded = data;
    loaded.revision = 3;
    let _ = model.apply_thread_data(Some(&loaded));
    assert!(model.is_row_open("c1"));
    assert!(model.tool_detail("c1").is_some());
}
