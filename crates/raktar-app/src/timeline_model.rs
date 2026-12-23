//! Pure timeline view model of spec 11 B7 to B13, B23 to B29, B36 and B60.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;

use crate::local_time::{
    ClockConfig, ClockStyle, LocalZone, PresentTime, ServerTimeText, TimeDisplay,
    format_server_time,
};
use crate::route_view::{ItemOverrides, ThreadData};
use crate::timeline_follow::{FollowEvent, FollowMode, FollowState, KeptPlace, KeptPlaces};
use crate::timeline_rows::{
    EarlyMessage, TimelineRow, shows_empty_note, timeline_rows, timeline_rows_with_overrides,
};

pub const COPY_FEEDBACK: Duration = Duration::from_secs(2);

const THREAD_FIELD: &str = "thread";
const RUNS_FIELD: &str = "runs";
const PENDING_REQUESTS_FIELD: &str = "pending_requests";
const ITEMS_FIELD: &str = "items";

pub trait ClipboardPort {
    fn write(&mut self, text: &str) -> Result<(), String>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimelineNotice {
    pub reason: String,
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
    empty_note: bool,
    follow: FollowState,
    kept: KeptPlaces,
    open_rows: BTreeSet<String>,
    expanded_rows: BTreeSet<String>,
    early: Option<EarlyMessage>,
    notice: Option<TimelineNotice>,
    copied: Option<CopiedMark>,
    clock_style: ClockStyle,
    zone: LocalZone,
    present: PresentTime,
    time_text: ServerTimeText,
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
            empty_note: false,
            follow: FollowState::new(),
            kept: KeptPlaces::new(),
            open_rows: BTreeSet::new(),
            expanded_rows: BTreeSet::new(),
            early: None,
            notice: None,
            copied: None,
            clock_style: ClockStyle::TwentyFourHour,
            zone: LocalZone::system(),
            present: PresentTime::now().unwrap_or(PresentTime::from_unix_seconds(0)),
            time_text: format_server_time,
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

    pub fn toggle_open_row(&mut self, row_id: &str) {
        if !self.open_rows.remove(row_id) {
            self.open_rows.insert(row_id.to_string());
        }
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
            expanded_rows: self.expanded_rows.clone(),
            follow_was_on: self.follow.is_following(),
            at_end,
        };
        self.kept.put(&thread_id, place);
    }

    pub fn open_thread(&mut self, thread_id: Option<String>) -> Option<KeptPlace> {
        self.thread_id = thread_id;
        self.loaded_revision = None;
        self.content = None;
        self.item_overrides = None;
        self.rows.clear();
        self.empty_note = false;
        self.notice = None;
        self.copied = None;
        self.early = None;
        let saved = self.thread_id.as_deref().and_then(|id| self.kept.take(id));
        self.open_rows = saved
            .as_ref()
            .map(|place| place.open_rows.clone())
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
        let Some(data) = data else {
            return false;
        };
        if self.thread_id.as_deref() != Some(data.thread_id.as_str()) {
            return false;
        }
        if self.loaded_revision == Some(data.revision) {
            return false;
        }
        let first_load = self.loaded_revision.is_none();
        self.loaded_revision = Some(data.revision);
        self.content = data.projection.clone();
        self.item_overrides = data.item_overrides.clone();
        let rows = self.build_rows();
        let rows_changed = rows != self.rows;
        self.rows = rows;
        self.empty_note = self.compute_empty_note();
        if rows_changed && !first_load {
            self.follow = self.follow.apply(FollowEvent::NewContent);
        }
        rows_changed || first_load
    }

    pub fn set_early(&mut self, early: Option<EarlyMessage>) -> bool {
        if self.early == early {
            return false;
        }
        self.early = early;
        let rows = self.build_rows();
        let rows_changed = rows != self.rows;
        self.rows = rows;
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

    fn copy_source(&self, item_id: &str) -> Option<&str> {
        self.rows.iter().find_map(|row| match row {
            TimelineRow::User(message) | TimelineRow::Assistant(message)
                if message.item_id == item_id =>
            {
                message.copy_source.as_deref()
            }
            _ => None,
        })
    }

    fn build_rows(&self) -> Vec<TimelineRow> {
        let null = Value::Null;
        let Some(content) = self.content.as_deref() else {
            return match &self.early {
                Some(early) => timeline_rows(&null, &[], &[], &[], Some(early)),
                None => Vec::new(),
            };
        };
        let thread = content.get(THREAD_FIELD).unwrap_or(&null);
        let runs = array_field(content, RUNS_FIELD);
        let pending = array_field(content, PENDING_REQUESTS_FIELD);
        let items = array_field(content, ITEMS_FIELD);
        timeline_rows_with_overrides(
            thread,
            runs,
            pending,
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
