//! Pure status row, thinking row and interrupted run row of spec 11 B21 and B64.

use std::collections::HashSet;
use std::time::Duration;

use jiff::Timestamp;
use serde_json::Value;

use crate::timeline_rows::{
    RUN_STATUS_PREPARING, RUN_STATUS_RUNNING, RUN_STATUS_STARTING, TimelineRow,
};
use crate::timeline_rows::{TimelineRow::Assistant, TimelineRow::Tool};
use crate::tool_row_texts as texts;
use crate::tool_rows::{ToolRow, ToolRowKind, ToolStateMark};

pub const RUN_STATUS_TICK: Duration = Duration::from_secs(1);
pub const STATUS_ID_PREFIX: &str = "run-status:";
pub const THINKING_ID_PREFIX: &str = "run-thinking:";
pub const STOP_ID_PREFIX: &str = "run-stop:";
const RUN_ID_FIELD: &str = "run_id";
const ORDINAL_FIELD: &str = "ordinal";
const STATUS_FIELD: &str = "status";
const STARTED_AT_FIELD: &str = "started_at";
const REQUESTED_AT_FIELD: &str = "requested_at";
const STOPPED_BY_FIELD: &str = "stopped_by";
const ITEM_RUN_ID_FIELD: &str = "run_id";
const ITEM_TYPE_FIELD: &str = "type";
const ITEM_BODY_FIELD: &str = "body";
const ITEM_TEXT_FIELD: &str = "text";
const ITEM_ROLE_FIELD: &str = "role";
const ITEM_TYPE_MESSAGE: &str = "message";
const ITEM_TYPE_REASONING: &str = "reasoning";
const ROLE_ASSISTANT: &str = "assistant";
const RUN_STATUS_INTERRUPTED: &str = "interrupted";
const WORK_STATUSES: [&str; 3] = [
    RUN_STATUS_PREPARING,
    RUN_STATUS_STARTING,
    RUN_STATUS_RUNNING,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderState {
    Start,
    Wait,
    Quiet,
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
    })
}

pub fn provider_state(run: &Value, waiting_approval: bool) -> ProviderState {
    match field(run, STATUS_FIELD) {
        Some(RUN_STATUS_PREPARING) | Some(RUN_STATUS_STARTING) => ProviderState::Start,
        _ if waiting_approval => ProviderState::Wait,
        _ => ProviderState::Quiet,
    }
}

pub fn thinking_label(state: ProviderState, last_line: Option<&str>) -> String {
    match state {
        ProviderState::Start => texts::THINKING_START.to_string(),
        ProviderState::Wait => texts::THINKING_WAIT.to_string(),
        ProviderState::Quiet => last_line
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| texts::THINKING_FALLBACK.to_string()),
    }
}

pub fn last_activity_line(items: &[&Value], run_id: &str) -> Option<String> {
    for item in items.iter().rev() {
        if field(item, ITEM_RUN_ID_FIELD) != Some(run_id) {
            continue;
        }
        let item_type = field(item, ITEM_TYPE_FIELD).unwrap_or("");
        let Some(body) = item.get(ITEM_BODY_FIELD) else {
            continue;
        };
        let is_text = item_type == ITEM_TYPE_REASONING
            || (item_type == ITEM_TYPE_MESSAGE
                && field(body, ITEM_ROLE_FIELD) == Some(ROLE_ASSISTANT));
        if !is_text {
            continue;
        }
        let Some(text) = field(body, ITEM_TEXT_FIELD) else {
            continue;
        };
        if let Some(line) = text
            .lines()
            .rev()
            .map(str::trim)
            .find(|line| !line.is_empty())
        {
            return Some(line.to_string());
        }
    }
    None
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
    })
}

pub fn interrupted_runs(runs: &[Value]) -> Vec<&Value> {
    runs.iter()
        .filter(|run| field(run, STATUS_FIELD) == Some(RUN_STATUS_INTERRUPTED))
        .collect()
}

pub fn append_active_run_rows(
    rows: &mut Vec<TimelineRow>,
    runs: &[Value],
    ordered_items: &[&Value],
    waiting_approval_runs: &HashSet<String>,
) {
    let Some(run) = active_work_run(runs) else {
        return;
    };
    let Some(run_id) = field(run, RUN_ID_FIELD) else {
        return;
    };
    let has_active_tool = rows.iter().any(|row| match row {
        Tool(tool) => {
            tool.run_id.as_deref() == Some(run_id)
                && tool.kind.is_tool_activity()
                && tool.state_mark == Some(ToolStateMark::Running)
        }
        _ => false,
    });
    let has_streaming_reply = rows.iter().any(|row| match row {
        Assistant(message) => message.streaming && message.run_id.as_deref() == Some(run_id),
        _ => false,
    });
    if !has_active_tool && !has_streaming_reply {
        let waiting = waiting_approval_runs.contains(run_id);
        let state = provider_state(run, waiting);
        let last_line = last_activity_line(ordered_items, run_id);
        rows.push(Tool(thinking_row(
            run_id,
            thinking_label(state, last_line.as_deref()),
        )));
    }
    if let Some(row) = status_row(run, run_started_seconds(run).unwrap_or(0)) {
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
        let Tool(tool) = row else {
            continue;
        };
        if tool.kind != ToolRowKind::Status {
            continue;
        }
        let Some(run_id) = tool.item_id.strip_prefix(STATUS_ID_PREFIX) else {
            continue;
        };
        let Some(run) = runs
            .iter()
            .find(|run| field(run, RUN_ID_FIELD) == Some(run_id))
        else {
            continue;
        };
        let label = status_label_for(run_started_seconds(run), now_seconds);
        if tool.label != label {
            tool.label = label;
            changed = Some(index);
        }
    }
    changed
}

fn field<'a>(value: &'a Value, name: &str) -> Option<&'a str> {
    value.get(name).and_then(Value::as_str)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tool_rows::ToolRow;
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
    fn b21_thinking_label_prefers_provider_state_over_last_line_and_fallback() {
        assert_eq!(
            thinking_label(ProviderState::Start, Some("last line")),
            texts::THINKING_START
        );
        assert_eq!(
            thinking_label(ProviderState::Wait, Some("last line")),
            texts::THINKING_WAIT
        );
        assert_eq!(
            thinking_label(ProviderState::Quiet, Some("  last line  ")),
            "last line"
        );
        assert_eq!(
            thinking_label(ProviderState::Quiet, Some("   ")),
            texts::THINKING_FALLBACK
        );
        assert_eq!(
            thinking_label(ProviderState::Quiet, None),
            texts::THINKING_FALLBACK
        );
    }

    #[test]
    fn b21_one_status_row_and_thinking_only_without_tool_or_streaming_reply() {
        let runs = vec![run("r1", 1, "running", "2026-01-15T17:00:00Z")];
        let items = vec![json!({
            "item_id": "m1", "run_id": "r1", "ordinal": 1, "type": "message",
            "status": "completed",
            "body": {"role": "assistant", "text": "first\nlast thought"}
        })];
        let refs: Vec<&Value> = items.iter().collect();
        let mut rows = Vec::new();
        append_active_run_rows(&mut rows, &runs, &refs, &HashSet::new());
        let kinds: Vec<ToolRowKind> = rows
            .iter()
            .filter_map(|row| match row {
                Tool(tool) => Some(tool.kind),
                _ => None,
            })
            .collect();
        assert_eq!(kinds, vec![ToolRowKind::Thinking, ToolRowKind::Status]);
        let thinking = rows.first().and_then(|row| match row {
            Tool(tool) => Some(tool),
            _ => None,
        });
        assert_eq!(
            thinking.map(|tool| tool.label.as_str()),
            Some("last thought")
        );
        let mut with_tool = vec![TimelineRow::Tool(ToolRow {
            item_id: "c1".to_string(),
            run_id: Some("r1".to_string()),
            kind: ToolRowKind::Command,
            icon: texts::ICON_COMMAND,
            label: "cmd".to_string(),
            state_mark: Some(ToolStateMark::Running),
            has_detail: false,
            time: None,
            text: None,
        })];
        append_active_run_rows(&mut with_tool, &runs, &refs, &HashSet::new());
        assert_eq!(with_tool.len(), 2);
        assert!(matches!(&with_tool[1], Tool(tool) if tool.kind == ToolRowKind::Status));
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
}
