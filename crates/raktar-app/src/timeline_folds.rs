//! Pure second fold pass over finished timeline rows of spec 11 B18 to B20, B63, B64, B67 and B78 to B80.

use std::collections::{BTreeSet, HashMap, HashSet};

use serde_json::Value;

use crate::fold_texts::{ended_run_label, parse_timestamp_seconds, run_duration_seconds, run_key};
use crate::route_view::ItemOverrides;
use crate::thread_status::{
    STATUS_CANCELLED, STATUS_COMPLETED, STATUS_FAILED, STATUS_INTERRUPTED, STATUS_PREPARING,
    STATUS_RUNNING, STATUS_STARTING, run_has_started,
};
use crate::timeline_rows::TimelineRow;
use crate::tool_rows::{ToolRow, ToolRowKind, ToolStateMark};

const RUN_ID_FIELD: &str = "run_id";
const STATUS_FIELD: &str = "status";
const ORDINAL_FIELD: &str = "ordinal";
const USER_MESSAGE_ID_FIELD: &str = "user_message_id";
const STOPPED_BY_FIELD: &str = "stopped_by";
const STARTED_AT_FIELD: &str = "started_at";
const COMPLETED_AT_FIELD: &str = "completed_at";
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
    RunSplit,
    CutWork,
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
    started: bool,
    active: bool,
    ended: bool,
    stopped_by: Option<String>,
    duration: Option<u64>,
    completed_at: Option<i64>,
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
    fn build(base_rows: &'a [TimelineRow], cut_members: &HashSet<String>) -> Self {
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
                && !cut_members.contains(message.item_id.as_str())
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
    apply_folds_with_items(base_rows, runs, &[], None, open_folds)
}

pub fn apply_folds_with_items(
    base_rows: &[TimelineRow],
    runs: &[Value],
    items: &[Value],
    item_overrides: Option<&ItemOverrides>,
    open_folds: &BTreeSet<String>,
) -> FoldOutcome {
    let (infos, run_order) = run_infos(runs);
    let mut item_times = split::ItemTimeLookup::new(items, item_overrides);
    let mut attempts = cut::ItemAttemptLookup::new(items, item_overrides);
    let cut_outcome =
        cut::fold_cut_attempts(base_rows, runs, &mut attempts, &mut item_times, open_folds);
    let (plans, mut standalone) = ended_plans_with_cut(
        &cut_outcome.rows,
        &infos,
        &run_order,
        &cut_outcome.members,
        &cut_outcome.end_times,
        &mut item_times,
        open_folds,
    );
    let (run_rows, run_owners) = fold_ended_runs(&cut_outcome.rows, &plans);
    let mut owners = merge_owners(cut_outcome.owners, run_owners);
    standalone.extend(cut_outcome.standalone);
    let group_attempts = cut::runs_have_multiple_attempts(runs).then_some(&mut attempts);
    let (rows, group_owners) =
        fold_tool_groups(&run_rows, &infos, group_attempts, open_folds, &standalone);
    owners.extend(group_owners);
    FoldOutcome { rows, owners }
}

fn merge_owners(
    mut inner: HashMap<String, String>,
    outer: HashMap<String, String>,
) -> HashMap<String, String> {
    for owner in inner.values_mut() {
        if let Some(enclosing) = outer.get(owner.as_str()) {
            *owner = enclosing.clone();
        }
    }
    inner.extend(outer);
    inner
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
            started: run_value_started(run),
            stopped_by: text_field(run, STOPPED_BY_FIELD).map(str::to_string),
            duration: run_duration_seconds(run),
            completed_at: text_field(run, COMPLETED_AT_FIELD).and_then(parse_timestamp_seconds),
            user_message_id: text_field(run, USER_MESSAGE_ID_FIELD).map(str::to_string),
        };
        order.push(run_id.to_string());
        infos.insert(run_id.to_string(), info);
    }
    (infos, order)
}

pub(crate) fn run_value_started(run: &Value) -> bool {
    let status = text_field(run, STATUS_FIELD).unwrap_or("");
    run_has_started(status, text_field(run, STARTED_AT_FIELD))
}

fn is_work_status(status: &str) -> bool {
    matches!(status, STATUS_PREPARING | STATUS_STARTING | STATUS_RUNNING)
}

#[cfg(test)]
fn ended_plans(
    base_rows: &[TimelineRow],
    infos: &HashMap<String, RunInfo>,
    run_order: &[String],
    item_times: &mut split::ItemTimeLookup<'_>,
    open_folds: &BTreeSet<String>,
) -> (Vec<EndedPlan>, HashSet<String>) {
    ended_plans_with_cut(
        base_rows,
        infos,
        run_order,
        &HashSet::new(),
        &HashMap::new(),
        item_times,
        open_folds,
    )
}

fn ended_plans_with_cut(
    base_rows: &[TimelineRow],
    infos: &HashMap<String, RunInfo>,
    run_order: &[String],
    cut_members: &HashSet<String>,
    cut_end_times: &HashMap<String, i64>,
    item_times: &mut split::ItemTimeLookup<'_>,
    open_folds: &BTreeSet<String>,
) -> (Vec<EndedPlan>, HashSet<String>) {
    let index = RowIndex::build(base_rows, cut_members);
    let newest_run = run_order
        .iter()
        .filter_map(|run_id| infos.get(run_id))
        .filter(|info| info.started)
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
        let Some(rows) = index.rows_by_run.get(info.run_id.as_str()) else {
            continue;
        };
        let final_index = index.final_index_by_run.get(info.run_id.as_str()).copied();
        let first_row = index.first_row_by_run.get(info.run_id.as_str()).copied();
        // A stopped run folds later, while it is the presented run (spec 11 B20).
        let presented_stop = info.status == STATUS_INTERRUPTED
            && newest_run.is_some_and(|newest| newest.run_id == info.run_id);
        let (run_plans, run_standalone) = split::build_run_plans(
            &split::SplitPlanInput {
                info,
                rows,
                final_index,
                first_row,
                row_ids: &index.row_ids,
                open_folds,
                presented_stop,
                cut_members,
                cut_end_times,
            },
            item_times,
        );
        standalone.extend(run_standalone);
        plans.extend(run_plans);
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
    cut_members: &HashSet<String>,
) -> EndedVisibility {
    let keep = EndedVisibility {
        hidden: false,
        standalone: false,
    };
    let hide = EndedVisibility {
        hidden: true,
        standalone: false,
    };
    let alone = EndedVisibility {
        hidden: false,
        standalone: true,
    };
    if cut_members.contains(row.item_id()) {
        return hide;
    }
    let below_final = final_index.is_some_and(|final_index| index > final_index);
    match row {
        TimelineRow::User(_) => keep,
        TimelineRow::Fold(fold) => {
            if fold.kind == FoldKind::CutWork {
                hide
            } else {
                keep
            }
        }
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
            } else if below_final && approval.status == STATUS_FAILED {
                alone
            } else {
                hide
            }
        }
        TimelineRow::Tool(tool) => ended_tool_visibility(tool, below_final),
    }
}

fn ended_tool_visibility(tool: &ToolRow, below_final: bool) -> EndedVisibility {
    if tool.kind == ToolRowKind::Error {
        return EndedVisibility {
            hidden: false,
            standalone: true,
        };
    }
    let open_plan = tool.kind == ToolRowKind::Plan && tool.plan_open;
    if below_final && (tool_failed(tool) || tool_declined(tool) || open_plan) {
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
        if plan.row.kind == FoldKind::Run {
            owners.insert(
                format!("{STATUS_ID_PREFIX}{}", plan.row.run_id),
                plan.key.clone(),
            );
        }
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

mod cut;
mod group;
mod split;

#[cfg(test)]
use group::build_group_fold;
use group::fold_tool_groups;
pub(crate) use group::{group_key_first_item, migrate_open_group_keys};

fn tool_failed(tool: &ToolRow) -> bool {
    tool.item_status.as_deref() == Some(STATUS_FAILED)
        || tool.state_mark == Some(ToolStateMark::Failed)
}

fn tool_declined(tool: &ToolRow) -> bool {
    tool.item_status.as_deref() == Some(STATUS_DECLINED)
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

#[cfg(test)]
#[path = "timeline_folds_rule_tests.rs"]
mod rule_tests;

#[cfg(test)]
#[path = "timeline_folds_split_tests.rs"]
mod split_tests;

#[cfg(test)]
#[path = "timeline_folds_cut_tests.rs"]
mod cut_tests;

#[cfg(test)]
#[path = "timeline_folds_cut_extra_tests.rs"]
mod cut_extra_tests;
