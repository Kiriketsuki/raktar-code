//! Pure status row, thinking row and interrupted run row of spec 11 B21 and B64.

use std::collections::HashSet;
use std::time::Duration;

use jiff::Timestamp;
use serde_json::Value;

use crate::thought_label::thought_label;
use crate::thread_status::{
    STATUS_CANCELLED, STATUS_COMPLETED, STATUS_FAILED, STATUS_INTERRUPTED, STATUS_PENDING,
    STATUS_PREPARING, STATUS_RUNNING, STATUS_STARTING, STATUS_WAITING,
};
use crate::timeline_rows::TimelineRow;
use crate::timeline_rows::TimelineRow::Tool;
use crate::tool_row_texts as texts;
use crate::tool_rows::{KnownItemType, ToolRow, ToolRowKind, ToolStateMark};

pub const RUN_STATUS_TICK: Duration = Duration::from_secs(1);
pub const START_WAIT_SECONDS: i64 = 1;
pub const STATUS_ID_PREFIX: &str = "run-status:";
pub const THINKING_ID_PREFIX: &str = "run-thinking:";
pub const STOP_ID_PREFIX: &str = "run-stop:";
const RUN_ID_FIELD: &str = "run_id";
const ORDINAL_FIELD: &str = "ordinal";
const STATUS_FIELD: &str = "status";
const STARTED_AT_FIELD: &str = "started_at";
const REQUESTED_AT_FIELD: &str = "requested_at";
const USER_MESSAGE_ID_FIELD: &str = "user_message_id";
const STOPPED_BY_FIELD: &str = "stopped_by";
const ITEM_ID_FIELD: &str = "item_id";
const ITEM_RUN_ID_FIELD: &str = "run_id";
const ITEM_TYPE_FIELD: &str = "type";
const ITEM_BODY_FIELD: &str = "body";
const ITEM_TEXT_FIELD: &str = "text";
const ITEM_ROLE_FIELD: &str = "role";
const ITEM_TYPE_MESSAGE: &str = "message";
const ITEM_TYPE_REASONING: &str = "reasoning";
const ITEM_TYPE_APPROVAL_REQUEST: &str = "approval_request";
const STATUS_DECLINED: &str = "declined";
const ROLE_USER: &str = "user";
const ROLE_ASSISTANT: &str = "assistant";
const WORK_STATUSES: [&str; 3] = [STATUS_PREPARING, STATUS_STARTING, STATUS_RUNNING];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderState {
    Start,
    Working,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StatusPlace {
    AfterItem(String),
    BeforeItem(String),
    AtEnd,
}

pub fn run_started_seconds(run: &Value) -> Option<i64> {
    let text = field(run, STARTED_AT_FIELD).or_else(|| field(run, REQUESTED_AT_FIELD))?;
    text.parse::<Timestamp>().ok().map(Timestamp::as_second)
}

pub fn status_label_for(started: Option<i64>, now_seconds: i64) -> String {
    let elapsed = started
        .map(|start| now_seconds.saturating_sub(start).max(0) as u64)
        .unwrap_or(0);
    texts::status_label(Duration::from_secs(elapsed))
}

pub fn active_work_run(runs: &[Value]) -> Option<&Value> {
    runs.iter()
        .filter(|run| field(run, STATUS_FIELD).is_some_and(|s| WORK_STATUSES.contains(&s)))
        .max_by_key(|run| run.get(ORDINAL_FIELD).and_then(Value::as_u64).unwrap_or(0))
}

pub fn status_row(run: &Value, now_seconds: i64) -> Option<ToolRow> {
    let run_id = field(run, RUN_ID_FIELD)?;
    Some(ToolRow {
        item_id: format!("{STATUS_ID_PREFIX}{run_id}"),
        run_id: Some(run_id.to_string()),
        kind: ToolRowKind::Status,
        icon: ToolRowKind::Status.icon(),
        label: status_label_for(run_started_seconds(run), now_seconds),
        state_mark: None,
        has_detail: false,
        time: None,
        text: None,
        changed_files: Vec::new(),
        item_status: None,
        thought: None,
        plan_open: false,
    })
}

pub fn provider_state(run: &Value, now_seconds: i64) -> ProviderState {
    match field(run, STATUS_FIELD) {
        Some(STATUS_PREPARING) | Some(STATUS_STARTING)
            if start_age_seconds(run, now_seconds) >= START_WAIT_SECONDS =>
        {
            ProviderState::Start
        }
        _ => ProviderState::Working,
    }
}

fn start_age_seconds(run: &Value, now_seconds: i64) -> i64 {
    run_started_seconds(run)
        .map(|start| now_seconds.saturating_sub(start).max(0))
        .unwrap_or(0)
}

pub fn thinking_label(state: ProviderState) -> &'static str {
    match state {
        ProviderState::Start => texts::THINKING_START,
        ProviderState::Working => texts::THINKING_WORKING,
    }
}

pub fn thinking_row_for(
    run: &Value,
    last_item: Option<&Value>,
    approval_waiting: bool,
    now_seconds: i64,
) -> Option<ToolRow> {
    thinking_row_for_state(run, last_item, approval_waiting, false, now_seconds)
}

fn thinking_row_for_state(
    run: &Value,
    last_item: Option<&Value>,
    approval_waiting: bool,
    declined: bool,
    now_seconds: i64,
) -> Option<ToolRow> {
    if !field(run, STATUS_FIELD).is_some_and(|status| WORK_STATUSES.contains(&status)) {
        return None;
    }
    if approval_waiting {
        return None;
    }
    if let Some(item) = last_item
        && !thinking_allowed_after(item, declined)
    {
        return None;
    }
    let run_id = field(run, RUN_ID_FIELD)?;
    Some(thinking_row(
        run_id,
        thinking_label(provider_state(run, now_seconds)).to_string(),
    ))
}

pub fn mark_active_row(rows: &mut [TimelineRow], runs: &[Value], ordered_items: &[&Value]) {
    let Some(run) = active_work_run(runs) else {
        return;
    };
    let Some(run_id) = field(run, RUN_ID_FIELD) else {
        return;
    };
    let Some(last_item) = last_item_for_run(ordered_items, run_id) else {
        return;
    };
    if !is_active_item(last_item) {
        return;
    }
    let Some(item_id) = field(last_item, ITEM_ID_FIELD) else {
        return;
    };
    for row in rows {
        let Tool(tool) = row else {
            continue;
        };
        if tool.item_id != item_id {
            continue;
        }
        if tool.state_mark.is_none() {
            tool.state_mark = Some(ToolStateMark::Running);
        }
        if tool.kind == ToolRowKind::Reasoning
            && let Some(text) = reasoning_text(last_item)
            && !text.is_empty()
        {
            tool.label = thought_label(text);
        }
        return;
    }
}

fn is_active_item(item: &Value) -> bool {
    let item_type = field(item, ITEM_TYPE_FIELD).unwrap_or("");
    let status = field(item, STATUS_FIELD).unwrap_or("");
    if is_tool_type(item_type) {
        return matches!(status, STATUS_RUNNING | STATUS_COMPLETED);
    }
    item_type == ITEM_TYPE_REASONING
        && matches!(status, STATUS_RUNNING | STATUS_COMPLETED)
        && reasoning_has_text(item)
}

fn thinking_allowed_after(item: &Value, declined: bool) -> bool {
    let item_type = field(item, ITEM_TYPE_FIELD).unwrap_or("");
    let status = field(item, STATUS_FIELD).unwrap_or("");
    if is_tool_type(item_type) {
        return declined
            || matches!(
                status,
                STATUS_FAILED | STATUS_INTERRUPTED | STATUS_CANCELLED | STATUS_DECLINED
            );
    }
    match item_type {
        ITEM_TYPE_REASONING => match status {
            STATUS_COMPLETED => !reasoning_has_text(item),
            STATUS_RUNNING | STATUS_PENDING | STATUS_WAITING => !reasoning_has_text(item),
            _ => true,
        },
        ITEM_TYPE_MESSAGE => {
            let assistant = item
                .get(ITEM_BODY_FIELD)
                .and_then(|body| field(body, ITEM_ROLE_FIELD))
                == Some(ROLE_ASSISTANT);
            !(assistant && status == STATUS_RUNNING)
        }
        ITEM_TYPE_APPROVAL_REQUEST => status != STATUS_WAITING,
        _ => true,
    }
}

fn reasoning_has_text(item: &Value) -> bool {
    reasoning_text(item).is_some_and(|text| !text.is_empty())
}

fn reasoning_text(item: &Value) -> Option<&str> {
    item.get(ITEM_BODY_FIELD)
        .and_then(|body| field(body, ITEM_TEXT_FIELD))
}

fn is_tool_type(item_type: &str) -> bool {
    KnownItemType::from_wire(item_type).is_some_and(|kind| {
        matches!(
            kind,
            KnownItemType::Command
                | KnownItemType::FileRead
                | KnownItemType::FileChange
                | KnownItemType::Search
                | KnownItemType::WebSearch
                | KnownItemType::OtherTool
        )
    })
}

fn last_item_for_run<'a>(ordered_items: &[&'a Value], run_id: &str) -> Option<&'a Value> {
    ordered_items
        .iter()
        .rev()
        .copied()
        .find(|item| field(item, ITEM_RUN_ID_FIELD) == Some(run_id))
}

pub fn status_place_for(run: &Value, ordered_items: &[&Value]) -> StatusPlace {
    let Some(run_id) = field(run, RUN_ID_FIELD) else {
        return StatusPlace::AtEnd;
    };
    if let Some(user_id) = field(run, USER_MESSAGE_ID_FIELD)
        && ordered_items
            .iter()
            .any(|item| field(item, ITEM_ID_FIELD) == Some(user_id))
    {
        return StatusPlace::AfterItem(user_id.to_string());
    }
    let first_user = ordered_items.iter().find(|item| {
        field(item, ITEM_RUN_ID_FIELD) == Some(run_id)
            && field(item, ITEM_TYPE_FIELD) == Some(ITEM_TYPE_MESSAGE)
            && item
                .get(ITEM_BODY_FIELD)
                .and_then(|body| field(body, ITEM_ROLE_FIELD))
                == Some(ROLE_USER)
    });
    if let Some(item) = first_user
        && let Some(item_id) = field(item, ITEM_ID_FIELD)
    {
        return StatusPlace::AfterItem(item_id.to_string());
    }
    if let Some(item) = ordered_items
        .iter()
        .find(|item| field(item, ITEM_RUN_ID_FIELD) == Some(run_id))
        && let Some(item_id) = field(item, ITEM_ID_FIELD)
    {
        return StatusPlace::BeforeItem(item_id.to_string());
    }
    StatusPlace::AtEnd
}

pub fn thinking_row(run_id: &str, label: String) -> ToolRow {
    ToolRow {
        item_id: format!("{THINKING_ID_PREFIX}{run_id}"),
        run_id: Some(run_id.to_string()),
        kind: ToolRowKind::Thinking,
        icon: ToolRowKind::Thinking.icon(),
        label,
        state_mark: None,
        has_detail: false,
        time: None,
        text: None,
        changed_files: Vec::new(),
        item_status: None,
        thought: None,
        plan_open: false,
    }
}

pub fn interrupted_run_row(run: &Value) -> Option<ToolRow> {
    let run_id = field(run, RUN_ID_FIELD)?;
    Some(ToolRow {
        item_id: format!("{STOP_ID_PREFIX}{run_id}"),
        run_id: Some(run_id.to_string()),
        kind: ToolRowKind::InterruptedRun,
        icon: ToolRowKind::InterruptedRun.icon(),
        label: texts::interrupted_label(field(run, STOPPED_BY_FIELD)).to_string(),
        state_mark: None,
        has_detail: false,
        time: None,
        text: None,
        changed_files: Vec::new(),
        item_status: None,
        thought: None,
        plan_open: false,
    })
}

pub fn interrupted_runs(runs: &[Value]) -> Vec<&Value> {
    runs.iter()
        .filter(|run| field(run, STATUS_FIELD) == Some(STATUS_INTERRUPTED))
        .collect()
}

pub fn append_thinking_row(
    rows: &mut Vec<TimelineRow>,
    runs: &[Value],
    ordered_items: &[&Value],
    waiting_approval_runs: &HashSet<String>,
    declined_tool_rows: &HashSet<String>,
) {
    let Some(run) = active_work_run(runs) else {
        return;
    };
    let Some(run_id) = field(run, RUN_ID_FIELD) else {
        return;
    };
    let last_item = last_item_for_run(ordered_items, run_id);
    let waiting = waiting_approval_runs.contains(run_id);
    let declined = last_item.is_some_and(|item| {
        field(item, STATUS_FIELD) == Some(STATUS_DECLINED)
            || field(item, ITEM_ID_FIELD).is_some_and(|id| declined_tool_rows.contains(id))
    });
    if let Some(row) = thinking_row_for_state(run, last_item, waiting, declined, 0) {
        rows.push(Tool(row));
    }
}

pub fn refresh_status_labels(
    rows: &mut [TimelineRow],
    runs: &[Value],
    now_seconds: i64,
) -> Option<usize> {
    let mut changed = None;
    for (index, row) in rows.iter_mut().enumerate() {
        if update_status_row_label(row, runs, now_seconds) {
            changed = Some(index);
        }
    }
    changed
}

pub fn refresh_status_labels_at_indices(
    rows: &mut [TimelineRow],
    indices: &[usize],
    runs: &[Value],
    now_seconds: i64,
) -> (Option<usize>, usize) {
    let mut changed = None;
    let mut visited = 0usize;
    for &index in indices {
        let Some(row) = rows.get_mut(index) else {
            continue;
        };
        visited = visited.saturating_add(1);
        if update_status_row_label(row, runs, now_seconds) {
            changed = Some(index);
        }
    }
    (changed, visited)
}

fn update_status_row_label(row: &mut TimelineRow, runs: &[Value], now_seconds: i64) -> bool {
    let Tool(tool) = row else {
        return false;
    };
    if tool.kind != ToolRowKind::Status {
        return false;
    }
    let Some(run_id) = tool.item_id.strip_prefix(STATUS_ID_PREFIX) else {
        return false;
    };
    let Some(run) = runs
        .iter()
        .find(|run| field(run, RUN_ID_FIELD) == Some(run_id))
    else {
        return false;
    };
    let label = status_label_for(run_started_seconds(run), now_seconds);
    if tool.label != label {
        tool.label = label;
        return true;
    }
    false
}

pub fn refresh_thinking_labels(
    rows: &mut [TimelineRow],
    runs: &[Value],
    now_seconds: i64,
) -> Option<usize> {
    let mut changed = None;
    for (index, row) in rows.iter_mut().enumerate() {
        if update_thinking_row_label(row, runs, now_seconds) {
            changed = Some(index);
        }
    }
    changed
}

pub fn refresh_thinking_labels_at_indices(
    rows: &mut [TimelineRow],
    indices: &[usize],
    runs: &[Value],
    now_seconds: i64,
) -> (Option<usize>, usize) {
    let mut changed = None;
    let mut visited = 0usize;
    for &index in indices {
        let Some(row) = rows.get_mut(index) else {
            continue;
        };
        visited = visited.saturating_add(1);
        if update_thinking_row_label(row, runs, now_seconds) {
            changed = Some(index);
        }
    }
    (changed, visited)
}

fn update_thinking_row_label(row: &mut TimelineRow, runs: &[Value], now_seconds: i64) -> bool {
    let run_id = match row {
        Tool(tool) if tool.kind == ToolRowKind::Thinking => {
            tool.item_id.strip_prefix(THINKING_ID_PREFIX)
        }
        TimelineRow::Fold(fold) if fold.activity_note => Some(fold.run_id.as_str()),
        _ => None,
    };
    let Some(run_id) = run_id else {
        return false;
    };
    let Some(run) = runs
        .iter()
        .find(|run| field(run, RUN_ID_FIELD) == Some(run_id))
    else {
        return false;
    };
    let label = thinking_label(provider_state(run, now_seconds));
    apply_thinking_label(row, label)
}

pub fn apply_thinking_label(row: &mut TimelineRow, label: &str) -> bool {
    match row {
        Tool(tool) if tool.kind == ToolRowKind::Thinking && tool.label != label => {
            tool.label = label.to_string();
            true
        }
        TimelineRow::Fold(fold) if fold.activity_note && fold.label != label => {
            let old_label = std::mem::replace(&mut fold.label, label.to_string());
            fold.aria_label = match fold.aria_label.strip_prefix(&old_label) {
                Some(rest) => format!("{label}{rest}"),
                None => label.to_string(),
            };
            true
        }
        _ => false,
    }
}

fn field<'a>(value: &'a Value, name: &str) -> Option<&'a str> {
    value.get(name).and_then(Value::as_str)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn run(id: &str, ordinal: u64, status: &str, started: &str) -> Value {
        json!({
            "run_id": id,
            "ordinal": ordinal,
            "status": status,
            "started_at": started,
            "requested_at": started
        })
    }

    fn thinking_item(kind: &str, status: &str, body: Value) -> Value {
        json!({
            "item_id": "i1",
            "run_id": "r1",
            "ordinal": 1,
            "type": kind,
            "status": status,
            "body": body
        })
    }

    #[test]
    fn b21_status_row_takes_elapsed_time_as_a_value() {
        let active = run("r1", 1, "running", "2026-01-15T17:00:00Z");
        let row = status_row(&active, 1_768_496_412).expect("status row");
        assert_eq!(row.label, "Working for 12s");
        let missing = json!({"run_id": "r2", "ordinal": 2, "status": "running"});
        assert_eq!(
            status_label_for(run_started_seconds(&missing), 100),
            "Working for 0s"
        );
        assert_eq!(active_work_run(&[run("r1", 1, "completed", "t")]), None);
    }

    #[test]
    fn b21_h1_h2_h3_h4_h6_thinking_row_table() {
        let starting = run("r1", 1, "starting", "2026-01-15T17:00:00Z");
        let working = run("r1", 1, "running", "t");
        let ended = run("r1", 1, "completed", "t");
        let now = 1_768_496_402;
        let t = texts::THINKING_WORKING;
        let s = texts::THINKING_START;
        let cases = vec![
            ("start of turn", &starting, None, false, Some(s)),
            ("turn working", &working, None, false, Some(t)),
            ("turn ended", &ended, None, false, None),
            (
                "pending approval",
                &working,
                Some(thinking_item("command", "running", json!({"title": "cmd"}))),
                true,
                None,
            ),
            (
                "running thought with no text",
                &working,
                Some(thinking_item("reasoning", "running", json!({"text": ""}))),
                false,
                Some(t),
            ),
            (
                "running thought with text",
                &working,
                Some(thinking_item(
                    "reasoning",
                    "running",
                    json!({"text": "think"}),
                )),
                false,
                None,
            ),
            (
                "completed thought",
                &working,
                Some(thinking_item(
                    "reasoning",
                    "completed",
                    json!({"text": "think"}),
                )),
                false,
                None,
            ),
            (
                "failed thought",
                &working,
                Some(thinking_item(
                    "reasoning",
                    "failed",
                    json!({"text": "think"}),
                )),
                false,
                Some(t),
            ),
            (
                "running call",
                &working,
                Some(thinking_item("command", "running", json!({"title": "cmd"}))),
                false,
                None,
            ),
            (
                "completed call",
                &working,
                Some(thinking_item(
                    "command",
                    "completed",
                    json!({"title": "cmd"}),
                )),
                false,
                None,
            ),
            (
                "failed call",
                &working,
                Some(thinking_item("command", "failed", json!({"title": "cmd"}))),
                false,
                Some(t),
            ),
            (
                "stopped call",
                &working,
                Some(thinking_item(
                    "command",
                    "interrupted",
                    json!({"title": "cmd"}),
                )),
                false,
                Some(t),
            ),
            (
                "declined call",
                &working,
                Some(thinking_item(
                    "approval_request",
                    "cancelled",
                    json!({"request_id": "req-1"}),
                )),
                false,
                Some(t),
            ),
            (
                "streaming answer",
                &working,
                Some(thinking_item(
                    "message",
                    "running",
                    json!({"role": "assistant", "text": "part"}),
                )),
                false,
                None,
            ),
            (
                "finished answer",
                &working,
                Some(thinking_item(
                    "message",
                    "completed",
                    json!({"role": "assistant", "text": "part"}),
                )),
                false,
                Some(t),
            ),
            (
                "waiting approval item",
                &working,
                Some(thinking_item(
                    "approval_request",
                    "waiting",
                    json!({"request_id": "req-1"}),
                )),
                false,
                None,
            ),
        ];
        for (name, run_value, last, waiting, expected) in cases {
            let row = thinking_row_for(run_value, last.as_ref(), waiting, now);
            assert_eq!(
                row.as_ref().map(|row| row.label.as_str()),
                expected,
                "{name}"
            );
            if let Some(row) = row {
                assert_eq!(row.kind, ToolRowKind::Thinking, "{name}");
            }
        }
    }

    #[test]
    fn b21_h7_start_label_waits_one_second() {
        let base = 1_768_496_400;
        let starting = run("r1", 1, "starting", "2026-01-15T17:00:00Z");
        let running = run("r1", 1, "running", "2026-01-15T17:00:00Z");
        let label =
            |run: &Value, now: i64| thinking_row_for(run, None, false, now).map(|row| row.label);
        assert_eq!(
            label(&starting, base).as_deref(),
            Some(texts::THINKING_WORKING)
        );
        assert_eq!(
            label(&running, base).as_deref(),
            Some(texts::THINKING_WORKING)
        );
        assert_eq!(
            label(&starting, base + 1).as_deref(),
            Some(texts::THINKING_START)
        );
        assert_eq!(
            label(&starting, base + 3).as_deref(),
            Some(texts::THINKING_START)
        );
    }

    #[test]
    fn h5_status_place_stays_after_the_starting_message() {
        let run_with_id = json!({"run_id": "r1", "ordinal": 1, "status": "running",
            "user_message_id": "u1"});
        let items = [
            json!({"item_id": "u1", "run_id": "r1", "ordinal": 1, "type": "message",
                "status": "completed", "body": {"role": "user", "text": "start"}}),
            json!({"item_id": "u2", "run_id": "r1", "ordinal": 2, "type": "message",
                "status": "completed", "body": {"role": "user", "text": "steer"}}),
        ];
        let refs: Vec<&Value> = items.iter().collect();
        assert_eq!(
            status_place_for(&run_with_id, &refs),
            StatusPlace::AfterItem("u1".to_string())
        );
        let run_without_id = json!({"run_id": "r1", "ordinal": 1, "status": "running"});
        assert_eq!(
            status_place_for(&run_without_id, &refs),
            StatusPlace::AfterItem("u1".to_string())
        );
        let no_user = [json!({"item_id": "c1", "run_id": "r1", "ordinal": 1,
            "type": "command", "status": "running", "body": {"title": "cmd"}})];
        let no_user_refs: Vec<&Value> = no_user.iter().collect();
        assert_eq!(
            status_place_for(&run_without_id, &no_user_refs),
            StatusPlace::BeforeItem("c1".to_string())
        );
        assert_eq!(status_place_for(&run_without_id, &[]), StatusPlace::AtEnd);
    }

    #[test]
    fn b64_interrupted_run_row_names_the_person_stop() {
        let stopped =
            json!({"run_id": "r1", "ordinal": 1, "status": "interrupted", "stopped_by": "person"});
        let row = interrupted_run_row(&stopped).expect("interrupted row");
        assert_eq!(row.kind, ToolRowKind::InterruptedRun);
        assert_eq!(row.label, texts::STOPPED_BY_PERSON);
        assert_eq!(row.item_id, "run-stop:r1");
        assert_eq!(interrupted_runs(&[stopped]).len(), 1);
    }

    #[test]
    fn b76_b78_append_thinking_row_allows_declined_completed_or_declined_call() {
        let working = run("r1", 1, "running", "t");
        let cases = [
            ("completed", HashSet::from(["i1".to_string()])),
            ("declined", HashSet::new()),
        ];
        for (status, declined) in cases {
            let item = thinking_item("command", status, json!({"title": "cmd"}));
            let refs = [&item];
            let mut rows = Vec::new();
            append_thinking_row(
                &mut rows,
                std::slice::from_ref(&working),
                &refs,
                &HashSet::new(),
                &declined,
            );
            assert_eq!(rows.len(), 1, "{status}");
            assert!(
                matches!(&rows[0], Tool(tool) if tool.kind == ToolRowKind::Thinking),
                "{status}"
            );
        }
    }
}
