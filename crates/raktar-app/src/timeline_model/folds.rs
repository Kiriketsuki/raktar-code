//! Fold state, fold row writing and fold events of the timeline model.

use super::*;

use crate::fold_texts::run_key;
use crate::timeline_folds::{
    FoldKind, apply_folds_with_items, group_key_first_item, migrate_open_group_keys,
    run_value_started,
};

const RUN_ID_FIELD: &str = "run_id";
const RUN_ORDINAL_FIELD: &str = "ordinal";

#[derive(Default)]
pub(super) struct FoldEvents {
    close_fold_key: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct LabelRefreshCount {
    pub(crate) changed: Option<usize>,
    pub(crate) rows_visited: usize,
    pub(crate) run_lookups: usize,
}

impl TimelineModel {
    pub fn open_folds(&self) -> &BTreeSet<String> {
        &self.open_folds
    }

    pub fn is_fold_open(&self, key: &str) -> bool {
        self.open_folds.contains(key)
    }

    pub fn fold_anchor(&self, old_id: &str) -> Option<&str> {
        self.fold_owners
            .get(old_id)
            .or_else(|| group_key_first_item(old_id).and_then(|first| self.fold_owners.get(first)))
            .map(String::as_str)
    }

    pub fn fold_owners(&self) -> &HashMap<String, String> {
        &self.fold_owners
    }

    pub fn toggle_fold_key(&mut self, key: &str) -> bool {
        if !self.open_folds.remove(key) {
            self.open_folds.insert(key.to_string());
        }
        self.refold()
    }

    pub fn open_fold_keys(&mut self, keys: &[String]) -> bool {
        let mut changed = false;
        for key in keys {
            changed |= self.open_folds.insert(key.clone());
        }
        if changed {
            self.refold();
        }
        changed
    }

    pub(super) fn apply_hidden_override(
        &mut self,
        id: &str,
        next_row: TimelineRow,
        data: &ThreadData,
    ) -> Option<TimelineChange> {
        let base_index = *self.base_row_positions.get(id)?;
        let old_row = self.base_rows.get(base_index)?.clone();
        let (TimelineRow::Tool(old_tool), TimelineRow::Tool(next_tool)) = (&old_row, &next_row)
        else {
            return None;
        };
        if old_tool.kind != next_tool.kind
            || old_tool.item_status != next_tool.item_status
            || old_tool.state_mark != next_tool.state_mark
        {
            return None;
        }
        if self.hidden_change_affects_folds(base_index, old_tool, next_tool) {
            return None;
        }
        let next_row = keep_active_label(old_tool, next_row);
        if let Some(slot) = self.base_rows.get_mut(base_index) {
            *slot = next_row;
        }
        self.item_overrides = data.item_overrides.clone();
        if self.open_rows.contains(id) {
            self.refresh_tool_details();
        }
        Some(TimelineChange::default())
    }

    pub(super) fn apply_one_override(
        &mut self,
        id: &str,
        data: &ThreadData,
    ) -> Option<TimelineChange> {
        let entry = data.item_overrides.as_ref()?.get_entry(id)?;
        let next_row = self.row_context.row_for_item(&entry.item)?;
        let Some(&row_index) = self.row_positions.get(id) else {
            return self.apply_hidden_override(id, next_row, data);
        };
        if self.is_visible_reasoning_override(row_index, &next_row) {
            return self.apply_visible_reasoning(row_index, id, next_row, data);
        }
        if !can_apply_message_override(self.rows.get(row_index), &next_row) {
            return None;
        }
        let row_changed = self.rows.get(row_index) != Some(&next_row);
        self.replace_row_slots(row_index, id, next_row);
        self.item_overrides = data.item_overrides.clone();
        if !row_changed {
            return Some(TimelineChange::default());
        }
        self.refresh_tool_details();
        self.reconcile_selection_for_row(id);
        self.follow = self.follow.apply(FollowEvent::NewContent);
        Some(TimelineChange {
            rows_reset: false,
            changed_row: Some(row_index),
            first_load: false,
        })
    }

    fn is_visible_reasoning_override(&self, row_index: usize, next_row: &TimelineRow) -> bool {
        matches!(
            (self.rows.get(row_index), next_row),
            (Some(TimelineRow::Tool(old_tool)), TimelineRow::Tool(next_tool))
                if old_tool.kind == crate::tool_rows::ToolRowKind::Reasoning
                    && next_tool.kind == crate::tool_rows::ToolRowKind::Reasoning
                    && old_tool.item_status == next_tool.item_status
                    && old_tool.state_mark == next_tool.state_mark
                    && !self.visible_reasoning_affects_folds(old_tool, next_tool)
        )
    }

    fn replace_row_slots(&mut self, row_index: usize, id: &str, next_row: TimelineRow) {
        if let Some(&base_index) = self.base_row_positions.get(id)
            && let Some(base_slot) = self.base_rows.get_mut(base_index)
        {
            *base_slot = next_row.clone();
        }
        if let Some(slot) = self.rows.get_mut(row_index) {
            *slot = next_row;
        }
    }

    fn apply_visible_reasoning(
        &mut self,
        row_index: usize,
        id: &str,
        next_row: TimelineRow,
        data: &ThreadData,
    ) -> Option<TimelineChange> {
        let next_row = match self.rows.get(row_index) {
            Some(TimelineRow::Tool(old_tool)) => keep_active_label(old_tool, next_row),
            _ => next_row,
        };
        let row_changed = self.rows.get(row_index) != Some(&next_row);
        let old_detail = self
            .open_rows
            .contains(id)
            .then(|| self.tool_detail(id))
            .flatten();
        self.replace_row_slots(row_index, id, next_row);
        self.item_overrides = data.item_overrides.clone();
        let detail_changed = if self.open_rows.contains(id) {
            self.refresh_tool_details();
            self.tool_detail(id) != old_detail
        } else {
            false
        };
        if !row_changed && !detail_changed {
            return Some(TimelineChange::default());
        }
        self.reconcile_selection_for_row(id);
        self.follow = self.follow.apply(FollowEvent::NewContent);
        Some(TimelineChange {
            rows_reset: false,
            changed_row: Some(row_index),
            first_load: false,
        })
    }

    fn visible_reasoning_affects_folds(
        &self,
        tool: &crate::tool_rows::ToolRow,
        next_tool: &crate::tool_rows::ToolRow,
    ) -> bool {
        if reasoning_fold_text_same(tool, next_tool) {
            return false;
        }
        let Some(active_id) = self.active_run_id() else {
            return false;
        };
        if tool.run_id.as_deref() != Some(active_id.as_str()) {
            return false;
        }
        let Some(base_index) = self.base_row_positions.get(&tool.item_id).copied() else {
            return false;
        };
        let mut start = base_index;
        while start > 0
            && self
                .base_rows
                .get(start - 1)
                .is_some_and(|row| is_active_group_row(row, &active_id))
        {
            start -= 1;
        }
        let mut end = base_index + 1;
        while end < self.base_rows.len()
            && self
                .base_rows
                .get(end)
                .is_some_and(|row| is_active_group_row(row, &active_id))
        {
            end += 1;
        }
        end.saturating_sub(start) >= 2 && self.in_active_end_group(base_index, &active_id)
    }

    fn hidden_change_affects_folds(
        &self,
        base_index: usize,
        tool: &crate::tool_rows::ToolRow,
        next_tool: &crate::tool_rows::ToolRow,
    ) -> bool {
        if reasoning_fold_text_same(tool, next_tool) {
            return false;
        }
        let Some(active_id) = self.active_run_id() else {
            return false;
        };
        if tool.run_id.as_deref() != Some(active_id.as_str()) {
            return false;
        }
        self.in_active_end_group(base_index, &active_id)
    }

    fn active_run_id(&self) -> Option<String> {
        self.active_run.as_ref().map(|active| active.run_id.clone())
    }

    fn in_active_end_group(&self, base_index: usize, active_id: &str) -> bool {
        for row in self.base_rows.iter().skip(base_index.saturating_add(1)) {
            if timeline_row_run_id(row) != Some(active_id) {
                continue;
            }
            if matches!(row, TimelineRow::Tool(tool)
            if matches!(
                tool.kind,
                crate::tool_rows::ToolRowKind::Status
                    | crate::tool_rows::ToolRowKind::Thinking
            )) {
                continue;
            }
            let TimelineRow::Tool(tool) = row else {
                return false;
            };
            if !tool.kind.is_tool_activity() && tool.kind != crate::tool_rows::ToolRowKind::Error {
                return false;
            }
        }
        true
    }

    pub(super) fn write_rows(
        &mut self,
        base: Option<(Vec<TimelineRow>, RowContext)>,
        events: FoldEvents,
    ) -> bool {
        let refresh_details = base.is_some();
        if let Some((base_rows, context)) = base {
            self.base_rows = base_rows;
            self.row_context = context;
            self.rebuild_base_positions();
            let runs = self
                .content
                .as_deref()
                .map(|content| array_field(content, RUNS_FIELD))
                .unwrap_or(&[]);
            self.active_run = crate::run_status_row::ActiveRunFacts::from_runs(runs);
            let items = self
                .content
                .as_deref()
                .map(|content| array_field(content, ITEMS_FIELD))
                .unwrap_or(&[]);
            migrate_open_group_keys(
                &self.base_rows,
                runs,
                items,
                self.item_overrides.as_deref(),
                &mut self.open_folds,
            );
            #[cfg(test)]
            {
                self.full_build_count = self.full_build_count.saturating_add(1);
            }
        }
        if let Some(key) = events.close_fold_key {
            self.open_folds.remove(&key);
        }
        let outcome = self.fold_outcome();
        let rows_changed = outcome.rows != self.rows;
        self.rows = outcome.rows;
        self.fold_owners = outcome.owners;
        self.rebuild_row_positions();
        if refresh_details {
            self.refresh_tool_details();
        }
        self.reconcile_selection();
        rows_changed
    }

    fn fold_outcome(&self) -> crate::timeline_folds::FoldOutcome {
        let runs = self.content_runs();
        let items = self.content_items();
        apply_folds_with_items(
            &self.base_rows,
            runs,
            items,
            self.item_overrides.as_deref(),
            &self.open_folds,
        )
    }

    fn content_runs(&self) -> &[Value] {
        self.content
            .as_deref()
            .map(|content| array_field(content, RUNS_FIELD))
            .unwrap_or(&[])
    }

    fn content_items(&self) -> &[Value] {
        self.effective_items()
    }

    fn refold(&mut self) -> bool {
        self.write_rows(None, FoldEvents::default())
    }

    pub(crate) fn refresh_status_labels_at_counted(
        &mut self,
        now: PresentTime,
    ) -> LabelRefreshCount {
        if self.base_status_indices.is_empty() && self.status_indices.is_empty() {
            return LabelRefreshCount::default();
        }
        let Some(active) = self.active_run.as_ref() else {
            return LabelRefreshCount {
                changed: None,
                rows_visited: 0,
                run_lookups: 1,
            };
        };
        let now_s = now.unix_seconds();
        let _ = crate::run_status_row::refresh_status_labels_with_active(
            &mut self.base_rows,
            &self.base_status_indices,
            active,
            now_s,
        );
        let (changed, rows_visited) = crate::run_status_row::refresh_status_labels_with_active(
            &mut self.rows,
            &self.status_indices,
            active,
            now_s,
        );
        if let Some(index) = changed
            && let Some(id) = self.rows.get(index).map(|row| row.item_id().to_string())
        {
            self.reconcile_selection_for_row(&id);
        }
        LabelRefreshCount {
            changed,
            rows_visited,
            run_lookups: 1,
        }
    }

    pub(crate) fn refresh_thinking_labels_at_counted(
        &mut self,
        now: PresentTime,
    ) -> LabelRefreshCount {
        if self.base_thinking_indices.is_empty() && self.thinking_indices.is_empty() {
            return LabelRefreshCount::default();
        }
        let Some(active) = self.active_run.as_ref() else {
            return LabelRefreshCount {
                changed: None,
                rows_visited: 0,
                run_lookups: 1,
            };
        };
        let now_s = now.unix_seconds();
        let _ = crate::run_status_row::refresh_thinking_labels_with_active(
            &mut self.base_rows,
            &self.base_thinking_indices,
            active,
            now_s,
        );
        let (changed, rows_visited) = crate::run_status_row::refresh_thinking_labels_with_active(
            &mut self.rows,
            &self.thinking_indices,
            active,
            now_s,
        );
        if let Some(index) = changed
            && let Some(id) = self.rows.get(index).map(|row| row.item_id().to_string())
        {
            self.reconcile_selection_for_row(&id);
        }
        LabelRefreshCount {
            changed,
            rows_visited,
            run_lookups: 1,
        }
    }

    fn rebuild_base_positions(&mut self) {
        self.base_row_positions.clear();
        self.base_status_indices.clear();
        self.base_thinking_indices.clear();
        for (index, row) in self.base_rows.iter().enumerate() {
            self.base_row_positions
                .insert(row.item_id().to_string(), index);
            if let TimelineRow::Tool(tool) = row {
                match tool.kind {
                    crate::tool_rows::ToolRowKind::Status => self.base_status_indices.push(index),
                    crate::tool_rows::ToolRowKind::Thinking => {
                        self.base_thinking_indices.push(index)
                    }
                    _ => {}
                }
            }
        }
    }
}

pub(super) fn fold_events(
    old_content: Option<&Value>,
    new_content: Option<&Value>,
    old_rows: &[TimelineRow],
) -> FoldEvents {
    let Some(new_content) = new_content else {
        return FoldEvents::default();
    };
    let old_runs = old_content
        .map(|content| array_field(content, RUNS_FIELD))
        .unwrap_or(&[]);
    let new_runs = array_field(new_content, RUNS_FIELD);
    FoldEvents {
        close_fold_key: close_fold_key(old_runs, new_runs, old_rows),
    }
}

fn close_fold_key(
    old_runs: &[Value],
    new_runs: &[Value],
    old_rows: &[TimelineRow],
) -> Option<String> {
    let old_max = old_runs
        .iter()
        .filter(|run| run_value_started(run))
        .filter_map(run_ordinal)
        .max()?;
    let new_max = new_runs
        .iter()
        .filter(|run| run_value_started(run))
        .filter_map(run_ordinal)
        .max()?;
    if new_max <= old_max {
        return None;
    }
    let previous = old_runs
        .iter()
        .filter(|run| run_value_started(run))
        .find(|run| run_ordinal(run) == Some(old_max))?;
    let previous_id = field(previous, RUN_ID_FIELD)?;
    run_fold_key(old_rows, previous_id)
}

fn run_fold_key(rows: &[TimelineRow], run_id: &str) -> Option<String> {
    let first_key = run_key(run_id);
    rows.iter().find_map(|row| match row {
        TimelineRow::Fold(fold)
            if fold.kind == FoldKind::Run && fold.run_id == run_id && fold.item_id == first_key =>
        {
            Some(fold.item_id.clone())
        }
        _ => None,
    })
}

fn run_ordinal(run: &Value) -> Option<u64> {
    run.get(RUN_ORDINAL_FIELD).and_then(Value::as_u64)
}

fn field<'a>(value: &'a Value, name: &str) -> Option<&'a str> {
    value.get(name).and_then(Value::as_str)
}

fn timeline_row_run_id(row: &TimelineRow) -> Option<&str> {
    match row {
        TimelineRow::User(message) | TimelineRow::Assistant(message) => message.run_id.as_deref(),
        TimelineRow::Tool(tool) => tool.run_id.as_deref(),
        TimelineRow::Approval(approval) => approval.run_id.as_deref(),
        TimelineRow::Fold(fold) => Some(fold.run_id.as_str()),
    }
}

fn same_row_kind(left: Option<&TimelineRow>, right: &TimelineRow) -> bool {
    matches!(
        (left, right),
        (Some(TimelineRow::User(_)), TimelineRow::User(_))
            | (Some(TimelineRow::Assistant(_)), TimelineRow::Assistant(_))
            | (Some(TimelineRow::Tool(_)), TimelineRow::Tool(_))
            | (Some(TimelineRow::Approval(_)), TimelineRow::Approval(_))
            | (Some(TimelineRow::Fold(_)), TimelineRow::Fold(_))
    )
}

fn streaming_flag_changed(left: Option<&TimelineRow>, right: &TimelineRow) -> bool {
    match (left, right) {
        (Some(TimelineRow::Assistant(old)), TimelineRow::Assistant(new)) => {
            old.streaming != new.streaming
        }
        _ => false,
    }
}

fn message_time_changed(left: Option<&TimelineRow>, right: &TimelineRow) -> bool {
    match (left, right) {
        (Some(TimelineRow::Assistant(old)), TimelineRow::Assistant(new)) => old.time != new.time,
        (Some(TimelineRow::User(old)), TimelineRow::User(new)) => old.time != new.time,
        _ => false,
    }
}

fn reasoning_fold_text_same(
    old: &crate::tool_rows::ToolRow,
    new: &crate::tool_rows::ToolRow,
) -> bool {
    old.kind == crate::tool_rows::ToolRowKind::Reasoning
        && new.kind == crate::tool_rows::ToolRowKind::Reasoning
        && old.thought == new.thought
}

/// The active mark of the run writes the thought into the label. A row that
/// replaces a marked row in place keeps this label, as a full build gives it.
fn keep_active_label(old: &crate::tool_rows::ToolRow, next: TimelineRow) -> TimelineRow {
    match next {
        TimelineRow::Tool(mut tool) => {
            if old.thought.as_deref() == Some(old.label.as_str())
                && let Some(thought) = tool.thought.clone()
            {
                tool.label = thought;
            }
            TimelineRow::Tool(tool)
        }
        other => other,
    }
}

fn is_active_group_row(row: &TimelineRow, active_id: &str) -> bool {
    if timeline_row_run_id(row) != Some(active_id) {
        return false;
    }
    match row {
        TimelineRow::Tool(tool) => tool.kind.is_tool_activity(),
        TimelineRow::Approval(approval) => approval.status != crate::thread_status::STATUS_WAITING,
        _ => false,
    }
}

fn can_apply_message_override(old: Option<&TimelineRow>, next: &TimelineRow) -> bool {
    matches!(next, TimelineRow::User(_) | TimelineRow::Assistant(_))
        && !streaming_flag_changed(old, next)
        && !message_time_changed(old, next)
        && same_row_kind(old, next)
}
