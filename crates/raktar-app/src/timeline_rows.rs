//! Pure timeline rows of spec 11 B7 to B13, B36 and B60.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use serde_json::Value;

use crate::approval_card::{ApprovalRow, PendingApprovalRequest, normalize_reason};
use crate::route_view::{ItemOverride, ItemOverrides};
use crate::run_status_row::{
    StatusPlace, active_work_run, append_thinking_row, interrupted_run_row, interrupted_runs,
    mark_active_row, run_started_seconds, status_place_for, status_row,
};
use crate::timeline_folds::{FoldRow, cut_fold_assistant_ids};
pub use crate::tool_rows::ToolRow;
pub(crate) use crate::tool_rows::log_unknown_item_types;
use crate::tool_rows::{KnownItemType, approval_waits, tool_row_from_item};

pub use crate::thread_status::{
    STATUS_CANCELLED as ITEM_STATUS_CANCELLED, STATUS_CANCELLED as RUN_STATUS_CANCELLED,
    STATUS_COMPLETED as ITEM_STATUS_COMPLETED, STATUS_COMPLETED as RUN_STATUS_COMPLETED,
    STATUS_FAILED as ITEM_STATUS_FAILED, STATUS_FAILED as RUN_STATUS_FAILED,
    STATUS_INTERRUPTED as ITEM_STATUS_INTERRUPTED, STATUS_INTERRUPTED as RUN_STATUS_INTERRUPTED,
    STATUS_PENDING as EARLY_STATUS, STATUS_PREPARING as RUN_STATUS_PREPARING,
    STATUS_QUEUED as RUN_STATUS_QUEUED, STATUS_RUNNING as ITEM_STATUS_RUNNING,
    STATUS_RUNNING as RUN_STATUS_RUNNING, STATUS_STARTING as RUN_STATUS_STARTING,
};

const ITEM_TYPE_MESSAGE: &str = "message";
const THREAD_ID_FIELD: &str = "thread_id";
const ROLE_USER: &str = "user";
const ROLE_ASSISTANT: &str = "assistant";

const RUN_ID_FIELD: &str = "run_id";
const RUN_STATUS_FIELD: &str = "status";
const QUEUED_MESSAGE_FIELD: &str = "queued_message";
const MESSAGE_ID_FIELD: &str = "message_id";
const ITEM_ID_FIELD: &str = "item_id";
const ORDINAL_FIELD: &str = "ordinal";
const TYPE_FIELD: &str = "type";
const STATUS_FIELD: &str = "status";
const BODY_FIELD: &str = "body";
const ROLE_FIELD: &str = "role";
const TEXT_FIELD: &str = "text";
const CREATED_AT_FIELD: &str = "created_at";
const UPDATED_AT_FIELD: &str = "updated_at";
const REQUEST_ID_FIELD: &str = "request_id";
const KIND_FIELD: &str = "kind";
const DETAIL_FIELD: &str = "detail";
const PATHS_UNKNOWN_FIELD: &str = "paths_unknown";
const REASON_FIELD: &str = "reason";
const ANSWER_STATE_FIELD: &str = "answer_state";
const APPROVAL_DECISION_FIELD: &str = "approval_decision";
const TOOL_ITEM_ID_FIELD: &str = "tool_item_id";

const ACTIVE_RUN_STATUSES: [&str; 4] = [
    RUN_STATUS_QUEUED,
    RUN_STATUS_PREPARING,
    RUN_STATUS_STARTING,
    RUN_STATUS_RUNNING,
];

const ENDED_RUN_STATUSES: [&str; 4] = [
    RUN_STATUS_COMPLETED,
    RUN_STATUS_INTERRUPTED,
    RUN_STATUS_FAILED,
    RUN_STATUS_CANCELLED,
];

#[cfg(test)]
thread_local! {
    static COPIED_TEXT_BYTES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub(crate) fn note_text_copy(len: usize) {
    #[cfg(test)]
    COPIED_TEXT_BYTES.with(|bytes| bytes.set(bytes.get().saturating_add(len)));
    #[cfg(not(test))]
    let _ = len;
}

#[cfg(test)]
pub(crate) fn reset_copied_text_bytes() {
    COPIED_TEXT_BYTES.with(|bytes| bytes.set(0));
}

#[cfg(test)]
pub(crate) fn copied_text_bytes() -> usize {
    COPIED_TEXT_BYTES.with(std::cell::Cell::get)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageRole {
    User,
    Assistant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusMark {
    Failed,
    Interrupted,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageRow {
    pub item_id: String,
    pub role: MessageRole,
    pub text: Arc<str>,
    pub streaming: bool,
    pub status: String,
    pub time: Option<String>,
    pub status_mark: Option<StatusMark>,
    pub empty_response: bool,
    pub copy_source: bool,
    pub run_id: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct RowContext {
    queued_runs: HashSet<String>,
    ended_runs: HashSet<String>,
    last_assistant: HashMap<String, String>,
    pending_requests: HashMap<String, PendingApprovalRequest>,
    waiting_approval_runs: HashSet<String>,
    waiting_tool_rows: HashSet<String>,
    declined_tool_rows: HashSet<String>,
}

impl RowContext {
    fn new(runs: &[Value], items: &[&Value], pending_requests: &[Value]) -> Self {
        let waits = approval_waits(items, pending_requests);
        Self {
            queued_runs: queued_run_ids(runs),
            ended_runs: ended_run_ids(runs),
            last_assistant: HashMap::new(),
            pending_requests: pending_request_map(pending_requests),
            waiting_approval_runs: waits.runs,
            waiting_tool_rows: waits.tool_rows,
            declined_tool_rows: waits.declined_tool_rows,
        }
    }

    pub fn row_for_item(&self, item: &Value) -> Option<TimelineRow> {
        item_row(
            item,
            &self.queued_runs,
            &self.ended_runs,
            &self.last_assistant,
            &self.pending_requests,
            &self.waiting_tool_rows,
            &self.declined_tool_rows,
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TimelineRow {
    User(MessageRow),
    Assistant(MessageRow),
    Tool(ToolRow),
    Approval(ApprovalRow),
    Fold(FoldRow),
}

impl TimelineRow {
    pub fn item_id(&self) -> &str {
        match self {
            TimelineRow::User(message) | TimelineRow::Assistant(message) => &message.item_id,
            TimelineRow::Tool(tool) => &tool.item_id,
            TimelineRow::Approval(approval) => &approval.item_id,
            TimelineRow::Fold(fold) => &fold.item_id,
        }
    }
}

/// Optimistic row of one send before the server commits the message. Spec 11 B8.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EarlyMessage {
    pub message_id: String,
    pub text: String,
    pub created_at: Option<String>,
}

/// Build the visible rows from the four parts of the thread view. Spec 11 B7.
pub fn timeline_rows(
    _thread: &Value,
    runs: &[Value],
    _pending_requests: &[Value],
    items: &[Value],
    early: Option<&EarlyMessage>,
) -> Vec<TimelineRow> {
    timeline_rows_with_overrides(_thread, runs, _pending_requests, items, early, None)
}

/// Build visible rows with one streamed item that replaces its base item. Spec 11 B23.
pub fn timeline_rows_with_override(
    _thread: &Value,
    runs: &[Value],
    _pending_requests: &[Value],
    items: &[Value],
    early: Option<&EarlyMessage>,
    item_override: Option<(&str, &Value)>,
) -> Vec<TimelineRow> {
    let overrides = item_override.map(|(item_id, item)| {
        let mut overrides = ItemOverrides::new();
        overrides.insert(Arc::new(ItemOverride {
            item_id: item_id.to_string(),
            item: item.clone(),
        }));
        overrides
    });
    timeline_rows_with_overrides(
        _thread,
        runs,
        _pending_requests,
        items,
        early,
        overrides.as_ref(),
    )
}

/// Build visible rows with streamed items that replace their base items. Spec 11 B23.
pub fn timeline_rows_with_overrides(
    _thread: &Value,
    runs: &[Value],
    pending_requests: &[Value],
    items: &[Value],
    early: Option<&EarlyMessage>,
    item_overrides: Option<&ItemOverrides>,
) -> Vec<TimelineRow> {
    if let Some(thread_id) = thread_id_of(_thread) {
        log_unknown_item_types(thread_id, items);
    }
    timeline_rows_with_context(runs, pending_requests, items, early, item_overrides).0
}

fn thread_id_of(thread: &Value) -> Option<&str> {
    thread
        .get(THREAD_ID_FIELD)
        .and_then(Value::as_str)
        .or_else(|| {
            thread
                .get("thread")
                .and_then(|inner| inner.get(THREAD_ID_FIELD))
                .and_then(Value::as_str)
        })
}

/// Build rows and the context needed for one streamed item change.
pub fn timeline_rows_with_context(
    runs: &[Value],
    pending_requests: &[Value],
    items: &[Value],
    early: Option<&EarlyMessage>,
    item_overrides: Option<&ItemOverrides>,
) -> (Vec<TimelineRow>, RowContext) {
    let (ordered, cut_assistants) = ordered_items(runs, items, item_overrides);
    let ordered_refs: Vec<&Value> = ordered.iter().map(|(_, item)| *item).collect();
    let mut context = RowContext::new(runs, &ordered_refs, pending_requests);
    context.last_assistant =
        last_assistant_messages(&ordered, &context.queued_runs, &cut_assistants);
    let mut pass = RowPass::new(runs, &context, &ordered, &ordered_refs);
    let mut rows = Vec::new();
    for (ordinal, item) in &ordered {
        pass.add_item(&mut rows, *ordinal, item);
    }
    pass.add_remaining_stops(&mut rows);
    add_early_row(&mut rows, early, runs, items);
    if !pass.status_emitted
        && let Some(row) = &pass.plan.status
    {
        rows.push(TimelineRow::Tool(row.clone()));
    }
    mark_active_row(&mut rows, runs, &ordered_refs);
    append_thinking_row(
        &mut rows,
        runs,
        &ordered_refs,
        &context.waiting_approval_runs,
        &context.declined_tool_rows,
    );
    (rows, context)
}

fn ordered_items<'a>(
    runs: &[Value],
    items: &'a [Value],
    item_overrides: Option<&'a ItemOverrides>,
) -> (Vec<(u64, &'a Value)>, HashSet<&'a str>) {
    let mut ordered: Vec<(u64, &Value)> = items
        .iter()
        .filter_map(|item| {
            let chosen = text_field(item, ITEM_ID_FIELD)
                .and_then(|id| item_overrides.and_then(|overrides| overrides.get(id)))
                .unwrap_or(item);
            ordinal_of(chosen).map(|ordinal| (ordinal, chosen))
        })
        .collect();
    ordered.sort_by_key(|(ordinal, _)| *ordinal);
    let cut_assistants = cut_fold_assistant_ids(runs, &ordered);
    let text_runs: HashSet<String> = ordered
        .iter()
        .filter_map(|(_, item)| assistant_text_run(item, &cut_assistants))
        .map(str::to_string)
        .collect();
    if !text_runs.is_empty() {
        ordered.retain(|(_, item)| !hid_empty_assistant(item, &text_runs));
    }
    (ordered, cut_assistants)
}

// An agent can send white space after its answer. That must not replace the answer.
fn has_visible_text(text: &str) -> bool {
    !text.trim().is_empty()
}

fn assistant_text_run<'a>(item: &'a Value, cut_assistants: &HashSet<&str>) -> Option<&'a str> {
    if text_field(item, ITEM_ID_FIELD).is_some_and(|id| cut_assistants.contains(id)) {
        return None;
    }
    if text_field(item, TYPE_FIELD) != Some(ITEM_TYPE_MESSAGE) {
        return None;
    }
    let body = item.get(BODY_FIELD)?;
    if text_field(body, ROLE_FIELD) != Some(ROLE_ASSISTANT) {
        return None;
    }
    let grows = text_field(item, STATUS_FIELD) == Some(ITEM_STATUS_RUNNING);
    if !grows && !has_visible_text(text_field(body, TEXT_FIELD).unwrap_or("")) {
        return None;
    }
    text_field(item, RUN_ID_FIELD)
}

fn hid_empty_assistant(item: &Value, text_runs: &HashSet<String>) -> bool {
    if text_field(item, TYPE_FIELD) != Some(ITEM_TYPE_MESSAGE)
        || text_field(item, STATUS_FIELD) != Some(ITEM_STATUS_COMPLETED)
    {
        return false;
    }
    let Some(body) = item.get(BODY_FIELD) else {
        return false;
    };
    if text_field(body, ROLE_FIELD) != Some(ROLE_ASSISTANT)
        || has_visible_text(text_field(body, TEXT_FIELD).unwrap_or(""))
    {
        return false;
    }
    text_field(item, RUN_ID_FIELD).is_some_and(|run_id| text_runs.contains(run_id))
}

fn last_ordinal_by_run<'a>(ordered: &[(u64, &'a Value)]) -> HashMap<&'a str, u64> {
    let mut last: HashMap<&str, u64> = HashMap::new();
    for (ordinal, item) in ordered {
        if let Some(run_id) = text_field(item, RUN_ID_FIELD) {
            last.insert(run_id, *ordinal);
        }
    }
    last
}

struct RunRowsPlan {
    status: Option<ToolRow>,
    place: Option<StatusPlace>,
}

fn run_rows_plan(runs: &[Value], ordered_refs: &[&Value]) -> RunRowsPlan {
    let active_run = active_work_run(runs);
    let status = active_run.and_then(|run| status_row(run, run_started_seconds(run).unwrap_or(0)));
    let place = active_run.map(|run| status_place_for(run, ordered_refs));
    RunRowsPlan { status, place }
}

struct RowPass<'a> {
    context: &'a RowContext,
    plan: RunRowsPlan,
    last_ordinal_by_run: HashMap<&'a str, u64>,
    interrupted: Vec<&'a Value>,
    emitted_stops: HashSet<String>,
    status_emitted: bool,
}

impl<'a> RowPass<'a> {
    fn new(
        runs: &'a [Value],
        context: &'a RowContext,
        ordered: &[(u64, &'a Value)],
        ordered_refs: &[&Value],
    ) -> Self {
        Self {
            context,
            plan: run_rows_plan(runs, ordered_refs),
            last_ordinal_by_run: last_ordinal_by_run(ordered),
            interrupted: interrupted_runs(runs),
            emitted_stops: HashSet::new(),
            status_emitted: false,
        }
    }

    fn add_item(&mut self, rows: &mut Vec<TimelineRow>, ordinal: u64, item: &Value) {
        let item_id = text_field(item, ITEM_ID_FIELD).unwrap_or("");
        add_status_before(rows, item_id, &self.plan, &mut self.status_emitted);
        if let Some(row) = self.context.row_for_item(item) {
            rows.push(row);
        }
        add_status_after(rows, item_id, &self.plan, &mut self.status_emitted);
        self.add_stop_after(rows, ordinal, item);
    }

    fn add_stop_after(&mut self, rows: &mut Vec<TimelineRow>, ordinal: u64, item: &Value) {
        let Some(run_id) = text_field(item, RUN_ID_FIELD) else {
            return;
        };
        if self.last_ordinal_by_run.get(run_id) != Some(&ordinal)
            || !self.emitted_stops.insert(run_id.to_string())
        {
            return;
        }
        if let Some(run) = self
            .interrupted
            .iter()
            .find(|run| text_field(run, RUN_ID_FIELD) == Some(run_id))
            && let Some(row) = interrupted_run_row(run)
        {
            rows.push(TimelineRow::Tool(row));
        }
    }

    fn add_remaining_stops(&mut self, rows: &mut Vec<TimelineRow>) {
        for run in &self.interrupted {
            if let Some(run_id) = text_field(run, RUN_ID_FIELD)
                && self.emitted_stops.insert(run_id.to_string())
                && let Some(row) = interrupted_run_row(run)
            {
                rows.push(TimelineRow::Tool(row));
            }
        }
    }
}

fn add_status_before(
    rows: &mut Vec<TimelineRow>,
    item_id: &str,
    plan: &RunRowsPlan,
    emitted: &mut bool,
) {
    if *emitted {
        return;
    }
    if let Some(StatusPlace::BeforeItem(target)) = &plan.place
        && target.as_str() == item_id
        && let Some(row) = &plan.status
    {
        rows.push(TimelineRow::Tool(row.clone()));
        *emitted = true;
    }
}

fn add_status_after(
    rows: &mut Vec<TimelineRow>,
    item_id: &str,
    plan: &RunRowsPlan,
    emitted: &mut bool,
) {
    if *emitted {
        return;
    }
    if let Some(StatusPlace::AfterItem(target)) = &plan.place
        && target.as_str() == item_id
        && let Some(row) = &plan.status
    {
        rows.push(TimelineRow::Tool(row.clone()));
        *emitted = true;
    }
}

fn add_early_row(
    rows: &mut Vec<TimelineRow>,
    early: Option<&EarlyMessage>,
    runs: &[Value],
    items: &[Value],
) {
    if let Some(early) = early
        && early_row_visible(early, runs, items)
    {
        rows.push(TimelineRow::User(early_message_row(early)));
    }
}

/// True when the thread has no rows and no active run. Spec 11 B36 and E1.
pub fn shows_empty_note(rows: &[TimelineRow], runs: &[Value]) -> bool {
    rows.is_empty() && !runs.iter().any(run_is_active)
}

pub fn status_mark(status: &str) -> Option<StatusMark> {
    match status {
        ITEM_STATUS_FAILED => Some(StatusMark::Failed),
        ITEM_STATUS_INTERRUPTED => Some(StatusMark::Interrupted),
        ITEM_STATUS_CANCELLED => Some(StatusMark::Cancelled),
        _ => None,
    }
}

fn queued_run_ids(runs: &[Value]) -> HashSet<String> {
    runs.iter()
        .filter(|run| text_field(run, RUN_STATUS_FIELD) == Some(RUN_STATUS_QUEUED))
        .filter_map(|run| text_field(run, RUN_ID_FIELD))
        .map(str::to_string)
        .collect()
}

fn ended_run_ids(runs: &[Value]) -> HashSet<String> {
    runs.iter()
        .filter(|run| {
            text_field(run, RUN_STATUS_FIELD)
                .is_some_and(|status| ENDED_RUN_STATUSES.contains(&status))
        })
        .filter_map(|run| text_field(run, RUN_ID_FIELD))
        .map(str::to_string)
        .collect()
}

fn run_is_active(run: &Value) -> bool {
    text_field(run, RUN_STATUS_FIELD).is_some_and(|status| ACTIVE_RUN_STATUSES.contains(&status))
}

fn last_assistant_messages(
    ordered: &[(u64, &Value)],
    queued_runs: &HashSet<String>,
    cut_assistants: &HashSet<&str>,
) -> HashMap<String, String> {
    let mut result = HashMap::new();
    for (_, item) in ordered {
        let Some(item_id) = text_field(item, ITEM_ID_FIELD) else {
            continue;
        };
        if cut_assistants.contains(item_id) {
            continue;
        }
        let Some(run_id) = text_field(item, RUN_ID_FIELD) else {
            continue;
        };
        if queued_runs.contains(run_id) {
            continue;
        }
        if text_field(item, TYPE_FIELD) != Some(ITEM_TYPE_MESSAGE) {
            continue;
        }
        let Some(body) = item.get(BODY_FIELD) else {
            continue;
        };
        if text_field(body, ROLE_FIELD) != Some(ROLE_ASSISTANT) {
            continue;
        }
        result.insert(run_id.to_string(), item_id.to_string());
    }
    result
}

fn item_row(
    item: &Value,
    queued_runs: &HashSet<String>,
    ended_runs: &HashSet<String>,
    last_assistant: &HashMap<String, String>,
    pending_requests: &HashMap<String, PendingApprovalRequest>,
    waiting_tool_rows: &HashSet<String>,
    declined_tool_rows: &HashSet<String>,
) -> Option<TimelineRow> {
    let kind = KnownItemType::from_wire(text_field(item, TYPE_FIELD).unwrap_or(""))?;
    match kind {
        KnownItemType::ApprovalRequest => {
            return approval_row(item, pending_requests).map(TimelineRow::Approval);
        }
        KnownItemType::Message => {}
        KnownItemType::ProposedPlan | KnownItemType::Request | KnownItemType::Tool => {
            return None;
        }
        _ => {
            let run_id = text_field(item, RUN_ID_FIELD);
            if run_id.is_some_and(|id| queued_runs.contains(id)) {
                return None;
            }
            let item_id = text_field(item, ITEM_ID_FIELD);
            let waiting = item_id.is_some_and(|id| waiting_tool_rows.contains(id));
            let declined = item_id.is_some_and(|id| declined_tool_rows.contains(id));
            return tool_row_from_item(item, kind, waiting, declined).map(TimelineRow::Tool);
        }
    }
    let run_id = text_field(item, RUN_ID_FIELD);
    if run_id.is_some_and(|id| queued_runs.contains(id)) {
        return None;
    }
    let item_id = text_field(item, ITEM_ID_FIELD)?;
    let body = item.get(BODY_FIELD)?;
    let role = match text_field(body, ROLE_FIELD) {
        Some(ROLE_USER) => MessageRole::User,
        Some(ROLE_ASSISTANT) => MessageRole::Assistant,
        _ => return None,
    };
    let raw = text_field(body, TEXT_FIELD).unwrap_or_default();
    note_text_copy(raw.len());
    let text: Arc<str> = Arc::from(raw);
    let status = text_field(item, STATUS_FIELD)
        .unwrap_or_default()
        .to_string();
    let item_id = item_id.to_string();
    let run_id = run_id.map(str::to_string);
    Some(match role {
        MessageRole::User => TimelineRow::User(user_row(item, body, item_id, text, status, run_id)),
        MessageRole::Assistant => TimelineRow::Assistant(assistant_row(
            item,
            body,
            item_id,
            text,
            status,
            run_id,
            ended_runs,
            last_assistant,
        )),
    })
}

fn pending_request_map(pending_requests: &[Value]) -> HashMap<String, PendingApprovalRequest> {
    let mut map = HashMap::new();
    for value in pending_requests {
        let Some(request_id) = text_field(value, REQUEST_ID_FIELD) else {
            continue;
        };
        let kind = text_field(value, KIND_FIELD).unwrap_or_default();
        let answer_state = text_field(value, ANSWER_STATE_FIELD).unwrap_or_default();
        map.insert(
            request_id.to_string(),
            PendingApprovalRequest {
                request_id: request_id.to_string(),
                kind: kind.to_string(),
                answer_state: answer_state.to_string(),
                reason: normalize_reason(text_field(value, REASON_FIELD)).map(str::to_string),
            },
        );
    }
    map
}

fn approval_row(
    item: &Value,
    pending_requests: &HashMap<String, PendingApprovalRequest>,
) -> Option<ApprovalRow> {
    let item_id = text_field(item, ITEM_ID_FIELD)?;
    let body = item.get(BODY_FIELD)?;
    let request_id = text_field(body, REQUEST_ID_FIELD)?;
    let pending = pending_requests.get(request_id).cloned();
    let reason = match body.get(REASON_FIELD) {
        Some(raw) => normalize_reason(raw.as_str()),
        None => pending
            .as_ref()
            .and_then(|record| normalize_reason(record.reason.as_deref())),
    }
    .map(str::to_string);
    Some(ApprovalRow {
        item_id: item_id.to_string(),
        run_id: text_field(item, RUN_ID_FIELD).map(str::to_string),
        request_id: request_id.to_string(),
        kind: text_field(body, KIND_FIELD).unwrap_or_default().to_string(),
        detail: text_field(body, DETAIL_FIELD)
            .unwrap_or_default()
            .to_string(),
        paths_unknown: body
            .get(PATHS_UNKNOWN_FIELD)
            .and_then(Value::as_bool)
            .unwrap_or(false),
        reason,
        status: text_field(item, STATUS_FIELD)
            .unwrap_or_default()
            .to_string(),
        approval_decision: text_field(body, APPROVAL_DECISION_FIELD)
            .filter(|text| !text.is_empty())
            .map(str::to_string),
        tool_item_id: text_field(body, TOOL_ITEM_ID_FIELD)
            .filter(|text| !text.is_empty())
            .map(str::to_string),
        pending,
    })
}

fn user_row(
    item: &Value,
    body: &Value,
    item_id: String,
    text: Arc<str>,
    status: String,
    run_id: Option<String>,
) -> MessageRow {
    MessageRow {
        item_id,
        role: MessageRole::User,
        streaming: false,
        time: user_time(item, body),
        status_mark: status_mark(&status),
        empty_response: false,
        copy_source: !text.is_empty(),
        text,
        status,
        run_id,
    }
}

#[allow(clippy::too_many_arguments)]
fn assistant_row(
    item: &Value,
    body: &Value,
    item_id: String,
    text: Arc<str>,
    status: String,
    run_id: Option<String>,
    ended_runs: &HashSet<String>,
    last_assistant: &HashMap<String, String>,
) -> MessageRow {
    let streaming = status == ITEM_STATUS_RUNNING;
    let completed = status == ITEM_STATUS_COMPLETED;
    let last = last_assistant
        .get(run_id.as_deref().unwrap_or(""))
        .is_some_and(|last_id| last_id == &item_id);
    let ended = run_id.as_deref().is_some_and(|id| ended_runs.contains(id));
    let copy_source = last && ended && has_visible_text(&text);
    MessageRow {
        item_id,
        role: MessageRole::Assistant,
        streaming,
        time: if completed && !streaming {
            assistant_time(item, body)
        } else {
            None
        },
        status_mark: status_mark(&status),
        empty_response: completed && !has_visible_text(&text),
        copy_source,
        text,
        status,
        run_id,
    }
}

fn early_row_visible(early: &EarlyMessage, runs: &[Value], items: &[Value]) -> bool {
    let committed = items
        .iter()
        .any(|item| text_field(item, ITEM_ID_FIELD) == Some(early.message_id.as_str()));
    if committed {
        return false;
    }
    let queued = runs.iter().any(|run| {
        text_field(run, RUN_STATUS_FIELD) == Some(RUN_STATUS_QUEUED)
            && run.get(QUEUED_MESSAGE_FIELD).is_some_and(|queued| {
                text_field(queued, MESSAGE_ID_FIELD) == Some(early.message_id.as_str())
            })
    });
    !queued
}

fn early_message_row(early: &EarlyMessage) -> MessageRow {
    MessageRow {
        item_id: early.message_id.clone(),
        role: MessageRole::User,
        text: Arc::from(early.text.as_str()),
        streaming: false,
        status: EARLY_STATUS.to_string(),
        time: early.created_at.clone(),
        status_mark: None,
        empty_response: false,
        copy_source: !early.text.is_empty(),
        run_id: None,
    }
}

fn user_time(item: &Value, body: &Value) -> Option<String> {
    text_field(body, CREATED_AT_FIELD)
        .or_else(|| text_field(item, UPDATED_AT_FIELD))
        .map(str::to_string)
}

fn assistant_time(item: &Value, body: &Value) -> Option<String> {
    text_field(item, UPDATED_AT_FIELD)
        .or_else(|| text_field(body, CREATED_AT_FIELD))
        .map(str::to_string)
}

fn ordinal_of(item: &Value) -> Option<u64> {
    item.get(ORDINAL_FIELD).and_then(Value::as_u64)
}

fn text_field<'a>(value: &'a Value, field: &str) -> Option<&'a str> {
    value.get(field).and_then(Value::as_str)
}
