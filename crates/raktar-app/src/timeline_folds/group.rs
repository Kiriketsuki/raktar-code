//! Tool group pass, group keys and group summaries of the timeline folds.

use super::*;

use super::cut::{ItemAttemptLookup, superseded_run_ids};
use crate::approval_card::{ApprovalKind, ApprovalRow};
use crate::fold_texts::{FOLD_KIND_GROUP, KEY_PREFIX, fold_counts_label, fold_key};
use crate::thread_status::STATUS_WAITING;
use crate::tool_row_texts as texts;

pub(super) fn fold_tool_groups<'a, 'b>(
    rows: &'a [TimelineRow],
    infos: &'a HashMap<String, RunInfo>,
    superseded_runs: &'a HashSet<&'a str>,
    attempts: Option<&'a mut ItemAttemptLookup<'b>>,
    open_folds: &'a BTreeSet<String>,
    standalone: &'a HashSet<String>,
) -> (Vec<TimelineRow>, HashMap<String, String>) {
    GroupPass::new(
        rows,
        infos,
        superseded_runs,
        attempts,
        open_folds,
        standalone,
    )
    .run()
}

struct GroupPass<'a, 'b> {
    rows: &'a [TimelineRow],
    superseded_runs: &'a HashSet<&'a str>,
    attempts: Option<&'a mut ItemAttemptLookup<'b>>,
    open_folds: &'a BTreeSet<String>,
    standalone: &'a HashSet<String>,
    active_run: Option<&'a str>,
    out: Vec<TimelineRow>,
    owners: HashMap<String, String>,
    skipped: HashSet<String>,
}

impl<'a, 'b> GroupPass<'a, 'b> {
    fn new(
        rows: &'a [TimelineRow],
        infos: &'a HashMap<String, RunInfo>,
        superseded_runs: &'a HashSet<&'a str>,
        attempts: Option<&'a mut ItemAttemptLookup<'b>>,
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
            superseded_runs,
            attempts,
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
            let Some((run_id, end)) = self.group_span(index, row) else {
                self.push_row(row);
                index += 1;
                continue;
            };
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

    fn group_span(&mut self, index: usize, row: &'a TimelineRow) -> Option<(&'a str, usize)> {
        let member = group_member(row)?;
        let run_id = member.run_id()?;
        let mut lookup = if self.superseded_runs.contains(run_id) {
            self.attempts.as_deref_mut()
        } else {
            None
        };
        let start_attempt = lookup
            .as_deref_mut()
            .and_then(|attempts| attempts.attempt_id(member.item_id()));
        let end = group_end(
            self.rows,
            index,
            run_id,
            start_attempt,
            lookup,
            self.standalone,
        );
        Some((run_id, end))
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

pub(crate) enum GroupMember<'a> {
    Tool(&'a ToolRow),
    Approval(&'a crate::approval_card::ApprovalRow),
}

impl<'a> GroupMember<'a> {
    fn run_id(&self) -> Option<&'a str> {
        match self {
            Self::Tool(tool) => tool.run_id.as_deref(),
            Self::Approval(approval) => approval.run_id.as_deref(),
        }
    }

    fn item_id(&self) -> &'a str {
        match self {
            Self::Tool(tool) => tool.item_id.as_str(),
            Self::Approval(approval) => approval.item_id.as_str(),
        }
    }

    fn as_tool(&self) -> Option<&'a ToolRow> {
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

fn group_tools<'a>(group: &'a [GroupMember<'a>]) -> Vec<&'a ToolRow> {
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
    runs: &[Value],
    items: &[Value],
    item_overrides: Option<&ItemOverrides>,
    open_folds: &mut BTreeSet<String>,
) {
    if !open_folds
        .iter()
        .any(|key| group_key_first_item(key).is_some())
    {
        return;
    }
    let superseded_runs = superseded_run_ids(runs);
    let mut attempts = ItemAttemptLookup::new(items, item_overrides, superseded_runs.clone());
    let lookup = (!superseded_runs.is_empty()).then_some(&mut attempts);
    let descriptors = group_descriptors(base_rows, &superseded_runs, lookup);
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

pub(crate) fn group_key_first_item(key: &str) -> Option<&str> {
    let rest = key.strip_prefix("fold:group:")?;
    let (_, first) = rest.split_once(':')?;
    Some(first)
}

fn group_descriptors(
    base_rows: &[TimelineRow],
    superseded_runs: &HashSet<&str>,
    mut attempts: Option<&mut ItemAttemptLookup<'_>>,
) -> Vec<(String, Vec<String>)> {
    let mut result = Vec::new();
    let mut index = 0;
    while let Some(row) = base_rows.get(index) {
        let Some((run_id, end)) = descriptor_span(
            base_rows,
            index,
            row,
            superseded_runs,
            attempts.as_deref_mut(),
        ) else {
            index += 1;
            continue;
        };
        if end.saturating_sub(index) >= 2 {
            let group = group_rows(base_rows, index, end);
            let first = group.first().map(GroupMember::item_id).unwrap_or_default();
            let key = fold_key(FOLD_KIND_GROUP, run_id, first);
            let members = group.iter().map(|m| m.item_id().to_string()).collect();
            result.push((key, members));
        }
        index = end;
    }
    result
}

fn descriptor_span<'a>(
    base_rows: &'a [TimelineRow],
    index: usize,
    row: &'a TimelineRow,
    superseded_runs: &HashSet<&str>,
    attempts: Option<&mut ItemAttemptLookup<'_>>,
) -> Option<(&'a str, usize)> {
    let member = group_member(row)?;
    let run_id = member.run_id()?;
    let mut lookup = if superseded_runs.contains(run_id) {
        attempts
    } else {
        None
    };
    let start_attempt = lookup
        .as_deref_mut()
        .and_then(|items| items.attempt_id(member.item_id()));
    let end = group_end(
        base_rows,
        index,
        run_id,
        start_attempt,
        lookup,
        &HashSet::new(),
    );
    Some((run_id, end))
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
    let requests: Vec<&str> = group
        .iter()
        .filter(|member| matches!(member, GroupMember::Approval(_)))
        .map(|_| "request")
        .collect();
    if !requests.is_empty() {
        return fold_counts_label(&requests);
    }
    let thoughts: Vec<&str> = group
        .iter()
        .filter_map(GroupMember::as_tool)
        .filter(|row| row.kind == ToolRowKind::Reasoning)
        .map(|_| "reasoning")
        .collect();
    fold_counts_label(&thoughts)
}

fn group_end(
    rows: &[TimelineRow],
    start: usize,
    run_id: &str,
    start_attempt: Option<&str>,
    mut attempts: Option<&mut ItemAttemptLookup<'_>>,
    standalone: &HashSet<String>,
) -> usize {
    let mut end = start + 1;
    while let Some(next) = rows
        .get(end)
        .filter(|row| !standalone.contains(row.item_id()))
        .and_then(group_member)
    {
        let same_run = next.run_id() == Some(run_id);
        let same_attempt = match attempts.as_deref_mut() {
            Some(lookup) => lookup.attempt_id(next.item_id()) == start_attempt,
            None => true,
        };
        if same_run && same_attempt {
            end += 1;
        } else {
            break;
        }
    }
    end
}

pub(super) fn build_group_fold(
    key: &str,
    run_id: &str,
    summary: &str,
    group: &[GroupMember<'_>],
    active_end: bool,
    note: Option<&(String, String)>,
) -> (FoldRow, bool) {
    if active_end
        && let Some(display) = active_group_display(group, note.map(|(_, label)| label.as_str()))
    {
        let name = if summary.is_empty() {
            display.label.clone()
        } else {
            format!("{}, {summary}", display.label)
        };
        let aria_label = match display.state_mark {
            Some(mark) => format!("{name}, {}", mark.word()),
            None => with_end_state(name, group),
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
            aria_label: with_end_state(summary.to_string(), group),
            above: None,
            state_mark: None,
            activity_note: false,
        },
        false,
    )
}

// The screen shows no mark, so the name alone tells how the last row ended.
fn with_end_state(name: String, group: &[GroupMember<'_>]) -> String {
    let word = match group.last() {
        Some(GroupMember::Tool(tool)) if tool_failed(tool) => texts::STATE_FAILED,
        Some(GroupMember::Tool(tool)) if tool_declined(tool) => texts::STATE_DECLINED,
        Some(GroupMember::Approval(approval)) if approval.is_declined() => texts::STATE_DECLINED,
        _ => return name,
    };
    format!("{name}, {word}")
}

pub(crate) fn active_group_display(
    group: &[GroupMember<'_>],
    note_label: Option<&str>,
) -> Option<ActiveGroupDisplay> {
    if group.len() < 2 {
        return None;
    }
    let tools = group_tools(group);
    let running = tools
        .iter()
        .rev()
        .find(|row| row.item_status.as_deref() == Some(STATUS_RUNNING) && !tool_declined(row))
        .copied();
    if running.is_none()
        && let Some(approval) = last_declined_request_without_call(group, &tools)
    {
        return Some(declined_request_group_display(approval, &tools));
    }
    let last_tool = tools.last().copied()?;
    if last_tool.kind != ToolRowKind::Error && tool_failed(last_tool) {
        let note_label = note_label?;
        return Some(ActiveGroupDisplay {
            label: note_label.to_string(),
            above: None,
            state_mark: None,
            note_control: true,
            hides_note: true,
        });
    }
    let selected = running.unwrap_or(last_tool);
    if selected.kind == ToolRowKind::Reasoning {
        return Some(thought_group_display(selected));
    }
    Some(ActiveGroupDisplay {
        label: selected.label.clone(),
        above: last_thought_text(&tools),
        state_mark: selected_mark(selected),
        note_control: false,
        hides_note: false,
    })
}

fn last_declined_request_without_call<'a>(
    group: &'a [GroupMember<'a>],
    tools: &[&ToolRow],
) -> Option<&'a ApprovalRow> {
    let Some(GroupMember::Approval(approval)) = group.last() else {
        return None;
    };
    if !approval.is_declined() {
        return None;
    }
    let has_call = approval
        .tool_item_id
        .as_deref()
        .is_some_and(|id| tools.iter().any(|tool| tool.item_id == id));
    (!has_call).then_some(*approval)
}

fn declined_request_group_display(
    approval: &ApprovalRow,
    tools: &[&ToolRow],
) -> ActiveGroupDisplay {
    ActiveGroupDisplay {
        label: ApprovalKind::from_wire(&approval.kind)
            .kind_word()
            .to_string(),
        above: last_thought_text(tools),
        state_mark: Some(ToolStateMark::Declined),
        note_control: false,
        hides_note: false,
    }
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
    if tool_declined(selected) {
        return Some(ToolStateMark::Declined);
    }
    match selected.item_status.as_deref() {
        Some(STATUS_RUNNING) => selected.state_mark.or(Some(ToolStateMark::Running)),
        Some(STATUS_COMPLETED) => Some(ToolStateMark::Running),
        Some(STATUS_CANCELLED | STATUS_INTERRUPTED | STATUS_STOPPED) => {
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
