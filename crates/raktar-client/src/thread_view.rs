//! Pure thread view of spec 14 B17 to B24.

use std::time::{Duration, Instant};

use raktar_wire::{
    ACTIVITY_ITEM_CHANGED_EVENT, THREAD_DELETED_EVENT, THREAD_EVENT_TYPES, THREAD_RENAMED_EVENT,
    THREAD_RETIRED_EVENT, TextChunk, ThreadSnapshot, ThreadUpdate,
};
use serde_json::Value;

/// Time a closed thread view stays in memory. Spec 14 B18.
pub const THREAD_KEEP_DELAY: Duration = Duration::from_secs(5 * 60);
/// Delay before a timeline note appears. Spec 14 B23.
pub const NOTE_DELAY: Duration = Duration::from_millis(400);
/// Minimum time a timeline note stays visible. Spec 14 B23.
pub const NOTE_STAY: Duration = Duration::from_millis(400);
/// Number of text delta mismatches before full updates. Spec 14 B21.
pub const THREAD_TEXT_LIMIT: u8 = 2;

const EVENT_TYPE_FIELD: &str = "type";
const EVENT_PAYLOAD_FIELD: &str = "payload";
const PROJECTION_THREAD_FIELD: &str = "thread";
const PAYLOAD_ITEM_FIELD: &str = "item";
const ITEMS_FIELD: &str = "items";
const ITEM_ID_FIELD: &str = "item_id";
const ORDINAL_FIELD: &str = "ordinal";
const BODY_FIELD: &str = "body";
const TEXT_FIELD: &str = "text";
const STATUS_FIELD: &str = "status";
const UPDATED_AT_FIELD: &str = "updated_at";
const COMPLETED_STATUS: &str = "completed";
const MISSING_ORDINAL: u64 = u64::MAX;

/// Predicate that says whether a thread event type is known.
pub type ThreadEventClassifier = fn(&str) -> bool;

/// Default classifier from the wire event list.
pub fn default_event_classifier(event_type: &str) -> bool {
    THREAD_EVENT_TYPES.contains(&event_type)
}

/// State of the thread view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThreadPhase {
    Empty,
    Held,
    Synchronizing,
    Live,
    Deleted,
}

/// Note shown at the timeline end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThreadNote {
    Loading,
    Syncing,
    Failed,
}

/// Work the app does after a thread event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThreadAction {
    None,
    Subscribe {
        cursor: Option<u64>,
        stream_text: bool,
    },
    FreshSnapshot {
        stream_text: bool,
    },
    Unsubscribe,
}

/// Input event of the pure thread view.
#[derive(Debug, Clone, PartialEq)]
pub enum ThreadEvent {
    ViewOpened,
    ViewClosed,
    Snapshot(ThreadSnapshot),
    Update(ThreadUpdate),
    Marker,
    ReplayFailed,
    SubscriptionFailed,
    StreamClosed,
    Reconnect,
    Tick,
}

#[derive(Debug, Clone, PartialEq)]
struct NoteTracker {
    condition: Option<ThreadNote>,
    since: Option<Instant>,
    visible: Option<ThreadNote>,
    shown_at: Option<Instant>,
}

impl NoteTracker {
    fn new() -> Self {
        Self {
            condition: None,
            since: None,
            visible: None,
            shown_at: None,
        }
    }

    fn visible(&self) -> Option<ThreadNote> {
        self.visible
    }

    fn update(&mut self, desired: Option<ThreadNote>, now: Instant) {
        if desired != self.condition {
            self.condition = desired;
            self.since = desired.map(|_| now);
        }
        if let (Some(note), Some(shown)) = (self.visible, self.shown_at) {
            let stay_end = shown.checked_add(NOTE_STAY).unwrap_or(now);
            if now < stay_end || self.condition == Some(note) {
                return;
            }
            self.visible = None;
            self.shown_at = None;
        }
        let (Some(condition), Some(since)) = (self.condition, self.since) else {
            return;
        };
        let appear_at = since.checked_add(NOTE_DELAY).unwrap_or(now);
        if now >= appear_at && self.visible.is_none() {
            self.visible = Some(condition);
            self.shown_at = Some(now);
        }
    }
}

/// Local copy of one thread projection and its update cursor.
#[derive(Debug, Clone)]
pub struct ThreadView {
    projection: Option<Value>,
    older_page_token: Option<String>,
    has_older_items: bool,
    cursor: Option<u64>,
    phase: ThreadPhase,
    views: u32,
    stream_open: bool,
    keep_until: Option<Instant>,
    full_updates: bool,
    mismatches: u8,
    failed: bool,
    awaiting_snapshot: bool,
    note: NoteTracker,
    classifier: ThreadEventClassifier,
}

impl ThreadView {
    pub fn new() -> Self {
        Self::with_classifier(default_event_classifier)
    }

    /// Build a view with a caller supplied event classifier.
    pub fn with_classifier(classifier: ThreadEventClassifier) -> Self {
        Self {
            projection: None,
            older_page_token: None,
            has_older_items: false,
            cursor: None,
            phase: ThreadPhase::Empty,
            views: 0,
            stream_open: false,
            keep_until: None,
            full_updates: false,
            mismatches: 0,
            failed: false,
            awaiting_snapshot: false,
            note: NoteTracker::new(),
            classifier,
        }
    }

    pub fn projection(&self) -> Option<&Value> {
        self.projection.as_ref()
    }

    pub fn older_page_token(&self) -> Option<&str> {
        self.older_page_token.as_deref()
    }

    pub fn has_older_items(&self) -> bool {
        self.has_older_items
    }

    pub fn cursor(&self) -> Option<u64> {
        self.cursor
    }

    pub fn phase(&self) -> ThreadPhase {
        self.phase
    }

    pub fn note(&self) -> Option<ThreadNote> {
        self.note.visible()
    }

    pub fn full_updates(&self) -> bool {
        self.full_updates
    }

    /// Apply one event with a caller supplied clock value.
    pub fn apply(mut self, event: ThreadEvent, now: Instant) -> (Self, ThreadAction) {
        let action = match event {
            ThreadEvent::ViewOpened => self.on_view_opened(),
            ThreadEvent::ViewClosed => self.on_view_closed(now),
            ThreadEvent::Snapshot(snapshot) => self.on_snapshot(snapshot),
            ThreadEvent::Update(update) => self.on_update(update),
            ThreadEvent::Marker => self.on_marker(),
            ThreadEvent::ReplayFailed => self.on_replay_failed(),
            ThreadEvent::SubscriptionFailed => self.on_subscription_failed(),
            ThreadEvent::StreamClosed => self.on_stream_closed(),
            ThreadEvent::Reconnect => self.on_reconnect(),
            ThreadEvent::Tick => self.on_tick(now),
        };
        let desired = self.desired_note();
        self.note.update(desired, now);
        (self, action)
    }

    fn desired_note(&self) -> Option<ThreadNote> {
        if self.phase == ThreadPhase::Deleted {
            return None;
        }
        if self.failed {
            return Some(ThreadNote::Failed);
        }
        if self.phase != ThreadPhase::Synchronizing {
            return None;
        }
        if self.projection.is_some() {
            Some(ThreadNote::Syncing)
        } else {
            Some(ThreadNote::Loading)
        }
    }

    fn on_view_opened(&mut self) -> ThreadAction {
        if self.phase == ThreadPhase::Deleted {
            return ThreadAction::None;
        }
        if self.views > 0 {
            self.views = self.views.saturating_add(1);
            return ThreadAction::None;
        }
        self.views = 1;
        self.keep_until = None;
        let stream_text = !self.full_updates;
        if self.stream_open {
            self.phase = ThreadPhase::Synchronizing;
            return ThreadAction::None;
        }
        self.stream_open = true;
        self.phase = ThreadPhase::Synchronizing;
        if let Some(cursor) = self.cursor {
            self.awaiting_snapshot = false;
            return ThreadAction::Subscribe {
                cursor: Some(cursor),
                stream_text,
            };
        }
        self.awaiting_snapshot = true;
        ThreadAction::Subscribe {
            cursor: None,
            stream_text,
        }
    }

    fn on_view_closed(&mut self, now: Instant) -> ThreadAction {
        if self.phase == ThreadPhase::Deleted {
            return ThreadAction::None;
        }
        if self.views == 0 {
            return ThreadAction::None;
        }
        self.views = self.views.saturating_sub(1);
        if self.views > 0 {
            return ThreadAction::None;
        }
        self.keep_until = Some(now.checked_add(THREAD_KEEP_DELAY).unwrap_or(now));
        self.phase = if self.projection.is_some() {
            ThreadPhase::Held
        } else {
            ThreadPhase::Empty
        };
        if self.stream_open {
            self.stream_open = false;
            ThreadAction::Unsubscribe
        } else {
            ThreadAction::None
        }
    }

    fn on_tick(&mut self, now: Instant) -> ThreadAction {
        if self.phase == ThreadPhase::Deleted {
            return ThreadAction::None;
        }
        let due = self.keep_until.is_some_and(|at| now >= at);
        if self.views == 0 && due {
            self.projection = None;
            self.older_page_token = None;
            self.has_older_items = false;
            self.cursor = None;
            self.phase = ThreadPhase::Empty;
            self.keep_until = None;
            self.full_updates = false;
            self.mismatches = 0;
            self.failed = false;
            self.awaiting_snapshot = false;
        }
        ThreadAction::None
    }

    fn on_snapshot(&mut self, snapshot: ThreadSnapshot) -> ThreadAction {
        self.projection = Some(snapshot.projection);
        self.older_page_token = snapshot.older_page_token;
        self.has_older_items = snapshot.has_older_items.unwrap_or(false);
        self.cursor = Some(snapshot.cursor);
        self.failed = false;
        self.awaiting_snapshot = false;
        self.phase = ThreadPhase::Synchronizing;
        ThreadAction::None
    }

    fn on_marker(&mut self) -> ThreadAction {
        if self.awaiting_snapshot || self.cursor.is_none() {
            return ThreadAction::None;
        }
        self.phase = ThreadPhase::Live;
        self.failed = false;
        ThreadAction::None
    }

    fn on_replay_failed(&mut self) -> ThreadAction {
        self.awaiting_snapshot = true;
        self.phase = ThreadPhase::Synchronizing;
        ThreadAction::FreshSnapshot {
            stream_text: !self.full_updates,
        }
    }

    fn on_subscription_failed(&mut self) -> ThreadAction {
        self.failed = true;
        self.phase = ThreadPhase::Synchronizing;
        ThreadAction::None
    }

    fn on_stream_closed(&mut self) -> ThreadAction {
        self.stream_open = false;
        if self.phase != ThreadPhase::Deleted {
            self.phase = if self.projection.is_some() {
                ThreadPhase::Held
            } else {
                ThreadPhase::Empty
            };
        }
        ThreadAction::None
    }

    fn on_reconnect(&mut self) -> ThreadAction {
        if self.phase == ThreadPhase::Deleted || self.views == 0 {
            return ThreadAction::None;
        }
        self.stream_open = true;
        self.phase = ThreadPhase::Synchronizing;
        let stream_text = !self.full_updates;
        if !self.awaiting_snapshot
            && let Some(cursor) = self.cursor
        {
            return ThreadAction::Subscribe {
                cursor: Some(cursor),
                stream_text,
            };
        }
        self.awaiting_snapshot = true;
        ThreadAction::Subscribe {
            cursor: None,
            stream_text,
        }
    }

    fn on_update(&mut self, update: ThreadUpdate) -> ThreadAction {
        if self.phase == ThreadPhase::Deleted || self.awaiting_snapshot {
            return ThreadAction::None;
        }
        let Some(current) = self.cursor else {
            self.awaiting_snapshot = true;
            self.phase = ThreadPhase::Synchronizing;
            return ThreadAction::FreshSnapshot {
                stream_text: !self.full_updates,
            };
        };
        if update.cursor <= current {
            return ThreadAction::None;
        }
        if let Some(event) = update.event {
            return self.on_event(update.cursor, event);
        }
        if let Some(chunk) = update.text_chunk {
            return self.on_text_chunk(update.cursor, chunk);
        }
        self.cursor = Some(update.cursor);
        ThreadAction::None
    }

    fn on_event(&mut self, cursor: u64, event: Value) -> ThreadAction {
        let event_type = event
            .get(EVENT_TYPE_FIELD)
            .and_then(Value::as_str)
            .unwrap_or("");
        if !(self.classifier)(event_type) {
            self.cursor = Some(cursor);
            return ThreadAction::None;
        }
        if event_type == THREAD_DELETED_EVENT {
            return self.on_deleted(cursor);
        }
        if event_type == ACTIVITY_ITEM_CHANGED_EVENT {
            self.apply_activity_item(&event);
            self.cursor = Some(cursor);
            return ThreadAction::None;
        }
        if matches!(event_type, THREAD_RENAMED_EVENT | THREAD_RETIRED_EVENT) {
            self.apply_thread_record(&event);
        }
        self.cursor = Some(cursor);
        ThreadAction::None
    }

    fn on_deleted(&mut self, cursor: u64) -> ThreadAction {
        self.cursor = Some(cursor);
        self.projection = None;
        self.older_page_token = None;
        self.has_older_items = false;
        self.phase = ThreadPhase::Deleted;
        self.stream_open = false;
        self.keep_until = None;
        self.failed = false;
        ThreadAction::Unsubscribe
    }

    fn apply_thread_record(&mut self, event: &Value) {
        let Some(payload) = event.get(EVENT_PAYLOAD_FIELD) else {
            return;
        };
        let Some(projection) = self.projection.as_mut().and_then(Value::as_object_mut) else {
            return;
        };
        projection.insert(PROJECTION_THREAD_FIELD.to_string(), payload.clone());
    }

    fn apply_activity_item(&mut self, event: &Value) {
        let Some(item) = event
            .get(EVENT_PAYLOAD_FIELD)
            .and_then(|payload| payload.get(PAYLOAD_ITEM_FIELD))
        else {
            return;
        };
        let Some(projection) = self.projection.as_mut() else {
            return;
        };
        apply_item_update(projection, item.clone());
    }

    fn on_text_chunk(&mut self, cursor: u64, chunk: TextChunk) -> ThreadAction {
        let applied = match self.projection.as_mut() {
            Some(projection) => apply_chunk(projection, &chunk),
            None => false,
        };
        if !applied {
            return self.on_mismatch();
        }
        self.cursor = Some(cursor);
        ThreadAction::None
    }

    fn on_mismatch(&mut self) -> ThreadAction {
        self.mismatches = self.mismatches.saturating_add(1);
        if self.mismatches >= THREAD_TEXT_LIMIT {
            self.full_updates = true;
        }
        self.awaiting_snapshot = true;
        self.phase = ThreadPhase::Synchronizing;
        ThreadAction::FreshSnapshot {
            stream_text: !self.full_updates,
        }
    }
}

impl Default for ThreadView {
    fn default() -> Self {
        Self::new()
    }
}

fn apply_chunk(projection: &mut Value, chunk: &TextChunk) -> bool {
    let Some(row) = item_mut(projection, &chunk.target_id) else {
        return false;
    };
    if !append_chunk_text(row, chunk.offset, &chunk.chunk) {
        return false;
    }
    set_item_meta(row, chunk);
    true
}

fn append_chunk_text(row: &mut Value, offset: u64, chunk: &str) -> bool {
    let Some(body) = row.get_mut(BODY_FIELD) else {
        return false;
    };
    let Some(Value::String(text)) = body.get_mut(TEXT_FIELD) else {
        return false;
    };
    let length = u64::try_from(text.encode_utf16().count()).unwrap_or(u64::MAX);
    if length != offset {
        return false;
    }
    text.push_str(chunk);
    true
}

fn set_item_meta(row: &mut Value, chunk: &TextChunk) {
    let Some(object) = row.as_object_mut() else {
        return;
    };
    if chunk.is_final == Some(true) {
        object.insert(
            STATUS_FIELD.to_string(),
            Value::String(COMPLETED_STATUS.to_string()),
        );
    }
    if let Some(updated_at) = &chunk.updated_at {
        object.insert(
            UPDATED_AT_FIELD.to_string(),
            Value::String(updated_at.as_str().to_string()),
        );
    }
}

fn item_mut<'a>(projection: &'a mut Value, target_id: &str) -> Option<&'a mut Value> {
    projection
        .get_mut(ITEMS_FIELD)?
        .as_array_mut()?
        .iter_mut()
        .find(|row| row.get(ITEM_ID_FIELD).and_then(Value::as_str) == Some(target_id))
}

fn apply_item_update(projection: &mut Value, item: Value) {
    let Some(item_id) = item
        .get(ITEM_ID_FIELD)
        .and_then(Value::as_str)
        .map(str::to_string)
    else {
        return;
    };
    let Some(rows) = items_mut(projection) else {
        return;
    };
    if let Some(row) = rows
        .iter_mut()
        .find(|row| row.get(ITEM_ID_FIELD).and_then(Value::as_str) == Some(item_id.as_str()))
    {
        *row = item;
    } else {
        rows.push(item);
    }
    rows.sort_by_key(|row| {
        row.get(ORDINAL_FIELD)
            .and_then(Value::as_u64)
            .unwrap_or(MISSING_ORDINAL)
    });
}

fn items_mut(projection: &mut Value) -> Option<&mut Vec<Value>> {
    let object = projection.as_object_mut()?;
    if !matches!(object.get(ITEMS_FIELD), Some(Value::Array(_))) {
        object.insert(ITEMS_FIELD.to_string(), Value::Array(Vec::new()));
    }
    object.get_mut(ITEMS_FIELD)?.as_array_mut()
}
