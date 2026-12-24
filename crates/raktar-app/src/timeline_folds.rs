//! Pure second fold pass over finished timeline rows of spec 11 B18 to B20, B63, B64, B67 and B78.

use std::collections::{BTreeSet, HashMap, HashSet};

use serde_json::Value;

use crate::fold_texts::{
    FOLD_KIND_GROUP, KEY_PREFIX, ended_run_label, fold_counts_label, fold_key,
    run_duration_seconds, run_key,
};
use crate::thread_status::{
    STATUS_CANCELLED, STATUS_COMPLETED, STATUS_FAILED, STATUS_INTERRUPTED, STATUS_PREPARING,
    STATUS_RUNNING, STATUS_STARTING, STATUS_WAITING,
};
use crate::timeline_rows::TimelineRow;
use crate::tool_rows::{ToolRow, ToolRowKind, ToolStateMark};

const RUN_ID_FIELD: &str = "run_id";
const STATUS_FIELD: &str = "status";
const ORDINAL_FIELD: &str = "ordinal";
const USER_MESSAGE_ID_FIELD: &str = "user_message_id";
const STOPPED_BY_FIELD: &str = "stopped_by";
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

struct RowIndex<'a> {
    first_row_by_run: HashMap<&'a str, &'a str>,
    rows_by_run: HashMap<&'a str, Vec<(usize, &'a TimelineRow)>>,
    final_index_by_run: HashMap<&'a str, usize>,
    row_ids: HashSet<&'a str>,
}

impl<'a> RowIndex<'a> {
    fn build(base_rows: &'a [TimelineRow]) -> Self {
        let mut index = Self {
            first_row_by_run: HashMap::new(),
            rows_by_run: HashMap::new(),
            final_index_by_run: HashMap::new(),
            row_ids: HashSet::new(),
        };
        for (position, row) in base_rows.iter().enumerate() {
            index.row_ids.insert(row.item_id());
            let Some(run_id) = row_run_id(row) else {
                continue;
            };
            index
                .first_row_by_run
                .entry(run_id)
                .or_insert_with(|| row.item_id());
            index
                .rows_by_run
                .entry(run_id)
                .or_default()
                .push((position, row));
            if let TimelineRow::Assistant(message) = row
                && message.run_id.as_deref() == Some(run_id)
            {
                index.final_index_by_run.insert(run_id, position);
            }
        }
        index
    }
}

pub fn apply_folds(
    base_rows: &[TimelineRow],
    runs: &[Value],
    open_folds: &BTreeSet<String>,
) -> FoldOutcome {
    let (infos, run_order) = run_infos(runs);
    let (plans, standalone) = ended_plans(base_rows, &infos, &run_order, open_folds);
    let (run_rows, mut owners) = fold_ended_runs(base_rows, &plans);
    let (rows, group_owners) = fold_tool_groups(&run_rows, &infos, open_folds, &standalone);
    owners.extend(group_owners);
    FoldOutcome { rows, owners }
}

fn run_infos(runs: &[Value]) -> (HashMap<String, RunInfo>, Vec<String>) {
    let mut infos = HashMap::new();
    let mut order = Vec::new();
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
        order.push(run_id.to_string());
        infos.insert(run_id.to_string(), info);
    }
    (infos, order)
}

fn is_work_status(status: &str) -> bool {
    matches!(status, STATUS_PREPARING | STATUS_STARTING | STATUS_RUNNING)
}

fn ended_plans(
    base_rows: &[TimelineRow],
    infos: &HashMap<String, RunInfo>,
    run_order: &[String],
    open_folds: &BTreeSet<String>,
) -> (Vec<EndedPlan>, HashSet<String>) {
    let index = RowIndex::build(base_rows);
    let newest_run = run_order
        .iter()
        .filter_map(|run_id| infos.get(run_id))
        .max_by_key(|info| info.ordinal);
    let mut plans = Vec::new();
    let mut standalone = HashSet::new();
    for run_id in run_order {
        let Some(info) = infos.get(run_id) else {
            continue;
        };
        if !info.ended {
            continue;
        }
        if newest_run.is_some_and(|newest| newest.run_id.as_str() == info.run_id.as_str())
            && info.status == STATUS_INTERRUPTED
        {
            continue;
        }
        let Some(rows) = index.rows_by_run.get(info.run_id.as_str()) else {
            continue;
        };
        let final_index = index.final_index_by_run.get(info.run_id.as_str()).copied();
        let mut hidden = HashSet::new();
        for (index, row) in rows {
            let visibility = ended_row_visibility(row, *index, final_index);
            if visibility.hidden {
                hidden.insert(row.item_id().to_string());
            } else if visibility.standalone {
                standalone.insert(row.item_id().to_string());
            }
        }
        if hidden.is_empty() {
            continue;
        }
        let key = run_key(&info.run_id);
        let open = open_folds.contains(&key);
        let first_row = index.first_row_by_run.get(info.run_id.as_str()).copied();
        plans.push(EndedPlan {
            key: key.clone(),
            anchor: ended_anchor(info, first_row, &index.row_ids),
            hidden: if open { HashSet::new() } else { hidden },
            row: ended_fold_row(info, key),
        });
    }
    (plans, standalone)
}

fn ended_fold_row(info: &RunInfo, key: String) -> FoldRow {
    let label = ended_run_label(&info.status, info.stopped_by.as_deref(), info.duration);
    FoldRow {
        item_id: key,
        run_id: info.run_id.clone(),
        kind: FoldKind::Run,
        label: label.clone(),
        aria_label: label,
        above: None,
        state_mark: None,
        activity_note: false,
    }
}

#[derive(Clone, Copy)]
struct EndedVisibility {
    hidden: bool,
    standalone: bool,
}

fn ended_row_visibility(
    row: &TimelineRow,
    index: usize,
    final_index: Option<usize>,
) -> EndedVisibility {
    let keep = EndedVisibility {
        hidden: false,
        standalone: false,
    };
    let hide = EndedVisibility {
        hidden: true,
        standalone: false,
    };
    match row {
        TimelineRow::User(_) | TimelineRow::Fold(_) => keep,
        TimelineRow::Assistant(_) => {
            if final_index == Some(index) {
                keep
            } else {
                hide
            }
        }
        TimelineRow::Approval(approval) => {
            if approval.shows_card() {
                keep
            } else {
                hide
            }
        }
        TimelineRow::Tool(tool) => ended_tool_visibility(tool, index, final_index),
    }
}

fn ended_tool_visibility(
    tool: &ToolRow,
    index: usize,
    final_index: Option<usize>,
) -> EndedVisibility {
    if tool.kind == ToolRowKind::Error {
        return EndedVisibility {
            hidden: false,
            standalone: true,
        };
    }
    let below_final = final_index.is_some_and(|final_index| index > final_index);
    if below_final && (tool_failed(tool) || tool_declined(tool)) {
        return EndedVisibility {
            hidden: false,
            standalone: true,
        };
    }
    match tool.kind {
        ToolRowKind::Plan
        | ToolRowKind::Command
        | ToolRowKind::FileRead
        | ToolRowKind::FileChange
        | ToolRowKind::Search
        | ToolRowKind::WebSearch
        | ToolRowKind::OtherTool
        | ToolRowKind::Reasoning => EndedVisibility {
            hidden: true,
            standalone: false,
        },
        ToolRowKind::Notice
        | ToolRowKind::Status
        | ToolRowKind::Thinking
        | ToolRowKind::InterruptedRun
        | ToolRowKind::Error => EndedVisibility {
            hidden: false,
            standalone: false,
        },
    }
}

fn ended_anchor(info: &RunInfo, first_row: Option<&str>, row_ids: &HashSet<&str>) -> FoldAnchor {
    if let Some(user_message_id) = &info.user_message_id
        && row_ids.contains(user_message_id.as_str())
    {
        return FoldAnchor::AfterRow(user_message_id.clone());
    }
    first_row
        .map(|row| FoldAnchor::BeforeRow(row.to_string()))
        .unwrap_or(FoldAnchor::BeforeRow(info.run_id.clone()))
}

fn fold_ended_runs(
    base_rows: &[TimelineRow],
    plans: &[EndedPlan],
) -> (Vec<TimelineRow>, HashMap<String, String>) {
    let mut owners = HashMap::new();
    let mut before: HashMap<&str, Vec<&EndedPlan>> = HashMap::new();
    let mut after: HashMap<&str, Vec<&EndedPlan>> = HashMap::new();
    for plan in plans {
        owners.insert(
            format!("{STATUS_ID_PREFIX}{}", plan.row.run_id),
            plan.key.clone(),
        );
        match &plan.anchor {
            FoldAnchor::AfterRow(id) => after.entry(id.as_str()).or_default().push(plan),
            FoldAnchor::BeforeRow(id) => before.entry(id.as_str()).or_default().push(plan),
        }
    }
    let mut rows = Vec::new();
    let mut inserted = HashSet::new();
    let hidden_owner: HashMap<&str, &str> = plans
        .iter()
        .flat_map(|plan| {
            plan.hidden
                .iter()
                .map(move |hidden| (hidden.as_str(), plan.key.as_str()))
        })
        .collect();
    for (hidden, key) in &hidden_owner {
        owners.insert((*hidden).to_string(), (*key).to_string());
    }
    for row in base_rows {
        let id = row.item_id();
        if let Some(list) = before.get(id) {
            push_plans(&mut rows, list, &mut inserted);
        }
        if !hidden_owner.contains_key(id) {
            rows.push(row.clone());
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
    (rows, owners)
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
            let Some(member) = group_member(row) else {
                self.push_row(row);
                index += 1;
                continue;
            };
            let Some(run_id) = member.run_id() else {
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
        let first_item = group.first().map(GroupMember::item_id).unwrap_or_default();
        let key = fold_key(FOLD_KIND_GROUP, run_id, first_item);
        let open = group_is_open(self.open_folds, &key, run_id, &group);
        let active_end =
            self.active_run == Some(run_id) && group_at_run_end(self.rows, end, run_id);
        let note = if active_end {
            find_thinking_row(self.rows, run_id)
        } else {
            None
        };
        let tools = group_tools(&group);
        let (fold, hides_note) =
            build_group_fold(&key, run_id, &summary, &tools, active_end, note.as_ref());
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

enum GroupMember<'a> {
    Tool(&'a ToolRow),
    Approval(&'a crate::approval_card::ApprovalRow),
}

impl GroupMember<'_> {
    fn run_id(&self) -> Option<&str> {
        match self {
            Self::Tool(tool) => tool.run_id.as_deref(),
            Self::Approval(approval) => approval.run_id.as_deref(),
        }
    }

    fn item_id(&self) -> &str {
        match self {
            Self::Tool(tool) => tool.item_id.as_str(),
            Self::Approval(approval) => approval.item_id.as_str(),
        }
    }

    fn as_tool(&self) -> Option<&ToolRow> {
        match self {
            Self::Tool(tool) => Some(tool),
            Self::Approval(_) => None,
        }
    }
}

fn group_rows(rows: &[TimelineRow], start: usize, end: usize) -> Vec<GroupMember<'_>> {
    rows.get(start..end)
        .map(|slice| slice.iter().filter_map(group_member).collect())
        .unwrap_or_default()
}

fn group_tools(group: &[GroupMember<'_>]) -> Vec<&ToolRow> {
    group.iter().filter_map(GroupMember::as_tool).collect()
}

fn group_is_open(
    open_folds: &BTreeSet<String>,
    key: &str,
    run_id: &str,
    group: &[GroupMember<'_>],
) -> bool {
    if open_folds.contains(key) {
        return true;
    }
    let prefix = format!("{KEY_PREFIX}:{FOLD_KIND_GROUP}:{run_id}:");
    open_folds.iter().any(|open| {
        open.strip_prefix(&prefix)
            .is_some_and(|first| group.iter().any(|member| member.item_id() == first))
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
        let Some(member) = group_member(row) else {
            index += 1;
            continue;
        };
        let Some(run_id) = member.run_id() else {
            index += 1;
            continue;
        };
        let end = group_end(base_rows, index, run_id, &HashSet::new());
        if end.saturating_sub(index) >= 2 {
            let group = group_rows(base_rows, index, end);
            let first = group.first().map(GroupMember::item_id).unwrap_or_default();
            let key = fold_key(FOLD_KIND_GROUP, run_id, first);
            let members = group
                .iter()
                .map(|member| member.item_id().to_string())
                .collect();
            result.push((key, members));
        }
        index = end;
    }
    result
}

fn group_summary(group: &[GroupMember<'_>]) -> String {
    let calls: Vec<&str> = group
        .iter()
        .filter_map(GroupMember::as_tool)
        .filter(|row| row.kind != ToolRowKind::Reasoning)
        .map(|row| kind_wire_type(row.kind))
        .collect();
    if !calls.is_empty() {
        return fold_counts_label(&calls);
    }
    let others: Vec<&str> = group
        .iter()
        .filter_map(|member| match member {
            GroupMember::Tool(row) if row.kind == ToolRowKind::Reasoning => Some("reasoning"),
            GroupMember::Approval(_) => Some("request"),
            _ => None,
        })
        .collect();
    fold_counts_label(&others)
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
        .and_then(group_member)
    {
        let same_run = next.run_id() == Some(run_id);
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
        let note_label = note_label?;
        return Some(ActiveGroupDisplay {
            label: note_label.to_string(),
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

fn group_member(row: &TimelineRow) -> Option<GroupMember<'_>> {
    if let TimelineRow::Approval(approval) = row {
        return (approval.status != STATUS_WAITING).then_some(GroupMember::Approval(approval));
    }
    let TimelineRow::Tool(tool) = row else {
        return None;
    };
    is_group_member(tool.kind).then_some(GroupMember::Tool(tool))
}

fn is_group_member(kind: ToolRowKind) -> bool {
    kind.is_tool_activity()
}

fn tool_failed(tool: &ToolRow) -> bool {
    tool.item_status.as_deref() == Some(STATUS_FAILED)
        || tool.state_mark == Some(ToolStateMark::Failed)
}

fn tool_declined(tool: &ToolRow) -> bool {
    tool.item_status.as_deref() == Some(STATUS_DECLINED)
}

fn kind_wire_type(kind: ToolRowKind) -> &'static str {
    match kind {
        ToolRowKind::Command => "command",
        ToolRowKind::FileRead => "file_read",
        ToolRowKind::FileChange => "file_change",
        ToolRowKind::Search => "search",
        ToolRowKind::WebSearch => "web_search",
        ToolRowKind::Reasoning => "reasoning",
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
