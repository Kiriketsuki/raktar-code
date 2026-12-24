//! Cut-work fold planning for superseded attempts of a run. Spec 11 B80.

use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap, HashSet};

use serde_json::Value;

use crate::fold_texts::{CUT_WORK_LABEL, cut_work_key, parse_timestamp_seconds};
use crate::route_view::ItemOverrides;
use crate::thread_status::{STATUS_FAILED, STATUS_QUEUED, STATUS_WAITING};
use crate::timeline_rows::TimelineRow;
use crate::tool_rows::{KnownItemType, ToolRowKind};

use super::{FoldKind, FoldRow, row_run_id, text_field};

const RUN_ID_FIELD: &str = "run_id";
const STATUS_FIELD: &str = "status";
const ATTEMPTS_FIELD: &str = "attempts";
const ATTEMPT_ID_FIELD: &str = "attempt_id";
const ITEM_ID_FIELD: &str = "item_id";
const TYPE_FIELD: &str = "type";
const BODY_FIELD: &str = "body";
const ROLE_FIELD: &str = "role";
const ITEM_TYPE_MESSAGE: &str = "message";
const ROLE_USER: &str = "user";
const ROLE_ASSISTANT: &str = "assistant";
const ATTEMPT_STATUS_SUPERSEDED: &str = "superseded";

pub(super) struct ItemAttemptLookup<'a> {
    items: &'a [Value],
    overrides: Option<&'a ItemOverrides>,
    target_runs: HashSet<&'a str>,
    by_id: Option<HashMap<&'a str, Option<&'a str>>>,
    #[cfg(test)]
    lookups: usize,
}

impl<'a> ItemAttemptLookup<'a> {
    pub(super) fn new(
        items: &'a [Value],
        overrides: Option<&'a ItemOverrides>,
        target_runs: HashSet<&'a str>,
    ) -> Self {
        Self {
            items,
            overrides,
            target_runs,
            by_id: None,
            #[cfg(test)]
            lookups: 0,
        }
    }

    pub(super) fn attempt_id(&mut self, id: &str) -> Option<&'a str> {
        #[cfg(test)]
        {
            self.lookups = self.lookups.saturating_add(1);
        }
        if let Some(item) = self.overrides.and_then(|overrides| overrides.get(id)) {
            return item_attempt_id(item);
        }
        let target_runs = &self.target_runs;
        let by_id = self
            .by_id
            .get_or_insert_with(|| index_attempts(self.items, target_runs));
        by_id.get(id).copied().flatten()
    }

    #[cfg(test)]
    pub(super) fn is_built(&self) -> bool {
        self.by_id.is_some()
    }

    #[cfg(test)]
    pub(super) fn lookup_count(&self) -> usize {
        self.lookups
    }

    #[cfg(test)]
    pub(super) fn indexed_count(&self) -> usize {
        self.by_id.as_ref().map_or(0, HashMap::len)
    }
}

fn index_attempts<'a>(
    items: &'a [Value],
    target_runs: &HashSet<&str>,
) -> HashMap<&'a str, Option<&'a str>> {
    let mut by_id = HashMap::new();
    for item in items {
        let Some(run_id) = text_field(item, RUN_ID_FIELD) else {
            continue;
        };
        if !target_runs.contains(run_id) {
            continue;
        }
        if let Some(id) = text_field(item, ITEM_ID_FIELD) {
            by_id.insert(id, item_attempt_id(item));
        }
    }
    by_id
}

fn item_attempt_id(item: &Value) -> Option<&str> {
    text_field(item, ATTEMPT_ID_FIELD).filter(|value| !value.is_empty())
}

pub(super) fn superseded_run_ids(runs: &[Value]) -> HashSet<&str> {
    let mut result = HashSet::new();
    for run in runs {
        let Some(run_id) = text_field(run, RUN_ID_FIELD) else {
            continue;
        };
        if run_has_superseded_attempt(run) {
            result.insert(run_id);
        }
    }
    result
}

fn run_has_superseded_attempt(run: &Value) -> bool {
    let Some(attempts) = run.get(ATTEMPTS_FIELD).and_then(Value::as_array) else {
        return false;
    };
    attempts.iter().any(|attempt| {
        text_field(attempt, STATUS_FIELD) == Some(ATTEMPT_STATUS_SUPERSEDED)
            && item_attempt_id(attempt).is_some()
    })
}

pub(super) fn collect_run_superseded<'a>(
    run: &'a Value,
    run_id: &'a str,
    status: &str,
    cut_runs: &mut HashSet<&'a str>,
    cut_superseded: &mut HashSet<(&'a str, &'a str)>,
    superseded_runs: &mut HashSet<&'a str>,
) {
    let Some(attempts) = run.get(ATTEMPTS_FIELD).and_then(Value::as_array) else {
        return;
    };
    let allows_cut = status != STATUS_FAILED && status != STATUS_QUEUED;
    for attempt in attempts {
        if text_field(attempt, STATUS_FIELD) != Some(ATTEMPT_STATUS_SUPERSEDED) {
            continue;
        }
        let Some(attempt_id) = item_attempt_id(attempt) else {
            continue;
        };
        superseded_runs.insert(run_id);
        if allows_cut {
            cut_runs.insert(run_id);
            cut_superseded.insert((run_id, attempt_id));
        }
    }
}

pub(super) struct CutMemberTime {
    pub(super) item_id: String,
    pub(super) row_time: Option<i64>,
}

pub(super) struct CutOutcome<'a> {
    pub(super) rows: Cow<'a, [TimelineRow]>,
    pub(super) owners: HashMap<String, String>,
    pub(super) standalone: HashSet<String>,
    pub(super) members: HashSet<String>,
    pub(super) member_times: HashMap<String, Vec<CutMemberTime>>,
}

struct CutPlan {
    key: String,
    anchor: String,
    row: FoldRow,
    members: HashSet<String>,
    member_times: Vec<CutMemberTime>,
    open: bool,
}

pub(super) fn fold_cut_attempts<'a>(
    base_rows: &'a [TimelineRow],
    cut_runs: &HashSet<&str>,
    cut_superseded: &HashSet<(&str, &str)>,
    attempts: &mut ItemAttemptLookup<'_>,
    open_folds: &BTreeSet<String>,
) -> CutOutcome<'a> {
    if cut_superseded.is_empty() {
        return empty_cut_outcome(base_rows);
    }
    let plans = build_cut_plans(base_rows, cut_runs, cut_superseded, attempts, open_folds);
    if plans.is_empty() {
        return empty_cut_outcome(base_rows);
    }
    apply_cut_plans(base_rows, plans)
}

fn empty_cut_outcome(base_rows: &[TimelineRow]) -> CutOutcome<'_> {
    CutOutcome {
        rows: Cow::Borrowed(base_rows),
        owners: HashMap::new(),
        standalone: HashSet::new(),
        members: HashSet::new(),
        member_times: HashMap::new(),
    }
}

fn build_cut_plans<'r, 'i>(
    base_rows: &'r [TimelineRow],
    cut_runs: &HashSet<&str>,
    cut_superseded: &HashSet<(&str, &str)>,
    attempts: &mut ItemAttemptLookup<'i>,
    open_folds: &BTreeSet<String>,
) -> Vec<CutPlan> {
    let mut grouped: HashMap<(&'r str, &'i str), Vec<&'r TimelineRow>> = HashMap::new();
    let mut order: Vec<(&'r str, &'i str)> = Vec::new();
    let mut sealed: HashSet<(&'r str, &'i str)> = HashSet::new();
    for row in base_rows {
        if let TimelineRow::User(message) = row {
            seal_started_attempts(
                message.run_id.as_deref(),
                grouped.keys().copied(),
                &mut sealed,
            );
            continue;
        }
        let Some(key) = cut_member_key(row, cut_runs, cut_superseded, &sealed, attempts) else {
            continue;
        };
        if !grouped.contains_key(&key) {
            order.push(key);
        }
        grouped.entry(key).or_default().push(row);
    }
    order
        .into_iter()
        .filter_map(|key| {
            let rows = grouped.get(&key)?;
            plan_for_attempt(key.0, key.1, rows, open_folds)
        })
        .collect()
}

fn cut_member_key<'r, 'i>(
    row: &'r TimelineRow,
    cut_runs: &HashSet<&str>,
    cut_superseded: &HashSet<(&str, &str)>,
    sealed: &HashSet<(&'r str, &'i str)>,
    attempts: &mut ItemAttemptLookup<'i>,
) -> Option<(&'r str, &'i str)> {
    if !can_enter_cut_fold(row) {
        return None;
    }
    let run_id = row_run_id(row)?;
    if !cut_runs.contains(run_id) {
        return None;
    }
    let attempt_id = attempts.attempt_id(row.item_id())?;
    let key = (run_id, attempt_id);
    if sealed.contains(&key) || !cut_superseded.contains(&(run_id, attempt_id)) {
        return None;
    }
    Some(key)
}

fn seal_started_attempts<'r, 'i>(
    run_id: Option<&str>,
    started: impl Iterator<Item = (&'r str, &'i str)>,
    sealed: &mut HashSet<(&'r str, &'i str)>,
) {
    for key in started {
        if run_id.is_none() || run_id == Some(key.0) {
            sealed.insert(key);
        }
    }
}

fn plan_for_attempt(
    run_id: &str,
    attempt_id: &str,
    rows: &[&TimelineRow],
    open_folds: &BTreeSet<String>,
) -> Option<CutPlan> {
    let first = rows.first()?;
    let key = cut_work_key(run_id, attempt_id);
    let open = open_folds.contains(&key);
    let mut members = HashSet::with_capacity(rows.len());
    let mut member_times = Vec::with_capacity(rows.len());
    for row in rows {
        let id = row.item_id().to_string();
        member_times.push(CutMemberTime {
            item_id: id.clone(),
            row_time: row_direct_time(row),
        });
        members.insert(id);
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
        member_times,
        open,
    })
}

fn row_direct_time(row: &TimelineRow) -> Option<i64> {
    match row {
        TimelineRow::Assistant(message) => {
            message.time.as_deref().and_then(parse_timestamp_seconds)
        }
        TimelineRow::Tool(tool) => tool.time.as_deref().and_then(parse_timestamp_seconds),
        TimelineRow::User(_) | TimelineRow::Approval(_) | TimelineRow::Fold(_) => None,
    }
}

fn can_enter_cut_fold(row: &TimelineRow) -> bool {
    match row {
        TimelineRow::User(_) | TimelineRow::Fold(_) => false,
        TimelineRow::Assistant(_) => true,
        TimelineRow::Approval(approval) => !approval.shows_card(),
        TimelineRow::Tool(tool) => !matches!(
            tool.kind,
            ToolRowKind::Error
                | ToolRowKind::Notice
                | ToolRowKind::Status
                | ToolRowKind::Thinking
                | ToolRowKind::InterruptedRun
        ),
    }
}

fn apply_cut_plans<'a>(base_rows: &'a [TimelineRow], plans: Vec<CutPlan>) -> CutOutcome<'a> {
    let mut before: HashMap<String, Vec<FoldRow>> = HashMap::new();
    let mut owners = HashMap::new();
    let mut standalone = HashSet::new();
    let mut members = HashSet::new();
    let mut member_times = HashMap::new();
    for plan in plans {
        before
            .entry(plan.anchor.clone())
            .or_default()
            .push(plan.row);
        member_times.insert(plan.key.clone(), plan.member_times);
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
        rows: Cow::Owned(rows),
        owners,
        standalone,
        members,
        member_times,
    }
}

/// Assistant message ids that stand inside a cut-work fold. Spec 11 B12 and B80.
pub(crate) fn cut_fold_assistant_ids<'a>(
    runs: &[Value],
    ordered: &[(u64, &'a Value)],
) -> HashSet<&'a str> {
    let mut cut_runs = HashSet::new();
    let mut cut_superseded = HashSet::new();
    let mut ignored = HashSet::new();
    for run in runs {
        let Some(run_id) = text_field(run, RUN_ID_FIELD) else {
            continue;
        };
        let status = text_field(run, STATUS_FIELD).unwrap_or("");
        collect_run_superseded(
            run,
            run_id,
            status,
            &mut cut_runs,
            &mut cut_superseded,
            &mut ignored,
        );
    }
    if cut_superseded.is_empty() {
        return HashSet::new();
    }
    collect_cut_assistant_ids(ordered, &cut_runs, &cut_superseded)
}

fn collect_cut_assistant_ids<'a>(
    ordered: &[(u64, &'a Value)],
    cut_runs: &HashSet<&str>,
    cut_superseded: &HashSet<(&str, &str)>,
) -> HashSet<&'a str> {
    let mut started: HashSet<(&str, &str)> = HashSet::new();
    let mut sealed: HashSet<(&str, &str)> = HashSet::new();
    let mut assistants = HashSet::new();
    for (_, item) in ordered {
        if is_user_message_item(item) {
            seal_started_attempts(
                text_field(item, RUN_ID_FIELD),
                started.iter().copied(),
                &mut sealed,
            );
            continue;
        }
        let Some(run_id) = text_field(item, RUN_ID_FIELD) else {
            continue;
        };
        if !cut_runs.contains(run_id) {
            continue;
        }
        let Some(attempt_id) = item_attempt_id(item) else {
            continue;
        };
        let key = (run_id, attempt_id);
        if sealed.contains(&key)
            || !cut_superseded.contains(&key)
            || !raw_item_enters_cut_fold(item)
        {
            continue;
        }
        started.insert(key);
        if is_assistant_message_item(item)
            && let Some(item_id) = text_field(item, ITEM_ID_FIELD)
        {
            assistants.insert(item_id);
        }
    }
    assistants
}

fn is_user_message_item(item: &Value) -> bool {
    text_field(item, TYPE_FIELD) == Some(ITEM_TYPE_MESSAGE)
        && item
            .get(BODY_FIELD)
            .and_then(|body| text_field(body, ROLE_FIELD))
            == Some(ROLE_USER)
}

fn is_assistant_message_item(item: &Value) -> bool {
    text_field(item, TYPE_FIELD) == Some(ITEM_TYPE_MESSAGE)
        && item
            .get(BODY_FIELD)
            .and_then(|body| text_field(body, ROLE_FIELD))
            == Some(ROLE_ASSISTANT)
}

fn raw_item_enters_cut_fold(item: &Value) -> bool {
    let Some(kind) = KnownItemType::from_wire(text_field(item, TYPE_FIELD).unwrap_or("")) else {
        return false;
    };
    match kind {
        KnownItemType::Message => is_assistant_message_item(item),
        KnownItemType::ApprovalRequest => text_field(item, STATUS_FIELD) != Some(STATUS_WAITING),
        KnownItemType::Error
        | KnownItemType::Notice
        | KnownItemType::ProposedPlan
        | KnownItemType::Request
        | KnownItemType::Tool => false,
        _ => true,
    }
}
