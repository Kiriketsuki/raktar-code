//! Pure tool rows, notice rows and their labels of spec 11 B14 to B17, B22, B63, B66 and B67.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use serde_json::Value;

use crate::control_pictures::control_pictures;
pub(crate) use crate::item_kinds::{KnownItemType, log_unknown_item_types};
use crate::plan_row::plan_summary;
use crate::thought_label::thought_label;
use crate::thread_status::{
    STATUS_CANCELLED, STATUS_COMPLETED, STATUS_FAILED, STATUS_INTERRUPTED, STATUS_PENDING,
    STATUS_RUNNING, STATUS_WAITING,
};
pub use crate::tool_row_detail::DetailSection;
pub(crate) use crate::tool_row_detail::{ToolDetail, ToolDetailCache, sync_tool_details};
use crate::tool_row_texts as texts;

pub const LABEL_MAX_CHARS: usize = 300;
const ITEM_ID_FIELD: &str = "item_id";
const RUN_ID_FIELD: &str = "run_id";
const TYPE_FIELD: &str = "type";
const STATUS_FIELD: &str = "status";
const BODY_FIELD: &str = "body";
const TITLE_FIELD: &str = "title";
const INPUT_FIELD: &str = "input";
const OUTPUT_FIELD: &str = "output";
const TEXT_FIELD: &str = "text";
const CHANGED_FILES_FIELD: &str = "changed_files";
const CREATED_AT_FIELD: &str = "created_at";
const COMPLETED_AT_FIELD: &str = "completed_at";
const UPDATED_AT_FIELD: &str = "updated_at";
const ORDINAL_FIELD: &str = "ordinal";
const TAG_FIELD: &str = "tag";
const MESSAGE_FIELD: &str = "message";
const REQUEST_ID_FIELD: &str = "request_id";
const TOOL_ITEM_ID_FIELD: &str = "tool_item_id";
const APPROVAL_DECISION_FIELD: &str = "approval_decision";
const DECISION_APPROVE: &str = "approve";
const DECISION_DECLINE: &str = "decline";
const STATUS_DECLINED: &str = "declined";
const ITEM_TYPE_APPROVAL_REQUEST: &str = "approval_request";
const PLAN_ENDED_STATUSES: [&str; 4] = [
    STATUS_COMPLETED,
    STATUS_FAILED,
    STATUS_CANCELLED,
    STATUS_INTERRUPTED,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolRowKind {
    Command,
    FileRead,
    FileChange,
    Search,
    WebSearch,
    OtherTool,
    Reasoning,
    Error,
    Notice,
    Plan,
    Status,
    Thinking,
    InterruptedRun,
}

impl ToolRowKind {
    pub const fn icon(self) -> &'static str {
        match self {
            Self::Command => texts::ICON_COMMAND,
            Self::FileRead => texts::ICON_FILE_READ,
            Self::FileChange => texts::ICON_FILE_CHANGE,
            Self::Search => texts::ICON_SEARCH,
            Self::WebSearch => texts::ICON_WEB_SEARCH,
            Self::OtherTool => texts::ICON_OTHER_TOOL,
            Self::Reasoning => texts::ICON_REASONING,
            Self::Error => texts::ICON_ERROR,
            Self::Notice => texts::ICON_WARNING,
            Self::Plan => texts::ICON_PLAN,
            Self::Status => texts::ICON_STATUS,
            Self::Thinking => texts::ICON_THINKING,
            Self::InterruptedRun => texts::ICON_STOP,
        }
    }

    pub const fn fallback_label(self) -> &'static str {
        match self {
            Self::Command => texts::KIND_COMMAND,
            Self::FileRead => texts::KIND_FILE_READ,
            Self::FileChange => texts::KIND_FILE_CHANGE,
            Self::Search => texts::KIND_SEARCH,
            Self::WebSearch => texts::KIND_WEB_SEARCH,
            Self::OtherTool => texts::KIND_OTHER_TOOL,
            Self::Reasoning => texts::KIND_REASONING,
            Self::Error => texts::KIND_ERROR,
            Self::Notice => texts::KIND_NOTICE,
            Self::Plan => texts::KIND_PLAN,
            Self::Status => texts::KIND_STATUS,
            Self::Thinking => texts::KIND_THINKING,
            Self::InterruptedRun => texts::KIND_INTERRUPTED_RUN,
        }
    }

    pub const fn is_tool_activity(self) -> bool {
        matches!(
            self,
            Self::Command
                | Self::FileRead
                | Self::FileChange
                | Self::Search
                | Self::WebSearch
                | Self::OtherTool
                | Self::Reasoning
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolStateMark {
    Running,
    Waiting,
    Failed,
    Stopped,
    Declined,
}

impl ToolStateMark {
    pub const fn word(self) -> &'static str {
        match self {
            Self::Running => texts::STATE_RUNNING,
            Self::Waiting => texts::STATE_WAITING,
            Self::Failed => texts::STATE_FAILED,
            Self::Stopped => texts::STATE_STOPPED,
            Self::Declined => texts::STATE_DECLINED,
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct ToolRow {
    pub item_id: String,
    pub run_id: Option<String>,
    pub kind: ToolRowKind,
    pub icon: &'static str,
    pub label: String,
    pub state_mark: Option<ToolStateMark>,
    pub has_detail: bool,
    pub time: Option<String>,
    pub text: Option<Arc<str>>,
    pub changed_files: Vec<String>,
    pub item_status: Option<String>,
    pub thought: Option<String>,
    /// A plan with an open step whose item is not yet ended. Spec 11 B19 keeps
    /// such a row visible below the final message of an ended run.
    pub plan_open: bool,
}

impl ToolRow {
    pub fn display_label(&self, open: bool) -> String {
        if self.kind == ToolRowKind::Reasoning && open {
            texts::KIND_REASONING.to_string()
        } else {
            self.label.clone()
        }
    }
}

// Paths and agent text stay out of Debug output.
impl std::fmt::Debug for ToolRow {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ToolRow")
            .field("item_id", &self.item_id)
            .field("run_id", &self.run_id)
            .field("kind", &self.kind)
            .field("state_mark", &self.state_mark)
            .field("has_detail", &self.has_detail)
            .field("has_text", &self.text.is_some())
            .field("changed_files_count", &self.changed_files.len())
            .field("item_status", &self.item_status)
            .field("has_thought", &self.thought.is_some())
            .field("plan_open", &self.plan_open)
            .finish()
    }
}

pub(crate) struct ApprovalWaits {
    pub(crate) runs: HashSet<String>,
    pub(crate) tool_rows: HashSet<String>,
    pub(crate) declined_tool_rows: HashSet<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct DecisionOrder {
    answered_at: Option<jiff::Timestamp>,
    ordinal: u64,
}

pub(crate) fn approval_waits(items: &[&Value], pending_requests: &[Value]) -> ApprovalWaits {
    let pending: HashSet<&str> = pending_requests
        .iter()
        .filter_map(|value| text_field(value, REQUEST_ID_FIELD))
        .collect();
    let mut waits = ApprovalWaits {
        runs: HashSet::new(),
        tool_rows: HashSet::new(),
        declined_tool_rows: HashSet::new(),
    };
    let mut fallback_runs = Vec::new();
    let mut latest_decisions: HashMap<&str, (DecisionOrder, bool)> = HashMap::new();
    for item in items.iter().copied() {
        collect_approval_item(
            item,
            &pending,
            &mut waits,
            &mut fallback_runs,
            &mut latest_decisions,
        );
    }
    for (id, (_, declined)) in latest_decisions {
        if declined {
            waits.declined_tool_rows.insert(id.to_string());
        }
    }
    for run_id in &fallback_runs {
        if let Some(item_id) = newest_running_tool_id(items, run_id, &waits) {
            waits.tool_rows.insert(item_id.to_string());
        }
    }
    waits
}

fn collect_approval_item<'a>(
    item: &'a Value,
    pending: &HashSet<&str>,
    waits: &mut ApprovalWaits,
    fallback_runs: &mut Vec<String>,
    latest_decisions: &mut HashMap<&'a str, (DecisionOrder, bool)>,
) {
    if text_field(item, TYPE_FIELD) != Some(ITEM_TYPE_APPROVAL_REQUEST) {
        return;
    }
    let Some(body) = item.get(BODY_FIELD) else {
        return;
    };
    let tool_item_id = non_empty_text_field(body, TOOL_ITEM_ID_FIELD);
    if text_field(item, STATUS_FIELD) == Some(STATUS_WAITING)
        && let Some(request_id) = text_field(body, REQUEST_ID_FIELD)
        && pending.contains(request_id)
        && let Some(run_id) = text_field(item, RUN_ID_FIELD)
    {
        waits.runs.insert(run_id.to_string());
        match tool_item_id {
            Some(id) => {
                waits.tool_rows.insert(id.to_string());
            }
            None => {
                fallback_runs.push(run_id.to_string());
            }
        }
    }
    record_decision(item, body, tool_item_id, latest_decisions);
}

fn record_decision<'a>(
    item: &'a Value,
    body: &'a Value,
    tool_item_id: Option<&'a str>,
    latest_decisions: &mut HashMap<&'a str, (DecisionOrder, bool)>,
) {
    let Some(id) = tool_item_id else {
        return;
    };
    let declined = match text_field(body, APPROVAL_DECISION_FIELD) {
        Some(DECISION_DECLINE) => true,
        Some(DECISION_APPROVE) => false,
        _ => return,
    };
    let order = decision_order(item, body);
    let replace = latest_decisions
        .get(id)
        .is_none_or(|(current, _)| order >= *current);
    if replace {
        latest_decisions.insert(id, (order, declined));
    }
}

fn parse_timestamp(value: &Value, field: &str) -> Option<jiff::Timestamp> {
    non_empty_text_field(value, field)?
        .parse::<jiff::Timestamp>()
        .ok()
}

fn decision_order(item: &Value, body: &Value) -> DecisionOrder {
    let answered_at = parse_timestamp(body, COMPLETED_AT_FIELD)
        .or_else(|| parse_timestamp(item, UPDATED_AT_FIELD));
    let ordinal = item.get(ORDINAL_FIELD).and_then(Value::as_u64).unwrap_or(0);
    DecisionOrder {
        answered_at,
        ordinal,
    }
}

fn newest_running_tool_id<'a>(
    items: &[&'a Value],
    run_id: &str,
    waits: &ApprovalWaits,
) -> Option<&'a str> {
    items
        .iter()
        .copied()
        .filter(|item| text_field(item, RUN_ID_FIELD) == Some(run_id))
        .filter(|item| text_field(item, STATUS_FIELD) == Some(STATUS_RUNNING))
        .filter(|item| is_tool_activity_item(item))
        .filter(|item| {
            text_field(item, ITEM_ID_FIELD).is_some_and(|id| {
                !waits.tool_rows.contains(id) && !waits.declined_tool_rows.contains(id)
            })
        })
        .max_by_key(|item| item.get(ORDINAL_FIELD).and_then(Value::as_u64).unwrap_or(0))
        .and_then(|item| text_field(item, ITEM_ID_FIELD))
}

fn is_tool_activity_item(item: &Value) -> bool {
    text_field(item, TYPE_FIELD)
        .and_then(KnownItemType::from_wire)
        .is_some_and(|kind| {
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

pub(crate) fn tool_row_from_item(
    item: &Value,
    kind: KnownItemType,
    waiting_for_approval: bool,
    declined: bool,
) -> Option<ToolRow> {
    let item_id = text_field(item, ITEM_ID_FIELD)?;
    let body = item.get(BODY_FIELD)?;
    let status = text_field(item, STATUS_FIELD).unwrap_or("");
    let run_id = text_field(item, RUN_ID_FIELD).map(str::to_string);
    let time = text_field(body, CREATED_AT_FIELD).map(str::to_string);
    let row = match kind {
        KnownItemType::Reasoning => reasoning_row(body, item_id, run_id, status, time),
        KnownItemType::Error => error_row(body, item_id, run_id, status, time),
        KnownItemType::Notice => notice_row(body, item_id, run_id, time),
        KnownItemType::Plan => plan_row_item(item, item_id, run_id, status, time)?,
        KnownItemType::Command
        | KnownItemType::FileRead
        | KnownItemType::FileChange
        | KnownItemType::Search
        | KnownItemType::WebSearch
        | KnownItemType::OtherTool => {
            let row_kind = match kind {
                KnownItemType::Command => ToolRowKind::Command,
                KnownItemType::FileRead => ToolRowKind::FileRead,
                KnownItemType::FileChange => ToolRowKind::FileChange,
                KnownItemType::Search => ToolRowKind::Search,
                KnownItemType::WebSearch => ToolRowKind::WebSearch,
                _ => ToolRowKind::OtherTool,
            };
            tool_activity_row(
                body,
                item_id,
                run_id,
                row_kind,
                status,
                waiting_for_approval,
                declined,
                time,
            )
        }
        _ => return None,
    };
    Some(row)
}

fn reasoning_row(
    body: &Value,
    item_id: &str,
    run_id: Option<String>,
    status: &str,
    time: Option<String>,
) -> ToolRow {
    let raw = text_field(body, TEXT_FIELD).filter(|text| !text.is_empty());
    let has_text = raw.is_some();
    ToolRow {
        item_id: item_id.to_string(),
        run_id,
        kind: ToolRowKind::Reasoning,
        icon: ToolRowKind::Reasoning.icon(),
        label: texts::KIND_REASONING.to_string(),
        state_mark: tool_state_mark(status, false, false),
        has_detail: has_text,
        time,
        text: None,
        changed_files: Vec::new(),
        item_status: Some(status.to_string()),
        thought: raw.map(thought_label),
        plan_open: false,
    }
}

fn error_row(
    body: &Value,
    item_id: &str,
    run_id: Option<String>,
    status: &str,
    time: Option<String>,
) -> ToolRow {
    let tag = text_field(body, TAG_FIELD).unwrap_or("");
    let message = text_field(body, MESSAGE_FIELD).unwrap_or("");
    ToolRow {
        item_id: item_id.to_string(),
        run_id,
        kind: ToolRowKind::Error,
        icon: ToolRowKind::Error.icon(),
        label: texts::error_label(tag).to_string(),
        state_mark: tool_state_mark(status, false, false),
        has_detail: false,
        time,
        text: (!message.is_empty()).then(|| Arc::from(message)),
        changed_files: Vec::new(),
        item_status: Some(status.to_string()),
        thought: None,
        plan_open: false,
    }
}

fn notice_row(
    body: &Value,
    item_id: &str,
    run_id: Option<String>,
    time: Option<String>,
) -> ToolRow {
    let text = text_field(body, TEXT_FIELD).unwrap_or("");
    ToolRow {
        item_id: item_id.to_string(),
        run_id,
        kind: ToolRowKind::Notice,
        icon: ToolRowKind::Notice.icon(),
        label: texts::KIND_NOTICE.to_string(),
        state_mark: None,
        has_detail: false,
        time,
        text: (!text.is_empty()).then(|| Arc::from(text)),
        changed_files: Vec::new(),
        item_status: None,
        thought: None,
        plan_open: false,
    }
}

fn plan_row_item(
    item: &Value,
    item_id: &str,
    run_id: Option<String>,
    status: &str,
    time: Option<String>,
) -> Option<ToolRow> {
    let summary = plan_summary(item)?;
    let plan_open = summary.done < summary.total && !PLAN_ENDED_STATUSES.contains(&status);
    Some(ToolRow {
        item_id: item_id.to_string(),
        run_id,
        kind: ToolRowKind::Plan,
        icon: ToolRowKind::Plan.icon(),
        label: cut_label(single_line_label(&texts::plan_label(
            summary.done,
            summary.total,
            summary.current.as_deref(),
        ))),
        state_mark: None,
        has_detail: true,
        time,
        text: None,
        changed_files: Vec::new(),
        item_status: None,
        thought: None,
        plan_open,
    })
}

#[allow(clippy::too_many_arguments)]
fn tool_activity_row(
    body: &Value,
    item_id: &str,
    run_id: Option<String>,
    kind: ToolRowKind,
    status: &str,
    waiting_for_approval: bool,
    declined: bool,
    time: Option<String>,
) -> ToolRow {
    let label = label_from_title(text_field(body, TITLE_FIELD), kind.fallback_label(), kind);
    let changed_files = if kind == ToolRowKind::FileChange {
        changed_file_values(body)
    } else {
        Vec::new()
    };
    ToolRow {
        item_id: item_id.to_string(),
        run_id,
        kind,
        icon: kind.icon(),
        label,
        state_mark: tool_state_mark(status, waiting_for_approval, declined),
        has_detail: has_tool_detail(body, !changed_files.is_empty()),
        time,
        text: None,
        changed_files,
        item_status: Some(status.to_string()),
        thought: None,
        plan_open: false,
    }
}

fn changed_file_values(body: &Value) -> Vec<String> {
    body.get(CHANGED_FILES_FIELD)
        .and_then(Value::as_array)
        .map(|files| {
            files
                .iter()
                .filter_map(Value::as_str)
                .filter(|path| !path.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn tool_state_mark(
    status: &str,
    waiting_for_approval: bool,
    declined: bool,
) -> Option<ToolStateMark> {
    if waiting_for_approval && matches!(status, STATUS_RUNNING | STATUS_PENDING | STATUS_WAITING) {
        return Some(ToolStateMark::Waiting);
    }
    if declined || status == STATUS_DECLINED {
        return Some(ToolStateMark::Declined);
    }
    match status {
        STATUS_RUNNING => Some(ToolStateMark::Running),
        STATUS_PENDING | STATUS_WAITING => Some(ToolStateMark::Waiting),
        STATUS_FAILED => Some(ToolStateMark::Failed),
        STATUS_INTERRUPTED | STATUS_CANCELLED => Some(ToolStateMark::Stopped),
        _ => None,
    }
}

fn has_tool_detail(body: &Value, has_changed_files: bool) -> bool {
    has_changed_files
        || text_field(body, INPUT_FIELD).is_some_and(|text| !text.is_empty())
        || text_field(body, OUTPUT_FIELD).is_some_and(|text| !text.is_empty())
}

fn label_from_title(title: Option<&str>, fallback: &str, kind: ToolRowKind) -> String {
    let label = title.map(|text| {
        if kind == ToolRowKind::Command {
            command_label(text)
        } else {
            single_line_label(text)
        }
    });
    match label {
        Some(label) if !label.is_empty() => cut_label(label),
        _ => fallback.to_string(),
    }
}

pub(crate) fn cut_label(label: String) -> String {
    if label.chars().count() <= LABEL_MAX_CHARS {
        return label;
    }
    let mut cut: String = label.chars().take(LABEL_MAX_CHARS - 1).collect();
    cut.push('…');
    cut
}

pub(crate) fn single_line_label(text: &str) -> String {
    text.chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect::<String>()
        .trim()
        .to_string()
}

fn command_label(text: &str) -> String {
    let flattened: String = text
        .chars()
        .map(|ch| {
            if matches!(ch, '\t' | '\n' | '\r') {
                ' '
            } else {
                ch
            }
        })
        .collect();
    control_pictures(&flattened).trim().to_string()
}

fn text_field<'a>(value: &'a Value, field: &str) -> Option<&'a str> {
    value.get(field).and_then(Value::as_str)
}

fn non_empty_text_field<'a>(value: &'a Value, field: &str) -> Option<&'a str> {
    text_field(value, field).filter(|text| !text.is_empty())
}

#[cfg(test)]
#[path = "tool_rows_tests.rs"]
mod tests;
