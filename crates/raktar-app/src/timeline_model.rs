//! Pure timeline view model of spec 11 B7 to B13, B23 to B29, B36 and B60.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;

use raktar_client::ApprovalDecision;

use crate::approval_card::{
    ApprovalAnswerError, ApprovalAnswerPort, ApprovalAnswers, ApprovalCard, ApprovalCardInputs,
    ApprovalPressOutcome, ApprovalPressRequest, LOCAL_SESSION_CAN_OPERATE,
};
use crate::local_time::{
    ClockConfig, ClockStyle, LocalZone, PresentTime, ServerTimeText, TimeDisplay,
    format_server_time,
};
use crate::route_view::{ItemOverrides, ThreadData};
use crate::timeline_folds::{FoldKind, apply_folds, migrate_open_group_keys};
use crate::timeline_follow::{FollowEvent, FollowMode, FollowState, KeptPlace, KeptPlaces};
use crate::timeline_rows::{
    EarlyMessage, RowContext, TimelineRow, shows_empty_note, timeline_rows_with_context,
};
use crate::tool_rows::{ToolDetailCache, sync_tool_details};

pub const COPY_FEEDBACK: Duration = Duration::from_secs(2);

const RUNS_FIELD: &str = "runs";
const ITEMS_FIELD: &str = "items";
const PENDING_REQUESTS_FIELD: &str = "pending_requests";
const REQUEST_ID_FIELD: &str = "request_id";
const RUN_ID_FIELD: &str = "run_id";
const RUN_STATUS_FIELD: &str = "status";
const RUN_ORDINAL_FIELD: &str = "ordinal";

pub trait ClipboardPort {
    fn write(&mut self, text: &str) -> Result<(), String>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimelineNotice {
    pub reason: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TimelineChange {
    pub rows_reset: bool,
    pub changed_row: Option<usize>,
    pub first_load: bool,
}

impl TimelineChange {
    pub fn rows_changed(self) -> bool {
        self.rows_reset || self.changed_row.is_some()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct CopiedMark {
    item_id: String,
    until: Duration,
}

#[derive(Default)]
struct FoldEvents {
    close_fold_key: Option<String>,
}

pub struct TimelineModel {
    thread_id: Option<String>,
    loaded_revision: Option<u64>,
    content: Option<Arc<Value>>,
    item_overrides: Option<Arc<ItemOverrides>>,
    rows: Vec<TimelineRow>,
    base_rows: Vec<TimelineRow>,
    fold_owners: HashMap<String, String>,
    base_row_positions: HashMap<String, usize>,
    row_positions: HashMap<String, usize>,
    row_context: RowContext,
    empty_note: bool,
    follow: FollowState,
    kept: KeptPlaces,
    open_rows: BTreeSet<String>,
    open_folds: BTreeSet<String>,
    tool_details: ToolDetailCache,
    expanded_rows: BTreeSet<String>,
    early: Option<EarlyMessage>,
    notice: Option<TimelineNotice>,
    copied: Option<CopiedMark>,
    clock_style: ClockStyle,
    zone: LocalZone,
    present: PresentTime,
    time_text: ServerTimeText,
    answers: ApprovalAnswers,
    connection_ready: bool,
    #[cfg(test)]
    full_build_count: usize,
}

impl Default for TimelineModel {
    fn default() -> Self {
        Self::new()
    }
}

impl TimelineModel {
    pub fn new() -> Self {
        Self {
            thread_id: None,
            loaded_revision: None,
            content: None,
            item_overrides: None,
            rows: Vec::new(),
            base_rows: Vec::new(),
            fold_owners: HashMap::new(),
            base_row_positions: HashMap::new(),
            row_positions: HashMap::new(),
            row_context: RowContext::default(),
            empty_note: false,
            follow: FollowState::new(),
            kept: KeptPlaces::new(),
            open_rows: BTreeSet::new(),
            open_folds: BTreeSet::new(),
            tool_details: ToolDetailCache::new(),
            expanded_rows: BTreeSet::new(),
            early: None,
            notice: None,
            copied: None,
            clock_style: ClockStyle::TwentyFourHour,
            zone: LocalZone::system(),
            present: PresentTime::now().unwrap_or(PresentTime::from_unix_seconds(0)),
            time_text: format_server_time,
            answers: ApprovalAnswers::new(),
            connection_ready: true,
            #[cfg(test)]
            full_build_count: 0,
        }
    }

    pub fn with_clock_source(
        mut self,
        zone: LocalZone,
        present: PresentTime,
        time_text: ServerTimeText,
    ) -> Self {
        self.zone = zone;
        self.present = present;
        self.time_text = time_text;
        self
    }

    pub fn thread_id(&self) -> Option<&str> {
        self.thread_id.as_deref()
    }

    pub fn rows(&self) -> &[TimelineRow] {
        &self.rows
    }

    pub fn shows_empty_note(&self) -> bool {
        self.empty_note
    }

    pub fn follow(&self) -> FollowState {
        self.follow
    }

    pub fn kept_places(&self) -> &KeptPlaces {
        &self.kept
    }

    pub fn early(&self) -> Option<&EarlyMessage> {
        self.early.as_ref()
    }

    pub fn notice(&self) -> Option<&TimelineNotice> {
        self.notice.as_ref()
    }

    pub fn approval_answers(&self) -> &ApprovalAnswers {
        &self.answers
    }

    pub fn connection_ready(&self) -> bool {
        self.connection_ready
    }

    pub fn set_connection_ready(&mut self, value: bool) -> bool {
        if self.connection_ready == value {
            return false;
        }
        self.connection_ready = value;
        true
    }

    pub fn clock_style(&self) -> ClockStyle {
        self.clock_style
    }

    pub fn clock_config(&self) -> ClockConfig {
        ClockConfig {
            zone: self.zone.clone(),
            present: self.present,
            style: self.clock_style,
            time_text: self.time_text,
        }
    }

    pub fn set_clock_style(&mut self, clock_style: ClockStyle) {
        self.clock_style = clock_style;
    }

    pub fn set_present(&mut self, present: PresentTime) {
        self.present = present;
    }

    pub fn present(&self) -> PresentTime {
        self.present
    }

    pub fn has_active_run_status(&self) -> bool {
        self.rows.iter().any(|row| match row {
            TimelineRow::Tool(tool) => tool.kind == crate::tool_rows::ToolRowKind::Status,
            _ => false,
        })
    }

    pub fn time_display(&self, server_time: &str) -> Option<TimeDisplay> {
        (self.time_text)(server_time, &self.zone, self.present, self.clock_style)
    }

    pub fn is_expanded(&self, item_id: &str) -> bool {
        self.expanded_rows.contains(item_id)
    }

    pub fn expanded_rows(&self) -> &BTreeSet<String> {
        &self.expanded_rows
    }

    pub fn toggle_expanded(&mut self, item_id: &str) {
        if !self.expanded_rows.remove(item_id) {
            self.expanded_rows.insert(item_id.to_string());
        }
    }

    pub fn is_row_open(&self, row_id: &str) -> bool {
        self.open_rows.contains(row_id)
    }

    pub fn open_rows(&self) -> &BTreeSet<String> {
        &self.open_rows
    }

    pub fn open_folds(&self) -> &BTreeSet<String> {
        &self.open_folds
    }

    pub fn is_fold_open(&self, key: &str) -> bool {
        self.open_folds.contains(key)
    }

    pub fn fold_anchor(&self, old_id: &str) -> Option<&str> {
        self.fold_owners.get(old_id).map(String::as_str)
    }

    pub fn fold_owners(&self) -> &HashMap<String, String> {
        &self.fold_owners
    }

    pub fn tool_detail(&self, item_id: &str) -> Option<Arc<str>> {
        self.tool_details.detail(item_id).cloned()
    }

    pub fn toggle_open_row(&mut self, row_id: &str) {
        if !self.open_rows.remove(row_id) {
            self.open_rows.insert(row_id.to_string());
        }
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

    pub(crate) fn refresh_tool_details(&mut self) {
        let content_tag = self
            .content
            .as_ref()
            .map(|content| Arc::as_ptr(content) as usize)
            .unwrap_or(0);
        let items = self
            .content
            .as_deref()
            .map(|content| array_field(content, ITEMS_FIELD))
            .unwrap_or(&[]);
        let overrides = self.item_overrides.as_deref();
        let content_ready = self.content.is_some();
        let mut open_rows = std::mem::take(&mut self.open_rows);
        sync_tool_details(
            &mut open_rows,
            &mut self.tool_details,
            &self.base_rows,
            items,
            overrides,
            content_tag,
            content_ready,
        );
        self.open_rows = open_rows;
    }

    pub(crate) fn refresh_status_labels_at(&mut self, now: PresentTime) -> Option<usize> {
        let content = self.content.clone()?;
        let runs = array_field(&content, RUNS_FIELD);
        let _ = crate::run_status_row::refresh_status_labels(
            &mut self.base_rows,
            runs,
            now.unix_seconds(),
        );
        crate::run_status_row::refresh_status_labels(&mut self.rows, runs, now.unix_seconds())
    }

    pub(crate) fn refresh_thinking_labels_at(&mut self, now: PresentTime) -> Option<usize> {
        let content = self.content.clone()?;
        let runs = array_field(&content, RUNS_FIELD);
        let _ = crate::run_status_row::refresh_thinking_labels(
            &mut self.base_rows,
            runs,
            now.unix_seconds(),
        );
        let run = crate::run_status_row::active_work_run(runs)?;
        let label = crate::run_status_row::thinking_label(crate::run_status_row::provider_state(
            run,
            now.unix_seconds(),
        ))
        .to_string();
        let mut changed = None;
        for (index, row) in self.rows.iter_mut().enumerate() {
            match row {
                TimelineRow::Tool(tool)
                    if tool.kind == crate::tool_rows::ToolRowKind::Thinking
                        && tool.label != label =>
                {
                    tool.label = label.clone();
                    changed = Some(index);
                }
                TimelineRow::Fold(fold) if fold.activity_note && fold.label != label => {
                    fold.label = label.clone();
                    changed = Some(index);
                }
                _ => {}
            }
        }
        changed
    }

    pub fn leave_thread(&mut self, first_row: &str, block_index: Option<usize>, offset: i32) {
        let Some(thread_id) = self.thread_id.clone() else {
            return;
        };
        let at_end = match self.follow.mode() {
            FollowMode::Following => true,
            FollowMode::Released { at_end } => at_end,
        };
        let place = KeptPlace {
            first_row: first_row.to_string(),
            block_index,
            offset,
            open_rows: self.open_rows.clone(),
            open_folds: self.open_folds.clone(),
            expanded_rows: self.expanded_rows.clone(),
            follow_was_on: self.follow.is_following(),
            at_end,
        };
        self.kept.put(&thread_id, place);
    }

    pub(crate) fn keep_place(&mut self, place: KeptPlace) {
        if let Some(thread_id) = self.thread_id.clone() {
            self.kept.put(&thread_id, place);
        }
    }

    pub fn open_thread(&mut self, thread_id: Option<String>) -> Option<KeptPlace> {
        self.thread_id = thread_id;
        self.loaded_revision = None;
        self.content = None;
        self.item_overrides = None;
        self.rows.clear();
        self.base_rows.clear();
        self.fold_owners.clear();
        self.base_row_positions.clear();
        self.row_positions.clear();
        self.tool_details.clear();
        self.row_context = RowContext::default();
        self.empty_note = false;
        self.notice = None;
        self.copied = None;
        self.early = None;
        let saved = self.thread_id.as_deref().and_then(|id| self.kept.take(id));
        self.open_rows = saved
            .as_ref()
            .map(|place| place.open_rows.clone())
            .unwrap_or_default();
        self.open_folds = saved
            .as_ref()
            .map(|place| place.open_folds.clone())
            .unwrap_or_default();
        self.expanded_rows = saved
            .as_ref()
            .map(|place| place.expanded_rows.clone())
            .unwrap_or_default();
        let event = saved
            .as_ref()
            .map(KeptPlace::return_event)
            .unwrap_or(FollowEvent::ThreadOpened);
        self.follow = FollowState::new().apply(event);
        saved
    }

    /// Apply one thread data value. It returns true when the row content changed.
    pub fn apply_thread_data(&mut self, data: Option<&ThreadData>) -> bool {
        self.apply_thread_data_change(data).rows_changed()
    }

    pub(crate) fn apply_thread_data_change(&mut self, data: Option<&ThreadData>) -> TimelineChange {
        let Some(data) = data else {
            return TimelineChange::default();
        };
        if self.thread_id.as_deref() != Some(data.thread_id.as_str()) {
            return TimelineChange::default();
        }
        if self.loaded_revision == Some(data.revision) {
            return TimelineChange::default();
        }
        let first_load = self.loaded_revision.is_none();
        self.loaded_revision = Some(data.revision);
        self.observe_pending(data);
        let old_content = self.content.clone();
        let content_same = match (&self.content, &data.projection) {
            (Some(left), Some(right)) => Arc::ptr_eq(left, right),
            (None, None) => true,
            _ => false,
        };
        if first_load || !content_same {
            let events = if first_load {
                FoldEvents::default()
            } else {
                fold_events(
                    old_content.as_deref(),
                    data.projection.as_deref(),
                    &self.rows,
                )
            };
            self.content = data.projection.clone();
            self.item_overrides = data.item_overrides.clone();
            return self.replace_all_rows(first_load, events);
        }
        self.apply_same_content_change(data)
    }

    fn observe_pending(&mut self, data: &ThreadData) {
        let Some(projection) = data.projection.as_deref() else {
            return;
        };
        let ids = pending_request_ids(array_field(projection, PENDING_REQUESTS_FIELD));
        self.answers.observe_pending(&data.thread_id, &ids);
    }

    fn apply_same_content_change(&mut self, data: &ThreadData) -> TimelineChange {
        let changed = changed_override_ids(
            self.item_overrides.as_deref(),
            data.item_overrides.as_deref(),
        );
        if changed.len() == 1
            && let Some(id) = changed.first()
            && let Some(change) = self.apply_one_override(id, data)
        {
            return change;
        }
        if changed.is_empty() {
            self.item_overrides = data.item_overrides.clone();
            return TimelineChange::default();
        }
        self.item_overrides = data.item_overrides.clone();
        self.replace_all_rows(false, FoldEvents::default())
    }

    fn apply_one_override(&mut self, id: &str, data: &ThreadData) -> Option<TimelineChange> {
        let entry = data.item_overrides.as_ref()?.get_entry(id)?;
        let next_row = self.row_context.row_for_item(&entry.item)?;
        let Some(&row_index) = self.row_positions.get(id) else {
            return self.apply_hidden_override(id, next_row, data);
        };
        if !matches!(next_row, TimelineRow::User(_) | TimelineRow::Assistant(_)) {
            return None;
        }
        if streaming_flag_changed(self.rows.get(row_index), &next_row) {
            return None;
        }
        if !same_row_kind(self.rows.get(row_index), &next_row) {
            return None;
        }
        let row_changed = self.rows.get(row_index) != Some(&next_row);
        if let Some(&base_index) = self.base_row_positions.get(id)
            && let Some(base_slot) = self.base_rows.get_mut(base_index)
        {
            *base_slot = next_row.clone();
        }
        if let Some(slot) = self.rows.get_mut(row_index) {
            *slot = next_row;
        }
        self.item_overrides = data.item_overrides.clone();
        if !row_changed {
            return Some(TimelineChange::default());
        }
        self.refresh_tool_details();
        self.follow = self.follow.apply(FollowEvent::NewContent);
        Some(TimelineChange {
            rows_reset: false,
            changed_row: Some(row_index),
            first_load: false,
        })
    }

    fn apply_hidden_override(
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
        if self.hidden_change_affects_folds(base_index, old_tool) {
            return None;
        }
        if let Some(slot) = self.base_rows.get_mut(base_index) {
            *slot = next_row;
        }
        self.item_overrides = data.item_overrides.clone();
        if self.open_rows.contains(id) {
            self.refresh_tool_details();
        }
        Some(TimelineChange::default())
    }

    fn hidden_change_affects_folds(
        &self,
        base_index: usize,
        tool: &crate::tool_rows::ToolRow,
    ) -> bool {
        let Some(active_id) = self.active_run_id() else {
            return false;
        };
        if tool.run_id.as_deref() != Some(active_id.as_str()) {
            return false;
        }
        self.in_active_end_group(base_index, &active_id)
    }

    fn active_run_id(&self) -> Option<String> {
        let content = self.content.clone()?;
        let runs = array_field(&content, RUNS_FIELD);
        let run = crate::run_status_row::active_work_run(runs)?;
        run.get(RUN_ID_FIELD)
            .and_then(Value::as_str)
            .map(str::to_string)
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

    fn replace_all_rows(&mut self, first_load: bool, events: FoldEvents) -> TimelineChange {
        self.log_unknown_timeline_items();
        let base = self.build_rows_with_context();
        let rows_changed = self.write_rows(Some(base), events);
        self.refresh_tool_details();
        let _ = self.refresh_status_labels_at(self.present);
        let _ = self.refresh_thinking_labels_at(self.present);
        self.empty_note = self.compute_empty_note();
        if rows_changed && !first_load {
            self.follow = self.follow.apply(FollowEvent::NewContent);
        }
        TimelineChange {
            rows_reset: rows_changed || first_load,
            changed_row: None,
            first_load,
        }
    }

    fn write_rows(
        &mut self,
        base: Option<(Vec<TimelineRow>, RowContext)>,
        events: FoldEvents,
    ) -> bool {
        if let Some((base_rows, context)) = base {
            self.base_rows = base_rows;
            self.row_context = context;
            self.rebuild_base_positions();
            migrate_open_group_keys(&self.base_rows, &mut self.open_folds);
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
        rows_changed
    }

    fn fold_outcome(&self) -> crate::timeline_folds::FoldOutcome {
        let runs = self.content_runs();
        apply_folds(&self.base_rows, runs, &self.open_folds)
    }

    fn content_runs(&self) -> &[Value] {
        self.content
            .as_deref()
            .map(|content| array_field(content, RUNS_FIELD))
            .unwrap_or(&[])
    }

    fn refold(&mut self) -> bool {
        self.write_rows(None, FoldEvents::default())
    }

    fn rebuild_row_positions(&mut self) {
        self.row_positions.clear();
        for (index, row) in self.rows.iter().enumerate() {
            self.row_positions.insert(row.item_id().to_string(), index);
        }
    }

    fn rebuild_base_positions(&mut self) {
        self.base_row_positions.clear();
        for (index, row) in self.base_rows.iter().enumerate() {
            self.base_row_positions
                .insert(row.item_id().to_string(), index);
        }
    }

    fn log_unknown_timeline_items(&self) {
        let Some(thread_id) = self.thread_id.as_deref() else {
            return;
        };
        let Some(content) = self.content.as_deref() else {
            return;
        };
        let items = array_field(content, ITEMS_FIELD);
        crate::timeline_rows::log_unknown_item_types(thread_id, items);
    }

    pub fn set_early(&mut self, early: Option<EarlyMessage>) -> bool {
        if self.early == early {
            return false;
        }
        self.early = early;
        let base = self.build_rows_with_context();
        let rows_changed = self.write_rows(Some(base), FoldEvents::default());
        self.refresh_tool_details();
        let _ = self.refresh_status_labels_at(self.present);
        let _ = self.refresh_thinking_labels_at(self.present);
        self.empty_note = self.compute_empty_note();
        if rows_changed && !self.rows.is_empty() {
            self.follow = self.follow.apply(FollowEvent::NewContent);
        }
        rows_changed
    }

    pub fn person_scrolled(&mut self, distance_from_end: f32) {
        self.follow = self
            .follow
            .apply(FollowEvent::PersonScrolled { distance_from_end });
    }

    pub fn viewport_moved(&mut self, distance_from_end: f32) {
        if let FollowMode::Released { at_end: true } = self.follow.mode()
            && distance_from_end > crate::timeline_follow::END_BAND
        {
            self.follow = FollowState::new().apply(FollowEvent::Returned {
                follow_was_on: false,
                at_end: false,
            });
        }
    }

    pub fn jump_to_end(&mut self) {
        self.follow = self.follow.apply(FollowEvent::JumpToEnd);
    }

    pub fn copy_row(
        &mut self,
        item_id: &str,
        clipboard: &mut impl ClipboardPort,
        now: Duration,
    ) -> bool {
        let Some(text) = self.copy_source(item_id).map(str::to_string) else {
            return false;
        };
        match clipboard.write(&text) {
            Ok(()) => {
                self.copied = Some(CopiedMark {
                    item_id: item_id.to_string(),
                    until: now.saturating_add(COPY_FEEDBACK),
                });
                true
            }
            Err(reason) => {
                self.copied = None;
                self.notice = Some(TimelineNotice { reason });
                false
            }
        }
    }

    pub fn is_copied(&self, item_id: &str, now: Duration) -> bool {
        self.copied
            .as_ref()
            .is_some_and(|mark| mark.item_id == item_id && now < mark.until)
    }

    pub fn copied_item(&self, now: Duration) -> Option<&str> {
        self.copied
            .as_ref()
            .filter(|mark| now < mark.until)
            .map(|mark| mark.item_id.as_str())
    }

    pub fn expire_copied(&mut self, now: Duration) {
        if self.copied.as_ref().is_some_and(|mark| now >= mark.until) {
            self.copied = None;
        }
    }

    pub fn dismiss_notice(&mut self) {
        self.notice = None;
    }

    pub fn press_approval(
        &mut self,
        request_id: &str,
        decision: ApprovalDecision,
        click_count: usize,
        make_command_id: impl FnMut() -> Result<String, String>,
        port: &mut (impl ApprovalAnswerPort + ?Sized),
    ) -> ApprovalPressOutcome {
        let Some(thread_id) = self.thread_id.clone() else {
            return ApprovalPressOutcome::Ignored;
        };
        let Some(approval) = approval_row_for(&self.rows, request_id) else {
            return ApprovalPressOutcome::Ignored;
        };
        let Some(record) = approval.pending.clone() else {
            return ApprovalPressOutcome::Ignored;
        };
        let card = ApprovalCard::build(ApprovalCardInputs {
            row: &approval,
            record: &record,
            has_state_operate: LOCAL_SESSION_CAN_OPERATE,
            connection_ready: self.connection_ready,
            answer_unavailable: self.answers.answer_unavailable(request_id),
            running_answer: self.answers.running(request_id),
            failed_answer: self.answers.failed_reason(request_id),
        });
        let allowed = card.actions_visible
            && match decision {
                ApprovalDecision::Approve => card.approve_enabled,
                ApprovalDecision::Decline => card.decline_enabled,
            };
        if !allowed {
            return ApprovalPressOutcome::Ignored;
        }
        let request = ApprovalPressRequest {
            thread_id,
            request_id: request_id.to_string(),
            decision,
            click_count,
            has_state_operate: LOCAL_SESSION_CAN_OPERATE,
            live_answer: record.is_live(),
            connection_ready: self.connection_ready,
        };
        self.answers.press(&request, make_command_id, port)
    }

    pub fn answer_finished(
        &mut self,
        command_id: &str,
        result: Result<(), ApprovalAnswerError>,
    ) -> bool {
        !matches!(
            self.answers.finish(command_id, result),
            crate::approval_card::ApprovalFinishOutcome::Ignored
        )
    }

    fn copy_source(&self, item_id: &str) -> Option<&str> {
        self.rows.iter().find_map(|row| match row {
            TimelineRow::User(message) | TimelineRow::Assistant(message)
                if message.item_id == item_id && message.copy_source =>
            {
                Some(message.text.as_ref())
            }
            _ => None,
        })
    }

    fn build_rows_with_context(&self) -> (Vec<TimelineRow>, RowContext) {
        let Some(content) = self.content.as_deref() else {
            return match &self.early {
                Some(early) => (
                    timeline_rows_with_context(&[], &[], &[], Some(early), None).0,
                    RowContext::default(),
                ),
                None => (Vec::new(), RowContext::default()),
            };
        };
        let runs = array_field(content, RUNS_FIELD);
        let pending_requests = array_field(content, PENDING_REQUESTS_FIELD);
        let items = array_field(content, ITEMS_FIELD);
        timeline_rows_with_context(
            runs,
            pending_requests,
            items,
            self.early.as_ref(),
            self.item_overrides.as_deref(),
        )
    }

    fn compute_empty_note(&self) -> bool {
        if self.rows.is_empty() && self.content.is_none() {
            return false;
        }
        let Some(content) = self.content.as_deref() else {
            return false;
        };
        shows_empty_note(&self.rows, array_field(content, RUNS_FIELD))
    }
}

fn array_field<'a>(content: &'a Value, field: &str) -> &'a [Value] {
    content
        .get(field)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

fn pending_request_ids(values: &[Value]) -> Vec<String> {
    values
        .iter()
        .filter_map(|value| {
            value
                .get(REQUEST_ID_FIELD)
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .collect()
}

fn approval_row_for(
    rows: &[TimelineRow],
    request_id: &str,
) -> Option<crate::approval_card::ApprovalRow> {
    rows.iter().find_map(|row| match row {
        TimelineRow::Approval(approval)
            if approval.request_id == request_id && approval.shows_card() =>
        {
            Some(approval.clone())
        }
        _ => None,
    })
}

fn changed_override_ids(old: Option<&ItemOverrides>, new: Option<&ItemOverrides>) -> Vec<String> {
    let mut changed = Vec::new();
    if let Some(new) = new {
        for (id, entry) in new.entries() {
            let same = old
                .and_then(|old| old.get_entry(id))
                .is_some_and(|old_entry| Arc::ptr_eq(old_entry, entry));
            if !same {
                changed.push(id.clone());
            }
        }
    }
    if let Some(old) = old {
        for (id, _) in old.entries() {
            let removed = !new.is_some_and(|new| new.get_entry(id).is_some());
            if removed {
                changed.push(id.clone());
            }
        }
    }
    changed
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

fn fold_events(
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
    let old_max = old_runs.iter().filter_map(run_ordinal).max()?;
    let new_max = new_runs.iter().filter_map(run_ordinal).max()?;
    if new_max <= old_max {
        return None;
    }
    let previous = old_runs
        .iter()
        .find(|run| run_ordinal(run) == Some(old_max))?;
    let previous_id = field(previous, RUN_ID_FIELD)?;
    run_fold_key(old_rows, previous_id)
}

fn run_fold_key(rows: &[TimelineRow], run_id: &str) -> Option<String> {
    rows.iter().find_map(|row| match row {
        TimelineRow::Fold(fold) if fold.kind == FoldKind::Run && fold.run_id == run_id => {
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

#[cfg(test)]
#[path = "timeline_model_fold_tests.rs"]
mod fold_tests;
