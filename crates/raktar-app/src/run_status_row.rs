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

/// Precomputed facts of the active run used to refresh labels in constant time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveRunFacts {
    pub run_id: String,
    pub started_seconds: Option<i64>,
    pub starting: bool,
}

impl ActiveRunFacts {
    pub fn from_runs(runs: &[Value]) -> Option<Self> {
        let run = active_work_run(runs)?;
        let run_id = field(run, RUN_ID_FIELD)?.to_string();
        let starting = matches!(
            field(run, STATUS_FIELD),
            Some(STATUS_PREPARING) | Some(STATUS_STARTING)
        );
        Some(Self {
            run_id,
            started_seconds: run_started_seconds(run),
            starting,
        })
    }

    pub fn status_label(&self, now_seconds: i64) -> String {
        status_label_for(self.started_seconds, now_seconds)
    }

    pub fn thinking_label(&self, now_seconds: i64) -> &'static str {
        let age = self
            .started_seconds
            .map(|start| now_seconds.saturating_sub(start).max(0))
            .unwrap_or(0);
        let state = if self.starting && age >= START_WAIT_SECONDS {
            ProviderState::Start
        } else {
            ProviderState::Working
        };
        thinking_label(state)
    }
}

pub fn refresh_status_labels_with_active(
    rows: &mut [TimelineRow],
    indices: &[usize],
    active: &ActiveRunFacts,
    now_seconds: i64,
) -> (Option<usize>, usize) {
    let mut changed = None;
    let mut visited = 0usize;
    let label = active.status_label(now_seconds);
    for &index in indices {
        let Some(row) = rows.get_mut(index) else {
            continue;
        };
        visited = visited.saturating_add(1);
        if let Tool(tool) = row
            && tool.kind == ToolRowKind::Status
            && tool.item_id.strip_prefix(STATUS_ID_PREFIX) == Some(active.run_id.as_str())
            && tool.label != label
        {
            tool.label = label.clone();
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

pub fn refresh_thinking_labels_with_active(
    rows: &mut [TimelineRow],
    indices: &[usize],
    active: &ActiveRunFacts,
    now_seconds: i64,
) -> (Option<usize>, usize) {
    let mut changed = None;
    let mut visited = 0usize;
    let label = active.thinking_label(now_seconds);
    for &index in indices {
        let Some(row) = rows.get_mut(index) else {
            continue;
        };
        visited = visited.saturating_add(1);
        if row_thinking_run_id(row) == Some(active.run_id.as_str())
            && apply_thinking_label(row, label)
        {
            changed = Some(index);
        }
    }
    (changed, visited)
}

fn row_thinking_run_id(row: &TimelineRow) -> Option<&str> {
    match row {
        Tool(tool) if tool.kind == ToolRowKind::Thinking => {
            tool.item_id.strip_prefix(THINKING_ID_PREFIX)
        }
        TimelineRow::Fold(fold) if fold.activity_note => Some(fold.run_id.as_str()),
        _ => None,
    }
}

fn update_thinking_row_label(row: &mut TimelineRow, runs: &[Value], now_seconds: i64) -> bool {
    let Some(run_id) = row_thinking_run_id(row) else {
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
#[path = "run_status_row_tests.rs"]
mod tests;
