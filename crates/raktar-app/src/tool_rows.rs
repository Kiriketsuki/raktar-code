//! Pure tool rows, notice rows and detail of spec 11 B14 to B17, B22, B63, B66 and B67.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;
use std::sync::Mutex;

use serde_json::Value;

use crate::control_pictures::control_pictures;
use crate::plan_row::{plan_detail, plan_summary};
use crate::route_view::ItemOverrides;
use crate::timeline_rows::TimelineRow;
use crate::tool_row_texts as texts;

pub const MAX_DETAIL_BYTES: usize = 262_144;
pub const LABEL_MAX_CHARS: usize = 300;
const UNKNOWN_ITEM_TYPE: &str = "unknown";
const UNKNOWN_TIMELINE_ITEM_LOG_EVENT: &str = "unknown_timeline_item";
const ITEM_ID_FIELD: &str = "item_id";
const RUN_ID_FIELD: &str = "run_id";
const TYPE_FIELD: &str = "type";
const STATUS_FIELD: &str = "status";
const BODY_FIELD: &str = "body";
const TITLE_FIELD: &str = "title";
const INPUT_FIELD: &str = "input";
const OUTPUT_FIELD: &str = "output";
const TEXT_FIELD: &str = "text";
const CREATED_AT_FIELD: &str = "created_at";
const TAG_FIELD: &str = "tag";
const MESSAGE_FIELD: &str = "message";
const REQUEST_ID_FIELD: &str = "request_id";
const STATUS_RUNNING: &str = "running";
const STATUS_PENDING: &str = "pending";
const STATUS_WAITING: &str = "waiting";
const STATUS_FAILED: &str = "failed";
const STATUS_INTERRUPTED: &str = "interrupted";
const STATUS_CANCELLED: &str = "cancelled";
const ITEM_TYPE_APPROVAL_REQUEST: &str = "approval_request";

static UNKNOWN_ITEMS_LOGGED: Mutex<BTreeSet<(String, String)>> = Mutex::new(BTreeSet::new());

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KnownItemType {
    Message,
    Reasoning,
    Error,
    Notice,
    Command,
    FileRead,
    FileChange,
    Search,
    WebSearch,
    OtherTool,
    Plan,
    ProposedPlan,
    Request,
    Tool,
    ApprovalRequest,
}

pub const KNOWN_ITEM_TYPES: [KnownItemType; 15] = [
    KnownItemType::Message,
    KnownItemType::Reasoning,
    KnownItemType::Error,
    KnownItemType::Notice,
    KnownItemType::Command,
    KnownItemType::FileRead,
    KnownItemType::FileChange,
    KnownItemType::Search,
    KnownItemType::WebSearch,
    KnownItemType::OtherTool,
    KnownItemType::Plan,
    KnownItemType::ProposedPlan,
    KnownItemType::Request,
    KnownItemType::Tool,
    KnownItemType::ApprovalRequest,
];

impl KnownItemType {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Message => "message",
            Self::Reasoning => "reasoning",
            Self::Error => "error",
            Self::Notice => "notice",
            Self::Command => "command",
            Self::FileRead => "file_read",
            Self::FileChange => "file_change",
            Self::Search => "search",
            Self::WebSearch => "web_search",
            Self::OtherTool => "other_tool",
            Self::Plan => "plan",
            Self::ProposedPlan => "proposed_plan",
            Self::Request => "request",
            Self::Tool => "tool",
            Self::ApprovalRequest => "approval_request",
        }
    }

    pub fn from_wire(value: &str) -> Option<Self> {
        KNOWN_ITEM_TYPES
            .into_iter()
            .find(|kind| kind.as_str() == value)
    }
}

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
}

impl ToolStateMark {
    pub const fn word(self) -> &'static str {
        match self {
            Self::Running => texts::STATE_RUNNING,
            Self::Waiting => texts::STATE_WAITING,
            Self::Failed => texts::STATE_FAILED,
            Self::Stopped => texts::STATE_STOPPED,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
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
}

pub(crate) fn log_unknown_item_types(thread_id: &str, items: &[Value]) {
    for item in items {
        let item_type = item
            .get(TYPE_FIELD)
            .and_then(Value::as_str)
            .unwrap_or(UNKNOWN_ITEM_TYPE);
        if KnownItemType::from_wire(item_type).is_some() {
            continue;
        }
        let key = (thread_id.to_string(), item_type.to_string());
        let should_log = {
            let Ok(mut logged) = UNKNOWN_ITEMS_LOGGED.lock() else {
                return;
            };
            logged.insert(key)
        };
        if should_log {
            crate::app_log_writer::log_event(
                UNKNOWN_TIMELINE_ITEM_LOG_EVENT,
                &[("type", item_type), ("thread_id", thread_id)],
            );
        }
    }
}

pub(crate) struct ApprovalWaits {
    pub(crate) runs: HashSet<String>,
    pub(crate) tool_rows: HashSet<String>,
}

pub(crate) fn approval_waits(items: &[Value], pending_requests: &[Value]) -> ApprovalWaits {
    let pending: HashSet<&str> = pending_requests
        .iter()
        .filter_map(|value| text_field(value, REQUEST_ID_FIELD))
        .collect();
    let mut runs = HashSet::new();
    for item in items {
        if text_field(item, TYPE_FIELD) != Some(ITEM_TYPE_APPROVAL_REQUEST)
            || text_field(item, STATUS_FIELD) != Some(STATUS_WAITING)
        {
            continue;
        }
        let Some(request_id) = item
            .get(BODY_FIELD)
            .and_then(|body| text_field(body, REQUEST_ID_FIELD))
        else {
            continue;
        };
        if pending.contains(request_id)
            && let Some(run_id) = text_field(item, RUN_ID_FIELD)
        {
            runs.insert(run_id.to_string());
        }
    }
    let mut tool_rows = HashSet::new();
    for run_id in &runs {
        let newest = items
            .iter()
            .filter(|item| text_field(item, RUN_ID_FIELD) == Some(run_id.as_str()))
            .filter(|item| text_field(item, STATUS_FIELD) == Some(STATUS_RUNNING))
            .filter(|item| {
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
            })
            .max_by_key(|item| item.get("ordinal").and_then(Value::as_u64).unwrap_or(0));
        if let Some(item) = newest
            && let Some(item_id) = text_field(item, ITEM_ID_FIELD)
        {
            tool_rows.insert(item_id.to_string());
        }
    }
    ApprovalWaits { runs, tool_rows }
}

pub(crate) fn tool_row_from_item(
    item: &Value,
    kind: KnownItemType,
    waiting_for_approval: bool,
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
        KnownItemType::Plan => plan_row_item(item, item_id, run_id, time)?,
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
    let has_text = text_field(body, TEXT_FIELD).is_some_and(|text| !text.is_empty());
    ToolRow {
        item_id: item_id.to_string(),
        run_id,
        kind: ToolRowKind::Reasoning,
        icon: ToolRowKind::Reasoning.icon(),
        label: texts::KIND_REASONING.to_string(),
        state_mark: tool_state_mark(status, false),
        has_detail: has_text,
        time,
        text: None,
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
        state_mark: tool_state_mark(status, false),
        has_detail: false,
        time,
        text: (!message.is_empty()).then(|| Arc::from(message)),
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
    }
}

fn plan_row_item(
    item: &Value,
    item_id: &str,
    run_id: Option<String>,
    time: Option<String>,
) -> Option<ToolRow> {
    let summary = plan_summary(item)?;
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
    time: Option<String>,
) -> ToolRow {
    let label = label_from_title(text_field(body, TITLE_FIELD), kind.fallback_label(), kind);
    ToolRow {
        item_id: item_id.to_string(),
        run_id,
        kind,
        icon: kind.icon(),
        label,
        state_mark: tool_state_mark(status, waiting_for_approval),
        has_detail: has_tool_detail(body),
        time,
        text: None,
    }
}

fn tool_state_mark(status: &str, waiting_for_approval: bool) -> Option<ToolStateMark> {
    match status {
        STATUS_RUNNING => Some(if waiting_for_approval {
            ToolStateMark::Waiting
        } else {
            ToolStateMark::Running
        }),
        STATUS_PENDING | STATUS_WAITING => Some(ToolStateMark::Waiting),
        STATUS_FAILED => Some(ToolStateMark::Failed),
        STATUS_INTERRUPTED | STATUS_CANCELLED => Some(ToolStateMark::Stopped),
        _ => None,
    }
}

fn has_tool_detail(body: &Value) -> bool {
    text_field(body, INPUT_FIELD).is_some_and(|text| !text.is_empty())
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

fn cut_label(label: String) -> String {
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

pub(crate) fn build_detail(item: &Value, kind: ToolRowKind) -> Option<Arc<str>> {
    let body = item.get(BODY_FIELD)?;
    let text = match kind {
        ToolRowKind::Reasoning => text_field(body, TEXT_FIELD)
            .filter(|text| !text.is_empty())
            .map(str::to_string),
        ToolRowKind::Plan => plan_detail(item),
        ToolRowKind::Command
        | ToolRowKind::FileRead
        | ToolRowKind::FileChange
        | ToolRowKind::Search
        | ToolRowKind::WebSearch
        | ToolRowKind::OtherTool => tool_detail_text(body, kind),
        _ => None,
    }?;
    crate::timeline_rows::note_text_copy(text.len());
    Some(Arc::from(text))
}

fn tool_detail_text(body: &Value, kind: ToolRowKind) -> Option<String> {
    let input = text_field(body, INPUT_FIELD).filter(|text| !text.is_empty());
    let output = text_field(body, OUTPUT_FIELD).filter(|text| !text.is_empty());
    let mut parts = Vec::new();
    if let Some(input) = input {
        let limited = limit_utf8(input, MAX_DETAIL_BYTES);
        let shown = if kind == ToolRowKind::Command {
            control_pictures(&limited)
        } else {
            limited
        };
        parts.push(format!("{}:\n{}", texts::DETAIL_INPUT_LABEL, shown));
    }
    if let Some(output) = output {
        let limited = limit_utf8(output, MAX_DETAIL_BYTES);
        parts.push(format!("{}:\n{}", texts::DETAIL_OUTPUT_LABEL, limited));
    }
    (!parts.is_empty()).then(|| parts.join("\n\n"))
}

pub(crate) fn limit_utf8(text: &str, limit: usize) -> String {
    if text.len() <= limit {
        return text.to_string();
    }
    let marker = texts::CUT_MARKER;
    if limit <= marker.len() {
        return prefix_bytes(text, limit).to_string();
    }
    let mut shown = prefix_bytes(text, limit - marker.len()).to_string();
    shown.push_str(marker);
    shown
}

fn prefix_bytes(text: &str, max: usize) -> &str {
    let mut end = max.min(text.len());
    while end > 0 && !text.is_char_boundary(end) {
        end = end.saturating_sub(1);
    }
    text.get(..end).unwrap_or("")
}

#[derive(Debug, Clone)]
struct CachedDetail {
    source: usize,
    text: Arc<str>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct ToolDetailCache {
    entries: HashMap<String, CachedDetail>,
}

impl ToolDetailCache {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn clear(&mut self) {
        self.entries.clear();
    }

    pub(crate) fn detail(&self, item_id: &str) -> Option<&Arc<str>> {
        self.entries.get(item_id).map(|entry| &entry.text)
    }
}

pub(crate) fn sync_tool_details(
    open_rows: &mut BTreeSet<String>,
    cache: &mut ToolDetailCache,
    rows: &[TimelineRow],
    items: &[Value],
    overrides: Option<&ItemOverrides>,
    content_tag: usize,
    content_ready: bool,
) {
    if !content_ready {
        return;
    }
    let mut next_open = BTreeSet::new();
    let mut next_entries = HashMap::new();
    for row in rows {
        let TimelineRow::Tool(tool) = row else {
            continue;
        };
        if !tool.has_detail || !open_rows.contains(&tool.item_id) {
            continue;
        }
        let Some((item, source)) = item_source(&tool.item_id, items, overrides, content_tag) else {
            continue;
        };
        if let Some(cached) = cache.entries.get(&tool.item_id)
            && cached.source == source
        {
            next_open.insert(tool.item_id.clone());
            next_entries.insert(tool.item_id.clone(), cached.clone());
            continue;
        }
        if let Some(text) = build_detail(item, tool.kind) {
            next_open.insert(tool.item_id.clone());
            next_entries.insert(tool.item_id.clone(), CachedDetail { source, text });
        }
    }
    *open_rows = next_open;
    *cache = ToolDetailCache {
        entries: next_entries,
    };
}

fn item_source<'a>(
    item_id: &str,
    items: &'a [Value],
    overrides: Option<&'a ItemOverrides>,
    content_tag: usize,
) -> Option<(&'a Value, usize)> {
    if let Some(entry) = overrides.and_then(|overrides| overrides.get_entry(item_id)) {
        return Some((&entry.item, Arc::as_ptr(entry) as usize));
    }
    items
        .iter()
        .find(|item| text_field(item, ITEM_ID_FIELD) == Some(item_id))
        .map(|item| (item, content_tag))
}

fn text_field<'a>(value: &'a Value, field: &str) -> Option<&'a str> {
    value.get(field).and_then(Value::as_str)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn tool_item(id: &str, kind: &str, status: &str, body: Value) -> Value {
        json!({
            "item_id": id,
            "run_id": "r1",
            "ordinal": 1,
            "type": kind,
            "status": status,
            "body": body,
            "updated_at": "t"
        })
    }

    #[test]
    fn b7_known_types_and_from_wire_share_one_table() {
        assert_eq!(KNOWN_ITEM_TYPES.len(), 15);
        for kind in KNOWN_ITEM_TYPES {
            assert_eq!(KnownItemType::from_wire(kind.as_str()), Some(kind));
        }
        assert_eq!(KnownItemType::from_wire("mystery_item"), None);
    }

    #[test]
    fn b15_b16_b17_b22_b66_tool_rows_have_label_mark_detail_and_pictures() {
        let item = tool_item(
            "c1",
            "command",
            "completed",
            json!({"title": "Run\nchecks", "input": "cargo\u{1B}test", "output": "ok", "created_at": "t"}),
        );
        let row = tool_row_from_item(&item, KnownItemType::Command, false).expect("row");
        assert_eq!(row.label, "Run checks");
        assert!(row.has_detail);
        assert_eq!(row.state_mark, None);
        let detail = build_detail(&item, row.kind).expect("detail");
        assert!(detail.contains('\u{241B}') || detail.contains("cargo"));
        assert!(detail.contains("ok"));

        let failed = tool_item("c2", "command", "failed", json!({"title": ""}));
        let row = tool_row_from_item(&failed, KnownItemType::Command, false).expect("row");
        assert_eq!(row.label, texts::KIND_COMMAND);
        assert_eq!(row.state_mark, Some(ToolStateMark::Failed));

        let running = tool_item("c3", "command", "running", json!({"title": "wait"}));
        let row = tool_row_from_item(&running, KnownItemType::Command, true).expect("row");
        assert_eq!(row.state_mark, Some(ToolStateMark::Waiting));
    }

    #[test]
    fn b66_a18_g3_command_title_shows_control_pictures_and_other_kinds_use_spaces() {
        let title = "echo\u{001B}test\nnext\ttab\u{007F}";
        let command = tool_item("c1", "command", "completed", json!({"title": title}));
        let row = tool_row_from_item(&command, KnownItemType::Command, false).expect("row");
        assert_eq!(row.label, "echo\u{241B}test next tab\u{2421}");
        let other = tool_item("c2", "other_tool", "completed", json!({"title": title}));
        let row = tool_row_from_item(&other, KnownItemType::OtherTool, false).expect("row");
        assert_eq!(row.label, "echo test next tab");
    }

    #[test]
    fn g7_long_title_and_step_labels_cut_at_the_named_limit() {
        let command = tool_item(
            "c1",
            "command",
            "completed",
            json!({"title": "x".repeat(LABEL_MAX_CHARS + 50)}),
        );
        let row = tool_row_from_item(&command, KnownItemType::Command, false).expect("row");
        assert_eq!(row.label.chars().count(), LABEL_MAX_CHARS);
        assert!(row.label.ends_with('…'));
        let plan = tool_item(
            "p1",
            "plan",
            "running",
            json!({"steps": [{"text": "y".repeat(1000), "state": "pending"}]}),
        );
        let row = tool_row_from_item(&plan, KnownItemType::Plan, false).expect("row");
        assert_eq!(row.label.chars().count(), LABEL_MAX_CHARS);
        assert!(row.label.ends_with('…'));
    }

    #[test]
    fn b14_b22_b67_reasoning_error_and_notice_rows() {
        let reasoning = tool_item("r1", "reasoning", "running", json!({"text": "**think**"}));
        let row = tool_row_from_item(&reasoning, KnownItemType::Reasoning, false).expect("row");
        assert_eq!(row.kind, ToolRowKind::Reasoning);
        assert!(row.has_detail);
        assert_eq!(
            build_detail(&reasoning, row.kind).as_deref(),
            Some("**think**")
        );

        let error = tool_item(
            "e1",
            "error",
            "failed",
            json!({"tag": "transport-closed", "message": "gone"}),
        );
        let row = tool_row_from_item(&error, KnownItemType::Error, false).expect("row");
        assert_eq!(row.label, "Connection closed");
        assert_eq!(row.text.as_deref(), Some("gone"));
        let unknown = tool_item(
            "e2",
            "error",
            "failed",
            json!({"tag": "x", "message": "bad"}),
        );
        let row = tool_row_from_item(&unknown, KnownItemType::Error, false).expect("row");
        assert_eq!(row.label, texts::ERROR_GENERAL_LABEL);

        let notice = tool_item("n1", "notice", "completed", json!({"text": "Restarted"}));
        let row = tool_row_from_item(&notice, KnownItemType::Notice, false).expect("row");
        assert_eq!(row.kind, ToolRowKind::Notice);
        assert!(!row.has_detail);
        assert_eq!(row.text.as_deref(), Some("Restarted"));
    }

    #[test]
    fn b178_b180_detail_cut_keeps_the_start_and_counts_the_marker() {
        let big = "a".repeat(MAX_DETAIL_BYTES + 1);
        let limited = limit_utf8(&big, MAX_DETAIL_BYTES);
        assert_eq!(limited.len(), MAX_DETAIL_BYTES);
        assert!(limited.starts_with("aaaa"));
        assert!(limited.ends_with(texts::CUT_MARKER));
        let boundary =
            "a".repeat(MAX_DETAIL_BYTES - texts::CUT_MARKER.len() - 1) + "é" + &"b".repeat(6);
        let limited = limit_utf8(&boundary, MAX_DETAIL_BYTES);
        assert!(limited.len() <= MAX_DETAIL_BYTES);
        assert!(limited.ends_with(texts::CUT_MARKER));
    }

    #[test]
    fn b17_open_row_detail_is_lazy_and_a_live_update_keeps_it_open() {
        let output = "x".repeat(10);
        let item = tool_item(
            "c1",
            "command",
            "completed",
            json!({"title": "cmd", "output": output}),
        );
        let rows = vec![TimelineRow::Tool(
            tool_row_from_item(&item, KnownItemType::Command, false).expect("row"),
        )];
        crate::timeline_rows::reset_copied_text_bytes();
        let mut open = BTreeSet::new();
        let mut cache = ToolDetailCache::new();
        sync_tool_details(
            &mut open,
            &mut cache,
            &rows,
            std::slice::from_ref(&item),
            None,
            1,
            true,
        );
        assert!(cache.detail("c1").is_none());
        assert_eq!(crate::timeline_rows::copied_text_bytes(), 0);
        open.insert("c1".to_string());
        sync_tool_details(
            &mut open,
            &mut cache,
            &rows,
            std::slice::from_ref(&item),
            None,
            1,
            true,
        );
        assert!(cache.detail("c1").is_some());
        assert!(crate::timeline_rows::copied_text_bytes() > 0);
        assert!(open.contains("c1"));
        let gone = tool_item("c1", "command", "completed", json!({"title": "cmd"}));
        let rows = vec![TimelineRow::Tool(
            tool_row_from_item(&gone, KnownItemType::Command, false).expect("row"),
        )];
        sync_tool_details(
            &mut open,
            &mut cache,
            &rows,
            std::slice::from_ref(&gone),
            None,
            2,
            true,
        );
        assert!(!open.contains("c1"));
        assert!(cache.detail("c1").is_none());
    }
}
