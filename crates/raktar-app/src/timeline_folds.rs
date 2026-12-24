//! Pure second fold pass over finished timeline rows of spec 11 B18 to B20, B63, B64, B67 and B78.

use std::collections::{BTreeSet, HashMap, HashSet};

use serde_json::Value;

use crate::fold_texts::{
    FOLD_KIND_GROUP, ended_run_label, fold_counts_label, fold_key, run_duration_seconds, run_key,
};
use crate::timeline_rows::TimelineRow;
use crate::tool_row_texts as texts;
use crate::tool_rows::{ToolRow, ToolRowKind, ToolStateMark};

const RUN_ID_FIELD: &str = "run_id";
const STATUS_FIELD: &str = "status";
const ORDINAL_FIELD: &str = "ordinal";
const USER_MESSAGE_ID_FIELD: &str = "user_message_id";
const STOPPED_BY_FIELD: &str = "stopped_by";
const STATUS_PREPARING: &str = "preparing";
const STATUS_STARTING: &str = "starting";
const STATUS_RUNNING: &str = "running";
const STATUS_COMPLETED: &str = "completed";
const STATUS_INTERRUPTED: &str = "interrupted";
const STATUS_FAILED: &str = "failed";
const STATUS_CANCELLED: &str = "cancelled";
const STATUS_DECLINED: &str = "declined";
const STATUS_STOPPED: &str = "stopped";
const STATUS_ID_PREFIX: &str = "run-status:";
const CLOSED_STATUSES: [&str; 4] = [
    STATUS_COMPLETED,
    STATUS_INTERRUPTED,
    STATUS_FAILED,
    STATUS_CANCELLED,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FoldKind {
    Group,
    Run,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoldRow {
    pub item_id: String,
    pub run_id: String,
    pub kind: FoldKind,
    pub label: String,
    pub aria_label: String,
    pub above: Option<String>,
    pub state_mark: Option<ToolStateMark>,
    pub activity_note: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FoldOutcome {
    pub rows: Vec<TimelineRow>,
    pub owners: HashMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveGroupDisplay {
    pub label: String,
    pub above: Option<String>,
    pub state_mark: Option<ToolStateMark>,
    pub note_control: bool,
    pub hides_note: bool,
}

struct RunInfo {
    run_id: String,
    ordinal: u64,
    status: String,
    active: bool,
    ended: bool,
    stopped_by: Option<String>,
    duration: Option<u64>,
    user_message_id: Option<String>,
}

#[derive(Debug, Clone)]
enum FoldAnchor {
    AfterRow(String),
    BeforeRow(String),
}

struct EndedPlan {
    key: String,
    anchor: FoldAnchor,
    hidden: HashSet<String>,
    row: FoldRow,
}

pub fn apply_folds(
    base_rows: &[TimelineRow],
    runs: &[Value],
    open_folds: &BTreeSet<String>,
) -> FoldOutcome {
    let infos = run_infos(runs);
    let plans = ended_plans(base_rows, &infos, open_folds);
    let (run_rows, mut owners, standalone) = fold_ended_runs(base_rows, &plans);
    let (rows, group_owners) = fold_tool_groups(&run_rows, &infos, open_folds, &standalone);
    owners.extend(group_owners);
    FoldOutcome { rows, owners }
}

fn run_infos(runs: &[Value]) -> HashMap<String, RunInfo> {
    let mut infos = HashMap::new();
    for run in runs {
        let Some(run_id) = text_field(run, RUN_ID_FIELD) else {
            continue;
        };
        let status = text_field(run, STATUS_FIELD).unwrap_or("").to_string();
        let active = is_work_status(&status);
        let info = RunInfo {
            run_id: run_id.to_string(),
            ordinal: run.get(ORDINAL_FIELD).and_then(Value::as_u64).unwrap_or(0),
            ended: CLOSED_STATUSES.contains(&status.as_str()),
            active,
            status,
            stopped_by: text_field(run, STOPPED_BY_FIELD).map(str::to_string),
            duration: run_duration_seconds(run),
            user_message_id: text_field(run, USER_MESSAGE_ID_FIELD).map(str::to_string),
        };
        infos.insert(run_id.to_string(), info);
    }
    infos
}

fn is_work_status(status: &str) -> bool {
    matches!(status, STATUS_PREPARING | STATUS_STARTING | STATUS_RUNNING)
}

fn ended_plans(
    base_rows: &[TimelineRow],
    infos: &HashMap<String, RunInfo>,
    open_folds: &BTreeSet<String>,
) -> Vec<EndedPlan> {
    let mut plans = Vec::new();
    for info in infos.values().filter(|info| info.ended) {
        let Some(final_assistant) = final_assistant_id(base_rows, &info.run_id) else {
            continue;
        };
        let hidden: HashSet<String> = base_rows
            .iter()
            .filter(|row| row_run_id(row) == Some(info.run_id.as_str()))
            .filter(|row| ended_row_is_hidden(row, &final_assistant))
            .map(|row| row.item_id().to_string())
            .collect();
        if hidden.is_empty() {
            continue;
        }
        let key = run_key(&info.run_id);
        let open = open_folds.contains(&key);
        let label = ended_run_label(&info.status, info.stopped_by.as_deref(), info.duration);
        plans.push(EndedPlan {
            key: key.clone(),
            anchor: ended_anchor(base_rows, info),
            hidden: if open { HashSet::new() } else { hidden },
            row: FoldRow {
                item_id: key,
                run_id: info.run_id.clone(),
                kind: FoldKind::Run,
                label: label.clone(),
                aria_label: label,
                above: None,
                state_mark: None,
                activity_note: false,
            },
        });
    }
    plans
}

fn final_assistant_id(base_rows: &[TimelineRow], run_id: &str) -> Option<String> {
    base_rows.iter().rev().find_map(|row| match row {
        TimelineRow::Assistant(message) if message.run_id.as_deref() == Some(run_id) => {
            Some(message.item_id.clone())
        }
        _ => None,
    })
}

fn ended_row_is_hidden(row: &TimelineRow, final_assistant: &str) -> bool {
    match row {
        TimelineRow::User(_) => false,
        TimelineRow::Assistant(message) => message.item_id != final_assistant,
        TimelineRow::Approval(approval) => !approval.shows_card(),
        TimelineRow::Tool(tool) => match tool.kind {
            ToolRowKind::Plan => true,
            ToolRowKind::Command
            | ToolRowKind::FileRead
            | ToolRowKind::FileChange
            | ToolRowKind::Search
            | ToolRowKind::WebSearch
            | ToolRowKind::OtherTool
            | ToolRowKind::Reasoning
            | ToolRowKind::Error => !tool_failed(tool),
            ToolRowKind::Notice
            | ToolRowKind::Status
            | ToolRowKind::Thinking
            | ToolRowKind::InterruptedRun => false,
        },
        TimelineRow::Fold(_) => false,
    }
}

fn ended_anchor(base_rows: &[TimelineRow], info: &RunInfo) -> FoldAnchor {
    if let Some(user_message_id) = &info.user_message_id
        && base_rows
            .iter()
            .any(|row| row.item_id() == user_message_id.as_str())
    {
        return FoldAnchor::AfterRow(user_message_id.clone());
    }
    base_rows
        .iter()
        .find(|row| row_run_id(row) == Some(info.run_id.as_str()))
        .map(|row| FoldAnchor::BeforeRow(row.item_id().to_string()))
        .unwrap_or(FoldAnchor::BeforeRow(info.run_id.clone()))
}

fn fold_ended_runs(
    base_rows: &[TimelineRow],
    plans: &[EndedPlan],
) -> (Vec<TimelineRow>, HashMap<String, String>, HashSet<String>) {
    let mut owners = HashMap::new();
    let mut before: HashMap<&str, Vec<&EndedPlan>> = HashMap::new();
    let mut after: HashMap<&str, Vec<&EndedPlan>> = HashMap::new();
    for plan in plans {
        owners.insert(
            format!("{STATUS_ID_PREFIX}{}", plan.row.run_id),
            plan.key.clone(),
        );
        for hidden in &plan.hidden {
            owners.insert(hidden.clone(), plan.key.clone());
        }
        match &plan.anchor {
            FoldAnchor::AfterRow(id) => after.entry(id.as_str()).or_default().push(plan),
            FoldAnchor::BeforeRow(id) => before.entry(id.as_str()).or_default().push(plan),
        }
    }
    let mut rows = Vec::new();
    let mut inserted = HashSet::new();
    let mut standalone = HashSet::new();
    let closed_runs: HashSet<&str> = plans
        .iter()
        .filter(|plan| !plan.hidden.is_empty())
        .map(|plan| plan.row.run_id.as_str())
        .collect();
    for row in base_rows {
        let id = row.item_id();
        if let Some(list) = before.get(id) {
            push_plans(&mut rows, list, &mut inserted);
        }
        let hidden = plans.iter().any(|plan| plan.hidden.contains(id));
        if !hidden {
            rows.push(row.clone());
            if group_tool(row).is_some()
                && row_run_id(row).is_some_and(|run| closed_runs.contains(run))
            {
                standalone.insert(id.to_string());
            }
        }
        if let Some(list) = after.get(id) {
            push_plans(&mut rows, list, &mut inserted);
        }
    }
    for plan in plans {
        if inserted.insert(plan.key.clone()) {
            rows.push(TimelineRow::Fold(plan.row.clone()));
        }
    }
    (rows, owners, standalone)
}

fn push_plans(rows: &mut Vec<TimelineRow>, plans: &[&EndedPlan], inserted: &mut HashSet<String>) {
    for plan in plans {
        if inserted.insert(plan.key.clone()) {
            rows.push(TimelineRow::Fold(plan.row.clone()));
        }
    }
}

fn fold_tool_groups(
    rows: &[TimelineRow],
    infos: &HashMap<String, RunInfo>,
    open_folds: &BTreeSet<String>,
    standalone: &HashSet<String>,
) -> (Vec<TimelineRow>, HashMap<String, String>) {
    GroupPass::new(rows, infos, open_folds, standalone).run()
}

struct GroupPass<'a> {
    rows: &'a [TimelineRow],
    infos: &'a HashMap<String, RunInfo>,
    open_folds: &'a BTreeSet<String>,
    standalone: &'a HashSet<String>,
    active_run: Option<&'a str>,
    out: Vec<TimelineRow>,
    owners: HashMap<String, String>,
    skipped: HashSet<String>,
}

impl<'a> GroupPass<'a> {
    fn new(
        rows: &'a [TimelineRow],
        infos: &'a HashMap<String, RunInfo>,
        open_folds: &'a BTreeSet<String>,
        standalone: &'a HashSet<String>,
    ) -> Self {
        let active_run = infos
            .values()
            .filter(|info| info.active)
            .max_by_key(|info| info.ordinal)
            .map(|info| info.run_id.as_str());
        Self {
            rows,
            infos,
            open_folds,
            standalone,
            active_run,
            out: Vec::new(),
            owners: HashMap::new(),
            skipped: HashSet::new(),
        }
    }

    fn run(mut self) -> (Vec<TimelineRow>, HashMap<String, String>) {
        let mut index = 0;
        while index < self.rows.len() {
            let Some(row) = self.rows.get(index) else {
                break;
            };
            if self.standalone.contains(row.item_id()) {
                self.push_row(row);
                index += 1;
                continue;
            }
            let Some(tool) = group_tool(row) else {
                self.push_row(row);
                index += 1;
                continue;
            };
            let Some(run_id) = tool.run_id.as_deref() else {
                self.push_row(row);
                index += 1;
                continue;
            };
            let end = group_end(self.rows, index, run_id, self.standalone);
            if end.saturating_sub(index) < 2 {
                self.push_row(row);
                index += 1;
                continue;
            }
            self.add_group(index, end, run_id);
            index = end;
        }
        (self.out, self.owners)
    }

    fn add_group(&mut self, start: usize, end: usize, run_id: &str) {
        let group = group_rows(self.rows, start, end);
        let summary = group_summary(&group);
        let first_item = group
            .first()
            .map(|row| row.item_id.as_str())
            .unwrap_or_default();
        let key = fold_key(FOLD_KIND_GROUP, run_id, first_item);
        let open = group_is_open(self.open_folds, &key, run_id, &group);
        let active_end =
            self.active_run == Some(run_id) && group_at_run_end(self.rows, end, run_id);
        let note = if active_end {
            find_thinking_row(self.rows, run_id)
        } else {
            None
        };
        let (fold, hides_note) =
            build_group_fold(&key, run_id, &summary, &group, active_end, note.as_ref());
        if hides_note && let Some((note_id, _)) = &note {
            self.skipped.insert(note_id.clone());
            self.owners.insert(note_id.clone(), key.clone());
        }
        self.out.push(TimelineRow::Fold(fold));
        self.push_group_rows(start, end, &key, open);
    }

    fn push_group_rows(&mut self, start: usize, end: usize, key: &str, open: bool) {
        let Some(slice) = self.rows.get(start..end) else {
            return;
        };
        for row in slice {
            if open {
                self.push_row(row);
            } else {
                self.owners
                    .insert(row.item_id().to_string(), key.to_string());
            }
        }
    }

    fn push_row(&mut self, row: &TimelineRow) {
        if !self.skipped.contains(row.item_id()) {
            self.out.push(row.clone());
        }
    }
}

fn group_rows(rows: &[TimelineRow], start: usize, end: usize) -> Vec<&ToolRow> {
    rows.get(start..end)
        .map(|slice| slice.iter().filter_map(group_tool).collect())
        .unwrap_or_default()
}

fn group_is_open(
    open_folds: &BTreeSet<String>,
    key: &str,
    run_id: &str,
    group: &[&ToolRow],
) -> bool {
    if open_folds.contains(key) {
        return true;
    }
    let prefix = format!("{KEY_PREFIX}:{FOLD_KIND_GROUP}:{run_id}:");
    open_folds.iter().any(|open| {
        open.strip_prefix(&prefix)
            .is_some_and(|first| group.iter().any(|row| row.item_id == first))
    })
}

pub(crate) fn migrate_open_group_keys(
    base_rows: &[TimelineRow],
    open_folds: &mut BTreeSet<String>,
) {
    let descriptors = group_descriptors(base_rows);
    let keys: Vec<String> = open_folds.iter().cloned().collect();
    for key in keys {
        let Some(old_first) = group_key_first_item(&key) else {
            continue;
        };
        let Some((new_key, _)) = descriptors
            .iter()
            .find(|(_, members)| members.iter().any(|member| member == old_first))
        else {
            continue;
        };
        if new_key != &key {
            open_folds.remove(&key);
            open_folds.insert(new_key.clone());
        }
    }
}

fn group_key_first_item(key: &str) -> Option<&str> {
    let rest = key.strip_prefix("fold:group:")?;
    let (_, first) = rest.split_once(':')?;
    Some(first)
}

fn group_descriptors(base_rows: &[TimelineRow]) -> Vec<(String, Vec<String>)> {
    let mut result = Vec::new();
    let mut index = 0;
    while index < base_rows.len() {
        let Some(row) = base_rows.get(index) else {
            break;
        };
        let Some(tool) = group_tool(row) else {
            index += 1;
            continue;
        };
        let Some(run_id) = tool.run_id.as_deref() else {
            index += 1;
            continue;
        };
        let end = group_end(base_rows, index, run_id, &HashSet::new());
        if end.saturating_sub(index) >= 2 {
            let group = group_rows(base_rows, index, end);
            let first = group
                .first()
                .map(|row| row.item_id.as_str())
                .unwrap_or_default();
            let key = fold_key(FOLD_KIND_GROUP, run_id, first);
            let members = group.iter().map(|row| row.item_id.clone()).collect();
            result.push((key, members));
        }
        index = end;
    }
    result
}

fn group_summary(group: &[&ToolRow]) -> String {
    let types: Vec<&str> = group.iter().map(|row| kind_wire_type(row.kind)).collect();
    fold_counts_label(&types)
}

fn group_end(
    rows: &[TimelineRow],
    start: usize,
    run_id: &str,
    standalone: &HashSet<String>,
) -> usize {
    let mut end = start + 1;
    while let Some(next) = rows
        .get(end)
        .filter(|row| !standalone.contains(row.item_id()))
        .and_then(group_tool)
    {
        let same_run = next.run_id.as_deref() == Some(run_id);
        if same_run {
            end += 1;
        } else {
            break;
        }
    }
    end
}

fn build_group_fold(
    key: &str,
    run_id: &str,
    summary: &str,
    group: &[&ToolRow],
    active_end: bool,
    note: Option<&(String, String)>,
) -> (FoldRow, bool) {
    if active_end
        && let Some(display) = active_group_display(group, note.map(|(_, label)| label.as_str()))
    {
        let aria_label = if summary.is_empty() {
            display.label.clone()
        } else {
            format!("{}, {summary}", display.label)
        };
        return (
            FoldRow {
                item_id: key.to_string(),
                run_id: run_id.to_string(),
                kind: FoldKind::Group,
                label: display.label,
                aria_label,
                above: display.above,
                state_mark: display.state_mark,
                activity_note: display.note_control,
            },
            display.hides_note,
        );
    }
    (
        FoldRow {
            item_id: key.to_string(),
            run_id: run_id.to_string(),
            kind: FoldKind::Group,
            label: summary.to_string(),
            aria_label: summary.to_string(),
            above: None,
            state_mark: None,
            activity_note: false,
        },
        false,
    )
}

pub fn active_group_display(
    group: &[&ToolRow],
    note_label: Option<&str>,
) -> Option<ActiveGroupDisplay> {
    if group.len() < 2 {
        return None;
    }
    let last = group.last().copied()?;
    if last.kind != ToolRowKind::Error && tool_failed(last) {
        return Some(ActiveGroupDisplay {
            label: note_label.unwrap_or(texts::THINKING_WORKING).to_string(),
            above: None,
            state_mark: None,
            note_control: true,
            hides_note: true,
        });
    }
    let selected = group
        .iter()
        .rev()
        .find(|row| row.item_status.as_deref() == Some(STATUS_RUNNING))
        .copied()
        .unwrap_or(last);
    if selected.kind == ToolRowKind::Reasoning {
        return Some(thought_group_display(selected));
    }
    Some(ActiveGroupDisplay {
        label: selected.label.clone(),
        above: last_thought_text(group),
        state_mark: selected_mark(selected),
        note_control: false,
        hides_note: false,
    })
}

fn thought_group_display(selected: &ToolRow) -> ActiveGroupDisplay {
    let status = selected.item_status.as_deref();
    let active = matches!(status, Some(STATUS_RUNNING) | Some(STATUS_COMPLETED));
    let thought = selected.thought.as_deref().filter(|text| !text.is_empty());
    let label = thought
        .map(str::to_string)
        .unwrap_or_else(|| selected.label.clone());
    let state_mark = if thought.is_some() && active {
        Some(ToolStateMark::Running)
    } else {
        selected.state_mark
    };
    ActiveGroupDisplay {
        label,
        above: None,
        state_mark,
        note_control: false,
        hides_note: false,
    }
}

fn selected_mark(selected: &ToolRow) -> Option<ToolStateMark> {
    match selected.item_status.as_deref() {
        Some(STATUS_RUNNING) => selected.state_mark.or(Some(ToolStateMark::Running)),
        Some(STATUS_COMPLETED) => Some(ToolStateMark::Running),
        Some(STATUS_CANCELLED | STATUS_INTERRUPTED | STATUS_DECLINED | STATUS_STOPPED) => {
            Some(ToolStateMark::Stopped)
        }
        Some(STATUS_FAILED) => Some(ToolStateMark::Failed),
        _ => selected.state_mark,
    }
}

fn last_thought_text(group: &[&ToolRow]) -> Option<String> {
    group.iter().rev().find_map(|row| {
        if row.kind != ToolRowKind::Reasoning {
            return None;
        }
        row.thought
            .as_deref()
            .filter(|text| !text.is_empty())
            .map(str::to_string)
    })
}

fn group_at_run_end(rows: &[TimelineRow], end: usize, run_id: &str) -> bool {
    rows.iter().skip(end).all(|row| {
        if row_run_id(row) != Some(run_id) {
            return true;
        }
        matches!(
            row,
            TimelineRow::Tool(tool)
                if matches!(tool.kind, ToolRowKind::Status | ToolRowKind::Thinking)
        )
    })
}

fn find_thinking_row(rows: &[TimelineRow], run_id: &str) -> Option<(String, String)> {
    rows.iter().rev().find_map(|row| match row {
        TimelineRow::Tool(tool)
            if tool.kind == ToolRowKind::Thinking && tool.run_id.as_deref() == Some(run_id) =>
        {
            Some((tool.item_id.clone(), tool.label.clone()))
        }
        _ => None,
    })
}

fn group_tool(row: &TimelineRow) -> Option<&ToolRow> {
    let TimelineRow::Tool(tool) = row else {
        return None;
    };
    is_group_member(tool.kind).then_some(tool)
}

fn is_group_member(kind: ToolRowKind) -> bool {
    kind.is_tool_activity() || kind == ToolRowKind::Error
}

fn tool_failed(tool: &ToolRow) -> bool {
    tool.item_status.as_deref() == Some(STATUS_FAILED)
        || tool.state_mark == Some(ToolStateMark::Failed)
}

fn kind_wire_type(kind: ToolRowKind) -> &'static str {
    match kind {
        ToolRowKind::Command => "command",
        ToolRowKind::FileRead => "file_read",
        ToolRowKind::FileChange => "file_change",
        ToolRowKind::Search => "search",
        ToolRowKind::WebSearch => "web_search",
        ToolRowKind::Reasoning => "reasoning",
        ToolRowKind::Error => "error",
        _ => "other_tool",
    }
}

fn row_run_id(row: &TimelineRow) -> Option<&str> {
    match row {
        TimelineRow::User(message) | TimelineRow::Assistant(message) => message.run_id.as_deref(),
        TimelineRow::Tool(tool) => tool.run_id.as_deref(),
        TimelineRow::Approval(approval) => approval.run_id.as_deref(),
        TimelineRow::Fold(fold) => Some(fold.run_id.as_str()),
    }
}

fn text_field<'a>(value: &'a Value, field: &str) -> Option<&'a str> {
    value.get(field).and_then(Value::as_str)
}

#[cfg(test)]
#[path = "timeline_folds_tests.rs"]
mod tests;
