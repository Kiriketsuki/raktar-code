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
use crate::timeline_follow::{FollowEvent, FollowMode, FollowState, KeptPlace, KeptPlaces};
use crate::timeline_rows::{
    EarlyMessage, RowContext, TimelineRow, shows_empty_note, timeline_rows_with_context,
};
use crate::timeline_selection::TimelineSelection;
use crate::tool_rows::{DetailSection, ToolDetailCache, sync_tool_details};

mod approvals;
mod folds;
mod history;
mod selection;

use folds::{FoldEvents, fold_events};
pub use history::HistoryApplyChange;
use history::TimelineHistoryData;
pub use selection::{
    APPROVAL_DETAIL_BLOCK_INDEX, APPROVAL_KIND_BLOCK_INDEX, APPROVAL_REASON_BLOCK_INDEX,
    EMPTY_RESPONSE_BLOCK_INDEX, FOLD_ABOVE_BLOCK_INDEX, FOLD_LABEL_BLOCK_INDEX,
    REASONING_BLOCK_OFFSET, TOOL_BODY_BLOCK_INDEX, TOOL_DETAIL_AFTER_BODY_BLOCK_INDEX,
    TOOL_DETAIL_AFTER_HEADER_BLOCK_INDEX, TOOL_HEADER_BLOCK_INDEX,
};

pub const COPY_FEEDBACK: Duration = Duration::from_secs(2);

const RUNS_FIELD: &str = "runs";
const ITEMS_FIELD: &str = "items";
const PENDING_REQUESTS_FIELD: &str = "pending_requests";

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
    held_approvals: BTreeSet<String>,
    connection_ready: bool,
    history_data: TimelineHistoryData,
    selection: TimelineSelection,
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
            held_approvals: BTreeSet::new(),
            connection_ready: true,
            history_data: TimelineHistoryData::new(),
            selection: TimelineSelection::new(),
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

    pub(crate) fn note_tail_grew(&mut self) {
        self.follow = self.follow.apply(FollowEvent::NewContent);
    }

    pub(crate) fn leave_follow_at_end(&mut self) {
        self.follow = self.follow.apply(FollowEvent::Left);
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

    pub fn tool_detail(&self, item_id: &str) -> Option<Arc<[DetailSection]>> {
        self.tool_details.detail(item_id).cloned()
    }

    pub fn toggle_open_row(&mut self, row_id: &str) {
        if !self.open_rows.remove(row_id) {
            self.open_rows.insert(row_id.to_string());
        }
        self.reconcile_selection_for_row(row_id);
    }

    pub fn refresh_tool_details(&mut self) {
        let content_tag = self
            .content
            .as_ref()
            .map(|content| Arc::as_ptr(content) as usize)
            .unwrap_or(0)
            ^ self.history_data.content_version();
        let items = self.history_data.effective_items(self.content.as_deref());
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
        let changed =
            crate::run_status_row::refresh_status_labels(&mut self.rows, runs, now.unix_seconds());
        if let Some(index) = changed
            && let Some(id) = self.rows.get(index).map(|row| row.item_id().to_string())
        {
            self.reconcile_selection_for_row(&id);
        }
        changed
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
                    let old_label = std::mem::replace(&mut fold.label, label.clone());
                    fold.aria_label = match fold.aria_label.strip_prefix(&old_label) {
                        Some(rest) => format!("{label}{rest}"),
                        None => label.clone(),
                    };
                    changed = Some(index);
                }
                _ => {}
            }
        }
        if let Some(index) = changed
            && let Some(id) = self.rows.get(index).map(|row| row.item_id().to_string())
        {
            self.reconcile_selection_for_row(&id);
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
        self.reset_history(self.thread_id.clone());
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
        self.held_approvals.clear();
        self.selection.clear();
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

    pub fn has_loaded_thread(&self) -> bool {
        self.content.is_some()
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
        let history_reset = self.sync_history_snapshot(data);
        self.observe_pending(data);
        let old_content = self.content.clone();
        let content_same = match (&self.content, &data.projection) {
            (Some(left), Some(right)) => Arc::ptr_eq(left, right),
            (None, None) => true,
            _ => false,
        };
        if first_load || !content_same || history_reset {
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
            self.rebuild_merged_items();
            return self.replace_all_rows(first_load, events);
        }
        self.apply_same_content_change(data)
    }

    fn observe_pending(&mut self, data: &ThreadData) {
        let Some(projection) = data.projection.as_deref() else {
            return;
        };
        let ids = approvals::pending_request_ids(array_field(projection, PENDING_REQUESTS_FIELD));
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

    fn replace_all_rows(&mut self, first_load: bool, events: FoldEvents) -> TimelineChange {
        self.log_unknown_timeline_items();
        let base = self.build_rows_with_context();
        let rows_changed = self.write_rows(Some(base), events);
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

    fn rebuild_row_positions(&mut self) {
        self.row_positions.clear();
        for (index, row) in self.rows.iter().enumerate() {
            self.row_positions.insert(row.item_id().to_string(), index);
        }
    }

    fn log_unknown_timeline_items(&self) {
        let Some(thread_id) = self.thread_id.as_deref() else {
            return;
        };
        let items = self.effective_items();
        if !items.is_empty() {
            crate::timeline_rows::log_unknown_item_types(thread_id, items);
        }
    }

    pub fn set_early(&mut self, early: Option<EarlyMessage>) -> bool {
        if self.early == early {
            return false;
        }
        self.early = early;
        let base = self.build_rows_with_context();
        let rows_changed = self.write_rows(Some(base), FoldEvents::default());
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
        let Some(approval) = approvals::approval_row_for(&self.rows, request_id) else {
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
        let items = self.effective_items();
        let (mut rows, context) = if self.held_approvals.is_empty() {
            timeline_rows_with_context(
                runs,
                pending_requests,
                items,
                self.early.as_ref(),
                self.item_overrides.as_deref(),
            )
        } else {
            let (filtered_pending, filtered_items) = approvals::filter_held_requests(
                pending_requests,
                items,
                &self.held_approvals,
                self.item_overrides.as_deref(),
            );
            timeline_rows_with_context(
                runs,
                &filtered_pending,
                &filtered_items,
                self.early.as_ref(),
                self.item_overrides.as_deref(),
            )
        };
        let now = self.present.unix_seconds();
        let _ = crate::run_status_row::refresh_status_labels(&mut rows, runs, now);
        let _ = crate::run_status_row::refresh_thinking_labels(&mut rows, runs, now);
        (rows, context)
    }

    pub(super) fn rebuild_rows_for_approval_hold(&mut self) {
        let base = self.build_rows_with_context();
        let rows_changed = self.write_rows(Some(base), FoldEvents::default());
        self.empty_note = self.compute_empty_note();
        if rows_changed && !self.rows.is_empty() {
            self.follow = self.follow.apply(FollowEvent::NewContent);
        }
    }

    fn compute_empty_note(&self) -> bool {
        if self.history_phase().is_visible() {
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

#[cfg(test)]
#[path = "timeline_model_fold_tests.rs"]
mod fold_tests;
