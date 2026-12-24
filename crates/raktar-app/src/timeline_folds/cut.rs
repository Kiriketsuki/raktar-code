//! Cut-work fold planning for superseded attempts of a run. Spec 11 B80.

use std::collections::{BTreeSet, HashMap, HashSet};

use serde_json::Value;

use crate::fold_texts::{CUT_WORK_LABEL, cut_work_key};
use crate::route_view::ItemOverrides;
use crate::thread_status::{STATUS_COMPLETED, STATUS_FAILED, STATUS_QUEUED};
use crate::timeline_rows::TimelineRow;
use crate::tool_rows::ToolRowKind;

use super::split::{ItemTimeLookup, row_end_time};
use super::{FoldKind, FoldRow, row_run_id, text_field};

const RUN_ID_FIELD: &str = "run_id";
const STATUS_FIELD: &str = "status";
const ATTEMPTS_FIELD: &str = "attempts";
const ATTEMPT_ID_FIELD: &str = "attempt_id";
const ITEM_ID_FIELD: &str = "item_id";
const ATTEMPT_STATUS_SUPERSEDED: &str = "superseded";

pub(super) struct ItemAttemptLookup<'a> {
    overrides: Option<&'a ItemOverrides>,
    by_id: HashMap<&'a str, Option<&'a str>>,
}

impl<'a> ItemAttemptLookup<'a> {
    pub(super) fn new(items: &'a [Value], overrides: Option<&'a ItemOverrides>) -> Self {
        let mut by_id = HashMap::with_capacity(items.len());
        for item in items {
            if let Some(id) = text_field(item, ITEM_ID_FIELD) {
                by_id.insert(id, item_attempt_id(item));
            }
        }
        Self { overrides, by_id }
    }

    pub(super) fn attempt_id(&self, id: &str) -> Option<&str> {
        if let Some(item) = self.overrides.and_then(|overrides| overrides.get(id)) {
            return item_attempt_id(item);
        }
        self.by_id.get(id).copied().flatten()
    }
}

fn item_attempt_id(item: &Value) -> Option<&str> {
    text_field(item, ATTEMPT_ID_FIELD).filter(|value| !value.is_empty())
}

pub(super) struct CutOutcome {
    pub(super) rows: Vec<TimelineRow>,
    pub(super) owners: HashMap<String, String>,
    pub(super) standalone: HashSet<String>,
    pub(super) members: HashSet<String>,
    pub(super) end_times: HashMap<String, i64>,
}

struct CutPlan {
    key: String,
    anchor: String,
    row: FoldRow,
    members: HashSet<String>,
    open: bool,
    end_time: Option<i64>,
}

pub(super) fn fold_cut_attempts(
    base_rows: &[TimelineRow],
    runs: &[Value],
    attempts: &ItemAttemptLookup<'_>,
    item_times: &mut ItemTimeLookup<'_>,
    open_folds: &BTreeSet<String>,
) -> CutOutcome {
    let superseded = superseded_attempts(runs);
    if superseded.is_empty() {
        return CutOutcome {
            rows: base_rows.to_vec(),
            owners: HashMap::new(),
            standalone: HashSet::new(),
            members: HashSet::new(),
            end_times: HashMap::new(),
        };
    }
    let plans = build_cut_plans(base_rows, &superseded, attempts, item_times, open_folds);
    apply_cut_plans(base_rows, plans)
}

fn superseded_attempts(runs: &[Value]) -> HashSet<(&str, &str)> {
    let mut result = HashSet::new();
    for run in runs {
        let Some(run_id) = text_field(run, RUN_ID_FIELD) else {
            continue;
        };
        let status = text_field(run, STATUS_FIELD).unwrap_or("");
        if status == STATUS_FAILED || status == STATUS_QUEUED {
            continue;
        }
        let Some(attempts) = run.get(ATTEMPTS_FIELD).and_then(Value::as_array) else {
            continue;
        };
        for attempt in attempts {
            if text_field(attempt, STATUS_FIELD) != Some(ATTEMPT_STATUS_SUPERSEDED) {
                continue;
            }
            if let Some(attempt_id) = text_field(attempt, ATTEMPT_ID_FIELD)
                && !attempt_id.is_empty()
            {
                result.insert((run_id, attempt_id));
            }
        }
    }
    result
}

fn build_cut_plans(
    base_rows: &[TimelineRow],
    superseded: &HashSet<(&str, &str)>,
    attempts: &ItemAttemptLookup<'_>,
    item_times: &mut ItemTimeLookup<'_>,
    open_folds: &BTreeSet<String>,
) -> Vec<CutPlan> {
    let mut grouped: HashMap<(&str, &str), Vec<&TimelineRow>> = HashMap::new();
    let mut order: Vec<(&str, &str)> = Vec::new();
    for row in base_rows {
        if !can_enter_cut_fold(row) {
            continue;
        }
        let Some(run_id) = row_run_id(row) else {
            continue;
        };
        let Some(attempt_id) = attempts.attempt_id(row.item_id()) else {
            continue;
        };
        let key = (run_id, attempt_id);
        if !superseded.contains(&key) {
            continue;
        }
        if !grouped.contains_key(&key) {
            order.push(key);
        }
        grouped.entry(key).or_default().push(row);
    }
    let mut plans = Vec::new();
    for key in order {
        let Some(rows) = grouped.get(&key) else {
            continue;
        };
        if let Some(plan) = plan_for_attempt(key.0, key.1, rows, item_times, open_folds) {
            plans.push(plan);
        }
    }
    plans
}

fn plan_for_attempt(
    run_id: &str,
    attempt_id: &str,
    rows: &[&TimelineRow],
    item_times: &mut ItemTimeLookup<'_>,
    open_folds: &BTreeSet<String>,
) -> Option<CutPlan> {
    let first = rows.first()?;
    if ended_with_complete_answer(rows) {
        return None;
    }
    let key = cut_work_key(run_id, attempt_id);
    let open = open_folds.contains(&key);
    let mut end_time = None;
    let mut members = HashSet::with_capacity(rows.len());
    for row in rows {
        members.insert(row.item_id().to_string());
        let row_time = row_end_time(row, item_times, None);
        end_time = max_time(end_time, row_time);
    }
    let row = FoldRow {
        item_id: key.clone(),
        run_id: run_id.to_string(),
        kind: FoldKind::CutWork,
        label: CUT_WORK_LABEL.to_string(),
        aria_label: CUT_WORK_LABEL.to_string(),
        above: None,
        state_mark: None,
        activity_note: false,
    };
    Some(CutPlan {
        key,
        anchor: first.item_id().to_string(),
        row,
        members,
        open,
        end_time,
    })
}

fn can_enter_cut_fold(row: &TimelineRow) -> bool {
    match row {
        TimelineRow::User(_) | TimelineRow::Fold(_) => false,
        TimelineRow::Assistant(_) => true,
        TimelineRow::Approval(approval) => !approval.shows_card(),
        TimelineRow::Tool(tool) => !matches!(
            tool.kind,
            ToolRowKind::Notice
                | ToolRowKind::Status
                | ToolRowKind::Thinking
                | ToolRowKind::InterruptedRun
        ),
    }
}

fn ended_with_complete_answer(rows: &[&TimelineRow]) -> bool {
    matches!(
        rows.last(),
        Some(TimelineRow::Assistant(message))
            if message.status == STATUS_COMPLETED && !message.empty_response
    )
}

fn apply_cut_plans(base_rows: &[TimelineRow], plans: Vec<CutPlan>) -> CutOutcome {
    let mut before: HashMap<String, Vec<FoldRow>> = HashMap::new();
    let mut owners = HashMap::new();
    let mut standalone = HashSet::new();
    let mut members = HashSet::new();
    let mut end_times = HashMap::new();
    for plan in plans {
        before
            .entry(plan.anchor.clone())
            .or_default()
            .push(plan.row);
        if let Some(time) = plan.end_time {
            end_times.insert(plan.key.clone(), time);
        }
        for member in plan.members {
            if !plan.open {
                owners.insert(member.clone(), plan.key.clone());
            }
            standalone.insert(member.clone());
            members.insert(member);
        }
    }
    let mut rows = Vec::with_capacity(base_rows.len());
    for row in base_rows {
        let id = row.item_id();
        if let Some(folds) = before.remove(id) {
            for fold in folds {
                rows.push(TimelineRow::Fold(fold));
            }
        }
        if !owners.contains_key(id) {
            rows.push(row.clone());
        }
    }
    CutOutcome {
        rows,
        owners,
        standalone,
        members,
        end_times,
    }
}

fn max_time(left: Option<i64>, right: Option<i64>) -> Option<i64> {
    match (left, right) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    }
}
