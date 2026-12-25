//! Split fold planning for an ended run with a message of the person. Spec 11 B79.

use super::*;

use crate::fold_texts::{
    duration_between_seconds, parse_timestamp_seconds, split_run_key, split_run_label,
};
use crate::route_view::ItemOverrides;
use crate::timeline_rows::MessageRow;

const ITEM_ID_FIELD: &str = "item_id";
const BODY_FIELD: &str = "body";
const CREATED_AT_FIELD: &str = "created_at";
const UPDATED_AT_FIELD: &str = "updated_at";

struct RunSegment<'a> {
    message: Option<&'a MessageRow>,
    rows: Vec<&'a TimelineRow>,
    hidden: HashSet<String>,
}

pub(super) struct ItemTimeLookup<'a> {
    items: &'a [Value],
    overrides: Option<&'a ItemOverrides>,
    by_id: Option<HashMap<&'a str, &'a Value>>,
}

impl<'a> ItemTimeLookup<'a> {
    pub(super) fn new(items: &'a [Value], overrides: Option<&'a ItemOverrides>) -> Self {
        Self {
            items,
            overrides,
            by_id: None,
        }
    }

    fn end_time(&mut self, id: &str) -> Option<i64> {
        if let Some(item) = self.overrides.and_then(|overrides| overrides.get(id))
            && let Some(time) = item_end_time(item)
        {
            return Some(time);
        }
        let by_id = self.by_id.get_or_insert_with(|| index_items(self.items));
        by_id.get(id).and_then(|item| item_end_time(item))
    }

    #[cfg(test)]
    pub(super) fn is_built(&self) -> bool {
        self.by_id.is_some()
    }
}

fn index_items(items: &[Value]) -> HashMap<&str, &Value> {
    let mut map = HashMap::with_capacity(items.len());
    for item in items {
        if let Some(id) = text_field(item, ITEM_ID_FIELD) {
            map.insert(id, item);
        }
    }
    map
}

fn item_end_time(item: &Value) -> Option<i64> {
    let updated = text_field(item, UPDATED_AT_FIELD).and_then(parse_timestamp_seconds);
    let created = item
        .get(BODY_FIELD)
        .and_then(|body| text_field(body, CREATED_AT_FIELD))
        .and_then(parse_timestamp_seconds);
    max_time(updated, created)
}

pub(super) struct SplitPlanInput<'a> {
    pub(super) info: &'a RunInfo,
    pub(super) rows: &'a [(usize, &'a TimelineRow)],
    pub(super) final_index: Option<usize>,
    pub(super) first_row: Option<&'a str>,
    pub(super) row_ids: &'a HashSet<&'a str>,
    pub(super) tool_row_ids: &'a HashSet<&'a str>,
    pub(super) open_folds: &'a BTreeSet<String>,
    pub(super) presented_stop: bool,
    pub(super) cut_members: &'a HashSet<String>,
    pub(super) cut_member_times: &'a HashMap<String, Vec<cut::CutMemberTime>>,
}

pub(super) fn build_run_plans(
    input: &SplitPlanInput<'_>,
    item_times: &mut ItemTimeLookup<'_>,
) -> (Vec<EndedPlan>, HashSet<String>) {
    let (segments, standalone) = partition_segments(
        input.info,
        input.rows,
        input.final_index,
        input.cut_members,
        input.tool_row_ids,
    );
    let any_hidden = segments.iter().any(|segment| !segment.hidden.is_empty());
    if input.presented_stop || !any_hidden {
        return (Vec::new(), standalone);
    }
    let plans = plans_from_segments(input, segments, item_times);
    (plans, standalone)
}

fn partition_segments<'a>(
    info: &RunInfo,
    rows: &[(usize, &'a TimelineRow)],
    final_index: Option<usize>,
    cut_members: &HashSet<String>,
    tool_row_ids: &HashSet<&str>,
) -> (Vec<RunSegment<'a>>, HashSet<String>) {
    let mut segments = vec![empty_segment(None)];
    let mut standalone = HashSet::new();
    let mut seen_agent = false;
    for (index, row) in rows {
        if let TimelineRow::User(message) = row {
            let is_start = info.user_message_id.as_deref() == Some(message.item_id.as_str());
            if !is_start && seen_agent {
                segments.push(empty_segment(Some(message)));
            }
            continue;
        }
        if is_agent_row(row) {
            seen_agent = true;
        }
        let visibility = ended_row_visibility(row, *index, final_index, cut_members, tool_row_ids);
        if visibility.standalone {
            standalone.insert(row.item_id().to_string());
        }
        if let Some(current) = segments.last_mut() {
            current.rows.push(*row);
            if visibility.hidden {
                current.hidden.insert(row.item_id().to_string());
            }
        }
    }
    (segments, standalone)
}

fn empty_segment(message: Option<&MessageRow>) -> RunSegment<'_> {
    RunSegment {
        message,
        rows: Vec::new(),
        hidden: HashSet::new(),
    }
}

fn plans_from_segments(
    input: &SplitPlanInput<'_>,
    segments: Vec<RunSegment<'_>>,
    item_times: &mut ItemTimeLookup<'_>,
) -> Vec<EndedPlan> {
    let count = segments.len();
    let mut plans = Vec::new();
    for (seg_index, segment) in segments.into_iter().enumerate() {
        if seg_index == 0 {
            plans.push(first_run_plan(
                input.info,
                input.first_row,
                input.row_ids,
                segment.hidden,
                input.open_folds,
            ));
            continue;
        }
        let Some(message) = segment.message else {
            continue;
        };
        if segment.hidden.is_empty() {
            continue;
        }
        let is_last = seg_index + 1 == count;
        plans.push(split_run_plan(
            input.info,
            message,
            &segment,
            is_last,
            input.cut_member_times,
            item_times,
            input.open_folds,
        ));
    }
    plans
}

fn first_run_plan(
    info: &RunInfo,
    first_row: Option<&str>,
    row_ids: &HashSet<&str>,
    hidden: HashSet<String>,
    open_folds: &BTreeSet<String>,
) -> EndedPlan {
    let key = run_key(&info.run_id);
    let open = open_folds.contains(&key);
    EndedPlan {
        key: key.clone(),
        anchor: ended_anchor(info, first_row, row_ids),
        hidden: if open { HashSet::new() } else { hidden },
        row: ended_fold_row(info, key),
    }
}

fn split_run_plan(
    info: &RunInfo,
    message: &MessageRow,
    segment: &RunSegment<'_>,
    is_last: bool,
    cut_member_times: &HashMap<String, Vec<cut::CutMemberTime>>,
    item_times: &mut ItemTimeLookup<'_>,
    open_folds: &BTreeSet<String>,
) -> EndedPlan {
    let key = split_run_key(&info.run_id, &message.item_id);
    let open = open_folds.contains(&key);
    let duration = split_duration(
        message,
        &segment.rows,
        info.completed_at,
        is_last,
        cut_member_times,
        item_times,
    );
    let label = split_run_label(duration);
    EndedPlan {
        key: key.clone(),
        anchor: FoldAnchor::AfterRow(message.item_id.clone()),
        hidden: if open {
            HashSet::new()
        } else {
            segment.hidden.clone()
        },
        row: FoldRow {
            item_id: key,
            run_id: info.run_id.clone(),
            kind: FoldKind::RunSplit,
            label: label.clone(),
            aria_label: label,
            above: None,
            state_mark: None,
            activity_note: false,
        },
    }
}

fn split_duration(
    message: &MessageRow,
    rows: &[&TimelineRow],
    run_completed_at: Option<i64>,
    is_last: bool,
    cut_member_times: &HashMap<String, Vec<cut::CutMemberTime>>,
    item_times: &mut ItemTimeLookup<'_>,
) -> Option<u64> {
    let start = message
        .time
        .as_deref()
        .and_then(parse_timestamp_seconds)
        .or_else(|| item_times.end_time(message.item_id.as_str()));
    let mut end = if is_last { run_completed_at } else { None };
    for row in rows {
        if !is_agent_row(row) {
            continue;
        }
        let row_time = row_end_time(row, item_times, cut_member_times);
        end = max_time(end, row_time);
    }
    duration_between_seconds(start, end)
}

fn row_end_time(
    row: &TimelineRow,
    item_times: &mut ItemTimeLookup<'_>,
    cut_member_times: &HashMap<String, Vec<cut::CutMemberTime>>,
) -> Option<i64> {
    if let TimelineRow::Fold(fold) = row
        && fold.kind == FoldKind::CutWork
    {
        return cut_fold_end_time(&fold.item_id, cut_member_times, item_times);
    }
    let from_items = item_times.end_time(row.item_id());
    let from_row = match row {
        TimelineRow::Assistant(message) => {
            message.time.as_deref().and_then(parse_timestamp_seconds)
        }
        TimelineRow::Tool(tool) => tool.time.as_deref().and_then(parse_timestamp_seconds),
        TimelineRow::User(_) | TimelineRow::Approval(_) | TimelineRow::Fold(_) => None,
    };
    max_time(from_items, from_row)
}

fn cut_fold_end_time(
    fold_key: &str,
    cut_member_times: &HashMap<String, Vec<cut::CutMemberTime>>,
    item_times: &mut ItemTimeLookup<'_>,
) -> Option<i64> {
    let members = cut_member_times.get(fold_key)?;
    let mut end = None;
    for member in members {
        let time = max_time(item_times.end_time(&member.item_id), member.row_time);
        end = max_time(end, time);
    }
    end
}

fn max_time(left: Option<i64>, right: Option<i64>) -> Option<i64> {
    match (left, right) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    }
}

fn is_agent_row(row: &TimelineRow) -> bool {
    match row {
        TimelineRow::Assistant(_) | TimelineRow::Approval(_) => true,
        TimelineRow::Tool(tool) => !matches!(
            tool.kind,
            ToolRowKind::Notice
                | ToolRowKind::Status
                | ToolRowKind::Thinking
                | ToolRowKind::InterruptedRun
        ),
        TimelineRow::Fold(fold) => fold.kind == FoldKind::CutWork,
        TimelineRow::User(_) => false,
    }
}
