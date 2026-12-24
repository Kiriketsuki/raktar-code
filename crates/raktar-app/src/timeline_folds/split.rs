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

pub(super) fn item_end_times<'a>(
    items: &'a [Value],
    overrides: Option<&'a ItemOverrides>,
) -> HashMap<&'a str, i64> {
    let mut times = HashMap::new();
    for item in items {
        if let Some((id, time)) = item_end_time(item) {
            times.insert(id, time);
        }
    }
    if let Some(overrides) = overrides {
        for (id, entry) in overrides.entries() {
            if let Some((_, time)) = item_end_time(&entry.item) {
                times.insert(id.as_str(), time);
            }
        }
    }
    times
}

fn item_end_time(item: &Value) -> Option<(&str, i64)> {
    let id = text_field(item, ITEM_ID_FIELD)?;
    let updated = text_field(item, UPDATED_AT_FIELD).and_then(parse_timestamp_seconds);
    let created = item
        .get(BODY_FIELD)
        .and_then(|body| text_field(body, CREATED_AT_FIELD))
        .and_then(parse_timestamp_seconds);
    let time = max_time(updated, created)?;
    Some((id, time))
}

pub(super) struct SplitPlanInput<'a> {
    pub(super) info: &'a RunInfo,
    pub(super) rows: &'a [(usize, &'a TimelineRow)],
    pub(super) final_index: Option<usize>,
    pub(super) first_row: Option<&'a str>,
    pub(super) row_ids: &'a HashSet<&'a str>,
    pub(super) item_times: &'a HashMap<&'a str, i64>,
    pub(super) open_folds: &'a BTreeSet<String>,
    pub(super) presented_stop: bool,
}

pub(super) fn build_run_plans(input: &SplitPlanInput<'_>) -> (Vec<EndedPlan>, HashSet<String>) {
    let (segments, standalone) = partition_segments(input.info, input.rows, input.final_index);
    let any_hidden = segments.iter().any(|segment| !segment.hidden.is_empty());
    if input.presented_stop || !any_hidden {
        return (Vec::new(), standalone);
    }
    let plans = plans_from_segments(input, segments);
    (plans, standalone)
}

fn partition_segments<'a>(
    info: &RunInfo,
    rows: &[(usize, &'a TimelineRow)],
    final_index: Option<usize>,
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
        let visibility = ended_row_visibility(row, *index, final_index);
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
            input.item_times,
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
    item_times: &HashMap<&str, i64>,
    open_folds: &BTreeSet<String>,
) -> EndedPlan {
    let key = split_run_key(&info.run_id, &message.item_id);
    let open = open_folds.contains(&key);
    let duration = split_duration(
        message,
        &segment.rows,
        info.completed_at,
        is_last,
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
    item_times: &HashMap<&str, i64>,
) -> Option<u64> {
    let start = message
        .time
        .as_deref()
        .and_then(parse_timestamp_seconds)
        .or_else(|| item_times.get(message.item_id.as_str()).copied());
    let mut end = if is_last { run_completed_at } else { None };
    for row in rows {
        if !is_agent_row(row) {
            continue;
        }
        let row_time = row_end_time(row, item_times);
        end = max_time(end, row_time);
    }
    duration_between_seconds(start, end)
}

fn row_end_time(row: &TimelineRow, item_times: &HashMap<&str, i64>) -> Option<i64> {
    let from_items = item_times.get(row.item_id()).copied();
    let from_row = match row {
        TimelineRow::Assistant(message) => {
            message.time.as_deref().and_then(parse_timestamp_seconds)
        }
        TimelineRow::Tool(tool) => tool.time.as_deref().and_then(parse_timestamp_seconds),
        TimelineRow::User(_) | TimelineRow::Approval(_) | TimelineRow::Fold(_) => None,
    };
    max_time(from_items, from_row)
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
        TimelineRow::User(_) | TimelineRow::Fold(_) => false,
    }
}
