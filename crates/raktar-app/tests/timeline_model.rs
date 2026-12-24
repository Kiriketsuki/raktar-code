use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use raktar_app::local_time::{ClockStyle, LocalZone, PresentTime, TimeDisplay};
use raktar_app::route_view::{ItemOverride, ItemOverrides, ThreadData};
use raktar_app::timeline_follow::{
    FollowEvent, FollowMode, FollowState, KEPT_PLACE_LIMIT, KeptPlace, KeptPlaces,
};
use raktar_app::timeline_layout::{
    column_layout, shown_text_height, text_is_foldable, user_box_max_width,
};
use raktar_app::timeline_model::{COPY_FEEDBACK, ClipboardPort, TimelineModel};
use raktar_app::timeline_rows::{
    EarlyMessage, MessageRole, StatusMark, TimelineRow, shows_empty_note, timeline_rows,
};
use raktar_app::tool_rows::{ToolRow, ToolRowKind, ToolStateMark};
use raktar_client::ThreadPhase;
use serde_json::{Value, json};

fn message(
    id: &str,
    role: &str,
    ordinal: u64,
    status: &str,
    text: &str,
    created: &str,
    updated: &str,
) -> Value {
    json!({
        "item_id": id,
        "thread_id": "t1",
        "run_id": "r1",
        "ordinal": ordinal,
        "type": "message",
        "status": status,
        "body": {"role": role, "maker": "user", "text": text, "created_at": created},
        "updated_at": updated
    })
}

fn run(id: &str, status: &str) -> Value {
    json!({"run_id": id, "thread_id": "t1", "ordinal": 1, "status": status})
}

fn thread_data(revision: u64, runs: Vec<Value>, items: Vec<Value>) -> ThreadData {
    let projection = json!({"thread": {"thread_id": "t1"}, "runs": runs, "pending_requests": [], "items": items});
    ThreadData {
        thread_id: "t1".to_string(),
        revision,
        phase: ThreadPhase::Live,
        has_projection: true,
        failure: None,
        absent: false,
        title: None,
        note: None,
        projection: Some(Arc::new(projection)),
        item_overrides: None,
    }
}

fn user_row(rows: &[TimelineRow]) -> &raktar_app::timeline_rows::MessageRow {
    rows.iter()
        .find_map(|row| match row {
            TimelineRow::User(message) => Some(message),
            _ => None,
        })
        .expect("user row")
}

fn messages(rows: &[TimelineRow]) -> Vec<&raktar_app::timeline_rows::MessageRow> {
    rows.iter()
        .filter_map(|row| match row {
            TimelineRow::User(message) | TimelineRow::Assistant(message) => Some(message),
            TimelineRow::Tool(_) | TimelineRow::Approval(_) => None,
        })
        .collect()
}

fn tool_rows(rows: &[TimelineRow]) -> Vec<&ToolRow> {
    rows.iter()
        .filter_map(|row| match row {
            TimelineRow::Tool(tool) => Some(tool),
            _ => None,
        })
        .collect()
}

fn item(id: &str, run_id: &str, ordinal: u64, kind: &str, status: &str, body: Value) -> Value {
    json!({
        "item_id": id,
        "thread_id": "t1",
        "run_id": run_id,
        "ordinal": ordinal,
        "type": kind,
        "status": status,
        "body": body,
        "updated_at": "t"
    })
}

fn stand_in_time(
    server: &str,
    _zone: &LocalZone,
    _now: PresentTime,
    style: ClockStyle,
) -> Option<TimeDisplay> {
    let form = match style {
        ClockStyle::TwelveHour => "12h",
        ClockStyle::TwentyFourHour => "24h",
    };
    Some(TimeDisplay {
        time: format!("{form}:{server}"),
        hint: format!("hint:{form}"),
    })
}

struct FakeClipboard {
    copied: Option<String>,
    fail: Option<String>,
}

impl ClipboardPort for FakeClipboard {
    fn write(&mut self, text: &str) -> Result<(), String> {
        if let Some(reason) = &self.fail {
            return Err(reason.clone());
        }
        self.copied = Some(text.to_string());
        Ok(())
    }
}

fn model_with(data: ThreadData) -> TimelineModel {
    let mut model = TimelineModel::new();
    let _ = model.open_thread(Some("t1".to_string()));
    let _ = model.apply_thread_data(Some(&data));
    model
}

#[test]
fn b7_b9_b10_b11_b13_a4_a5_rows_follow_ordinal_and_skip_unknown_kinds() {
    let user = message(
        "m2",
        "user",
        20,
        "completed",
        "hi\nthere",
        "2026-01-15T17:00:00Z",
        "x",
    );
    let assistant = message(
        "m1",
        "assistant",
        5,
        "completed",
        "answer",
        "2026-01-15T17:00:01Z",
        "2026-01-15T17:00:02Z",
    );
    let unknown =
        json!({"item_id": "x", "ordinal": 9, "type": "reasoning", "status": "running", "body": {}});
    let rows = timeline_rows(
        &Value::Null,
        &[run("r1", "completed")],
        &[],
        &[user, unknown, assistant],
        None,
    );
    let items = messages(&rows);
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].item_id, "m1");
    assert_eq!(items[0].role, MessageRole::Assistant);
    assert_eq!(items[0].time.as_deref(), Some("2026-01-15T17:00:02Z"));
    assert_eq!(items[1].item_id, "m2");
    assert_eq!(items[1].role, MessageRole::User);
    assert_eq!(items[1].text.as_ref(), "hi\nthere");
    assert_eq!(items[1].time.as_deref(), Some("2026-01-15T17:00:00Z"));
}

#[test]
fn b8_a4_early_row_sits_at_end_and_commit_replaces_it() {
    let early = EarlyMessage {
        message_id: "m2".to_string(),
        text: "hello".to_string(),
        created_at: Some("2026-01-15T17:00:00Z".to_string()),
    };
    let first = message(
        "m1",
        "user",
        1,
        "completed",
        "old",
        "2026-01-15T16:00:00Z",
        "x",
    );
    let rows = timeline_rows(
        &Value::Null,
        &[],
        &[],
        std::slice::from_ref(&first),
        Some(&early),
    );
    assert_eq!(rows.len(), 2);
    assert_eq!(messages(&rows)[1].item_id, "m2");
    let committed = message(
        "m2",
        "user",
        2,
        "completed",
        "hello",
        "2026-01-15T17:00:00Z",
        "x",
    );
    let rows = timeline_rows(
        &Value::Null,
        &[run("r1", "completed")],
        &[],
        &[first.clone(), committed.clone()],
        Some(&early),
    );
    assert_eq!(rows.len(), 2);
    assert_eq!(messages(&rows)[1].status, "completed");
}

#[test]
fn b8_e9_a4_queued_run_removes_the_early_row() {
    let early = EarlyMessage {
        message_id: "m2".to_string(),
        text: "hello".to_string(),
        created_at: None,
    };
    let first = message("m1", "user", 1, "completed", "old", "x", "x");
    let queued_run = json!({"run_id": "r2", "ordinal": 2, "status": "queued",
        "queued_message": {"message_id": "m2", "maker": "user", "text": "hello", "created_at": "x"}});
    let rows = timeline_rows(
        &Value::Null,
        &[queued_run],
        &[],
        std::slice::from_ref(&first),
        Some(&early),
    );
    assert_eq!(rows.len(), 1);
    let mut queued_item = message("m2", "user", 2, "completed", "hello", "x", "x");
    queued_item["run_id"] = json!("r2");
    let rows = timeline_rows(
        &Value::Null,
        &[run("r2", "queued")],
        &[],
        &[first, queued_item],
        Some(&early),
    );
    assert_eq!(rows.len(), 1);
}

#[test]
fn b7_e9_queued_run_items_stay_hidden() {
    let shown = message("m1", "user", 1, "completed", "shown", "x", "x");
    let mut hidden = message("m2", "user", 2, "completed", "held", "x", "x");
    hidden["run_id"] = json!("r2");
    let runs = [
        run("r1", "completed"),
        json!({"run_id": "r2", "status": "queued"}),
    ];
    let rows = timeline_rows(&Value::Null, &runs, &[], &[shown, hidden], None);
    let items = messages(&rows);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].item_id, "m1");
}

#[test]
fn b10_b12_b13_e6_e7_a5_status_marks_empty_note_and_streaming() {
    let streaming = message("m1", "assistant", 1, "running", "part", "x", "y");
    let empty = message("m2", "assistant", 2, "completed", "", "x", "y");
    let failed = message("m3", "assistant", 3, "failed", "bad", "x", "y");
    let user = message("m4", "user", 4, "interrupted", "cut", "x", "y");
    let rows = timeline_rows(
        &Value::Null,
        &[run("r1", "failed")],
        &[],
        &[streaming, empty, failed, user],
        None,
    );
    let items = messages(&rows);
    assert!(items[0].streaming);
    assert_eq!(items[0].time, None);
    assert!(items[1].empty_response);
    assert!(items[1].time.is_some());
    assert_eq!(items[2].status_mark, Some(StatusMark::Failed));
    assert_eq!(items[3].status_mark, Some(StatusMark::Interrupted));
}

#[test]
fn b11_b60_a17_copy_control_rules() {
    let first = message("a1", "assistant", 1, "completed", "one", "x", "y");
    let last = message("a2", "assistant", 2, "completed", "**two**", "x", "y");
    let user = message("u1", "user", 3, "completed", "typed", "x", "y");
    let running = [run("r1", "running")];
    let rows = timeline_rows(
        &Value::Null,
        &running,
        &[],
        &[first.clone(), last.clone(), user.clone()],
        None,
    );
    let items = messages(&rows);
    assert!(!items[0].copy_source);
    assert!(!items[1].copy_source);
    assert!(items[2].copy_source);
    assert_eq!(items[2].text.as_ref(), "typed");
    let ended = timeline_rows(
        &Value::Null,
        &[run("r1", "completed")],
        &[],
        &[first, last.clone(), user],
        None,
    );
    let items = messages(&ended);
    assert!(items[1].copy_source);
    assert_eq!(items[1].text.as_ref(), "**two**");
    let empty_last = message("a3", "assistant", 3, "completed", "", "x", "y");
    let rows = timeline_rows(
        &Value::Null,
        &[run("r1", "completed")],
        &[],
        &[last, empty_last],
        None,
    );
    assert!(!messages(&rows)[1].copy_source);
}

#[test]
fn b36_e1_a10_empty_note_needs_no_rows_and_no_active_run() {
    assert!(shows_empty_note(&[], &[]));
    assert!(!shows_empty_note(&[], &[run("r1", "queued")]));
    assert!(!shows_empty_note(&[], &[run("r1", "running")]));
    assert!(shows_empty_note(&[], &[run("r1", "completed")]));
    let rows = timeline_rows(
        &Value::Null,
        &[],
        &[],
        &[message("m1", "user", 1, "completed", "hi", "x", "y")],
        None,
    );
    assert!(!shows_empty_note(&rows, &[]));
}

#[test]
fn b25_b26_b27_b28_b29_e17_follow_transitions() {
    let state = FollowState::new();
    assert_eq!(state.mode(), FollowMode::Following);
    let state = state.apply(FollowEvent::NewContent);
    assert!(state.is_following());
    let state = state.apply(FollowEvent::PersonScrolled {
        distance_from_end: 200.0,
    });
    assert_eq!(state.mode(), FollowMode::Released { at_end: false });
    assert!(state.shows_scroll_to_end());
    assert_eq!(
        state.apply(FollowEvent::NewContent).mode(),
        FollowMode::Released { at_end: false }
    );
    let state = state.apply(FollowEvent::JumpToEnd);
    assert!(state.is_following());
    let state = state.apply(FollowEvent::Left);
    assert_eq!(state.mode(), FollowMode::Released { at_end: true });
    let state = state.apply(FollowEvent::PersonScrolled {
        distance_from_end: 10.0,
    });
    assert_eq!(state.mode(), FollowMode::Released { at_end: true });
    let state = state.apply(FollowEvent::PersonScrolled {
        distance_from_end: 100.0,
    });
    assert_eq!(state.mode(), FollowMode::Released { at_end: false });
    let state = state.apply(FollowEvent::PersonScrolled {
        distance_from_end: 5.0,
    });
    assert!(state.is_following());
}

#[test]
fn b25_a8_kept_place_holds_row_offset_open_rows_and_cap() {
    let mut model = TimelineModel::new();
    let _ = model.open_thread(Some("t1".to_string()));
    model.toggle_open_row("row-a");
    model.leave_thread("m5", Some(3), -12);
    let saved = model.kept_places().get("t1").expect("saved place");
    assert_eq!(saved.first_row, "m5");
    assert_eq!(saved.block_index, Some(3));
    assert_eq!(saved.offset, -12);
    assert!(saved.open_rows.contains("row-a"));
    assert!(saved.follow_was_on);
    let restored = model.open_thread(Some("t1".to_string())).expect("restored");
    assert_eq!(restored.first_row, "m5");
    assert_eq!(restored.block_index, Some(3));
    assert!(model.is_row_open("row-a"));
    assert!(model.follow().is_following());
    model.open_thread(Some("t2".to_string()));
    model.person_scrolled(200.0);
    model.toggle_open_row("row-b");
    model.leave_thread("m9", None, 4);
    model.open_thread(Some("t1".to_string()));
    let restored = model.open_thread(Some("t2".to_string())).expect("t2 place");
    assert!(!restored.follow_was_on);
    assert!(model.is_row_open("row-b"));
    assert!(model.follow().shows_scroll_to_end());
}

#[test]
fn b25_kept_places_keep_last_hundred_threads() {
    let mut places = KeptPlaces::new();
    for index in 0..KEPT_PLACE_LIMIT + 1 {
        let id = format!("t{index}");
        places.put(
            &id,
            KeptPlace {
                first_row: "m".to_string(),
                block_index: None,
                offset: 0,
                open_rows: BTreeSet::new(),
                expanded_rows: BTreeSet::new(),
                follow_was_on: false,
                at_end: false,
            },
        );
    }
    assert_eq!(places.len(), KEPT_PLACE_LIMIT);
    assert!(places.get("t0").is_none());
    assert!(places.get("t1").is_some());
    assert!(places.take(&format!("t{}", KEPT_PLACE_LIMIT)).is_some());
}

#[test]
fn z2_open_thread_restores_expanded_folded_rows() {
    let mut model = model_with(thread_data(
        1,
        vec![run("r1", "completed")],
        vec![message("u1", "user", 1, "completed", "long", "x", "x")],
    ));
    model.toggle_expanded("u1");
    assert!(model.is_expanded("u1"));
    model.leave_thread("default", None, 0);
    model.open_thread(Some("t2".to_string()));
    assert!(!model.is_expanded("u1"));
    model.open_thread(Some("t1".to_string()));
    assert!(model.is_expanded("u1"));
}

#[test]
fn b17_b220_a69_model_uses_clock_style_and_time_source() {
    let data = thread_data(
        1,
        vec![run("r1", "completed")],
        vec![message(
            "m1",
            "user",
            1,
            "completed",
            "hi",
            "2026-01-15T17:00:00Z",
            "x",
        )],
    );
    let mut model = TimelineModel::new().with_clock_source(
        LocalZone::named("UTC").expect("zone"),
        PresentTime::from_unix_seconds(0),
        stand_in_time,
    );
    let _ = model.open_thread(Some("t1".to_string()));
    let _ = model.apply_thread_data(Some(&data));
    let time = user_row(model.rows()).time.clone().expect("row time");
    assert_eq!(
        model.time_display(&time).expect("shown").time,
        "24h:2026-01-15T17:00:00Z"
    );
    model.set_clock_style(ClockStyle::TwelveHour);
    assert_eq!(
        model.time_display(&time).expect("shown").time,
        "12h:2026-01-15T17:00:00Z"
    );
    assert_eq!(model.time_display(&time).expect("shown").hint, "hint:12h");
}

#[test]
fn b23_b24_a7_streaming_growth_keeps_row_and_completion_adds_time() {
    let mut model = model_with(thread_data(
        1,
        vec![run("r1", "running")],
        vec![message("m1", "assistant", 1, "running", "part", "x", "t1")],
    ));
    assert!(messages(model.rows())[0].streaming);
    let next = thread_data(
        2,
        vec![run("r1", "completed")],
        vec![message(
            "m1",
            "assistant",
            1,
            "completed",
            "part two",
            "x",
            "t2",
        )],
    );
    assert!(model.apply_thread_data(Some(&next)));
    let row = messages(model.rows())[0];
    assert_eq!(row.item_id, "m1");
    assert_eq!(row.text.as_ref(), "part two");
    assert!(!row.streaming);
    assert_eq!(row.time.as_deref(), Some("t2"));
}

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
            .is_some_and(|text| text.contains("second"))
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

#[test]
fn b60_e19_a17_copy_uses_source_and_reports_a_refusal_with_a_notice() {
    let mut model = model_with(thread_data(
        1,
        vec![run("r1", "completed")],
        vec![message("u1", "user", 1, "completed", "typed", "x", "x")],
    ));
    let mut clipboard = FakeClipboard {
        copied: None,
        fail: None,
    };
    assert!(model.copy_row("u1", &mut clipboard, Duration::from_secs(1)));
    assert_eq!(clipboard.copied.as_deref(), Some("typed"));
    assert!(model.is_copied("u1", Duration::from_secs(1)));
    assert!(!model.is_copied("u1", Duration::from_secs(1) + COPY_FEEDBACK));
    assert!(!model.copy_row("missing", &mut clipboard, Duration::from_secs(2)));
    let mut failing = FakeClipboard {
        copied: None,
        fail: Some("refused".to_string()),
    };
    assert!(!model.copy_row("u1", &mut failing, Duration::from_secs(2)));
    assert_eq!(
        model.notice().map(|item| item.reason.as_str()),
        Some("refused")
    );
    model.dismiss_notice();
    assert!(model.notice().is_none());
}

#[test]
fn b8_a4_model_replaces_the_early_row_with_the_committed_item() {
    let mut model = model_with(thread_data(1, vec![], vec![]));
    assert!(model.shows_empty_note());
    let early = EarlyMessage {
        message_id: "m1".to_string(),
        text: "hi".to_string(),
        created_at: None,
    };
    assert!(model.set_early(Some(early.clone())));
    assert_eq!(messages(model.rows())[0].status, "pending");
    let next = thread_data(
        2,
        vec![run("r1", "completed")],
        vec![message("m1", "user", 1, "completed", "hi", "t", "t")],
    );
    assert!(model.apply_thread_data(Some(&next)));
    assert_eq!(messages(model.rows()).len(), 1);
    assert_eq!(messages(model.rows())[0].status, "completed");
    let queued = thread_data(
        3,
        vec![json!({"run_id": "r2", "status": "queued",
            "queued_message": {"message_id": "m2"}})],
        vec![],
    );
    let _ = model.set_early(Some(EarlyMessage {
        message_id: "m2".to_string(),
        text: "q".to_string(),
        created_at: None,
    }));
    let _ = model.apply_thread_data(Some(&queued));
    assert!(messages(model.rows()).is_empty());
}

#[test]
fn b46_b47_a13_column_margins_box_and_fold_sizes() {
    let wide = column_layout(1600.0, 1600.0);
    assert_eq!(wide.width, 736.0);
    assert!(wide.side_margin >= 48.0);
    let narrow = column_layout(639.0, 639.0);
    assert_eq!(narrow.side_margin, 12.0);
    assert_eq!(narrow.width, 615.0);
    let docked = column_layout(1024.0, 768.0);
    assert_eq!(docked.width, 672.0);
    assert_eq!(docked.side_margin, 48.0);
    let narrow_docked = column_layout(700.0, 444.0);
    assert_eq!(narrow_docked.width, 348.0);
    assert_eq!(narrow_docked.side_margin, 48.0);
    assert_eq!(user_box_max_width(736.0), 736.0 * 0.8);
    assert!(text_is_foldable(352.0));
    assert!(!text_is_foldable(351.9));
    assert_eq!(shown_text_height(600.0, false), 176.0);
    assert_eq!(shown_text_height(600.0, true), 600.0);
}

#[test]
fn e10_e15_e16_a11_open_thread_clears_and_keeps_rows_on_phase_change() {
    let data = thread_data(
        1,
        vec![run("r1", "completed")],
        vec![message("m1", "user", 1, "completed", "hi", "x", "x")],
    );
    let mut model = model_with(data.clone());
    let mut held = data;
    held.revision = 2;
    held.phase = ThreadPhase::Held;
    assert!(!model.apply_thread_data(Some(&held)));
    assert_eq!(model.rows().len(), 1);
    model.open_thread(None);
    assert!(model.rows().is_empty());
    assert!(!model.shows_empty_note());
}
