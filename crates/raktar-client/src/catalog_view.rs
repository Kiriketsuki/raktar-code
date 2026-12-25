//! Pure catalog view of spec 14 B11 to B16, B152 and B153.

use std::time::{Duration, Instant};

use raktar_wire::{
    CATALOG_CHANGE_PROJECT_CHANGED, CATALOG_CHANGE_PROJECT_REMOVED, CATALOG_CHANGE_THREAD_CHANGED,
    CATALOG_CHANGE_THREAD_REMOVED, CATALOG_ROW_ID_FIELD, CatalogChange, CatalogLocation,
    CatalogSnapshot, CatalogUpdate,
};
use serde_json::Value;

/// Wait after the last view leaves before closing the catalog stream. Spec 14 B11.
pub const CATALOG_CLOSE_DELAY: Duration = Duration::from_secs(30);
/// Largest snapshot age that still resumes from the cursor. Spec 14 B15.
pub const SNAPSHOT_RESUME_MAX_AGE: Duration = Duration::from_secs(12 * 60 * 60);

const PROFILE_SERVER_VERSION_FIELD: &str = "server_version";
const PROFILE_MIGRATION_HEAD_FIELD: &str = "migration_head";

/// State of the catalog view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CatalogPhase {
    Empty,
    Held,
    Synchronizing,
    Live,
}

/// Work the app does after a catalog event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CatalogAction {
    None,
    /// Open the subscription. Some cursor resumes and None loads a snapshot.
    Open(Option<u64>),
    /// Replace the subscription with a fresh snapshot subscription.
    Reload,
    /// Close the subscription after the idle delay.
    Close,
}

/// Server version and migration head read from an environment profile. Spec 01 B13.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileStamp {
    pub server_version: String,
    pub migration_head: Option<i64>,
}

impl ProfileStamp {
    /// Read server version and optional migration head from an environment profile.
    pub fn from_environment_profile(profile: &Value) -> Option<Self> {
        let server_version = profile
            .get(PROFILE_SERVER_VERSION_FIELD)
            .and_then(Value::as_str)
            .filter(|value| !value.trim().is_empty())?
            .to_string();
        let migration_head = match profile.get(PROFILE_MIGRATION_HEAD_FIELD) {
            None | Some(Value::Null) => None,
            Some(value) => Some(value.as_i64()?),
        };
        Some(Self {
            server_version,
            migration_head,
        })
    }
}

/// Version, migration and load time of the last applied catalog snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotStamp {
    pub server_version: String,
    pub migration_head: Option<i64>,
    pub loaded_at: Instant,
}

/// Input event of the pure catalog view.
#[derive(Debug, Clone, PartialEq)]
pub enum CatalogEvent {
    ViewOpened,
    ViewClosed,
    Snapshot {
        snapshot: CatalogSnapshot,
        server_version: String,
        migration_head: Option<i64>,
    },
    Update(CatalogUpdate),
    /// Completion marker. A catalog replay marker carries its verified cursor.
    Marker(Option<u64>),
    StreamClosed,
    Reconnect {
        server_version: String,
        migration_head: Option<i64>,
    },
    ReplayFailed,
    Tick,
}

/// Local copy of the catalog rows and their update cursor.
#[derive(Debug, Clone, PartialEq)]
pub struct CatalogView {
    projects: Vec<Value>,
    threads: Vec<Value>,
    retired_threads: Vec<Value>,
    cursor: Option<u64>,
    stamp: Option<SnapshotStamp>,
    phase: CatalogPhase,
    views: u32,
    stream_open: bool,
    close_at: Option<Instant>,
    awaiting_snapshot: bool,
}

impl CatalogView {
    pub fn new() -> Self {
        Self {
            projects: Vec::new(),
            threads: Vec::new(),
            retired_threads: Vec::new(),
            cursor: None,
            stamp: None,
            phase: CatalogPhase::Empty,
            views: 0,
            stream_open: false,
            close_at: None,
            awaiting_snapshot: false,
        }
    }

    pub fn projects(&self) -> &[Value] {
        &self.projects
    }

    pub fn threads(&self) -> &[Value] {
        &self.threads
    }

    pub fn retired_threads(&self) -> &[Value] {
        &self.retired_threads
    }

    pub fn cursor(&self) -> Option<u64> {
        self.cursor
    }

    pub fn phase(&self) -> CatalogPhase {
        self.phase
    }

    pub fn stamp(&self) -> Option<&SnapshotStamp> {
        self.stamp.as_ref()
    }

    /// Apply one event with a caller supplied clock value.
    pub fn apply(mut self, event: CatalogEvent, now: Instant) -> (Self, CatalogAction) {
        let action = match event {
            CatalogEvent::ViewOpened => self.on_view_opened(),
            CatalogEvent::ViewClosed => self.on_view_closed(now),
            CatalogEvent::Snapshot {
                snapshot,
                server_version,
                migration_head,
            } => self.on_snapshot(snapshot, server_version, migration_head, now),
            CatalogEvent::Update(update) => self.on_update(update),
            CatalogEvent::Marker(cursor) => self.on_marker(cursor),
            CatalogEvent::StreamClosed => self.on_stream_closed(),
            CatalogEvent::Reconnect {
                server_version,
                migration_head,
            } => self.on_reconnect(now, &server_version, migration_head),
            CatalogEvent::ReplayFailed => self.on_replay_failed(),
            CatalogEvent::Tick => self.on_tick(now),
        };
        (self, action)
    }

    fn on_view_opened(&mut self) -> CatalogAction {
        if self.views > 0 {
            self.views = self.views.saturating_add(1);
            return CatalogAction::None;
        }
        self.views = 1;
        self.close_at = None;
        if self.stream_open {
            return CatalogAction::None;
        }
        self.stream_open = true;
        self.awaiting_snapshot = false;
        self.phase = CatalogPhase::Synchronizing;
        CatalogAction::Open(None)
    }

    fn on_view_closed(&mut self, now: Instant) -> CatalogAction {
        if self.views == 0 {
            return CatalogAction::None;
        }
        self.views = self.views.saturating_sub(1);
        if self.views == 0 && self.stream_open {
            self.close_at = Some(now.checked_add(CATALOG_CLOSE_DELAY).unwrap_or(now));
        }
        CatalogAction::None
    }

    fn on_tick(&mut self, now: Instant) -> CatalogAction {
        let due = self.close_at.is_some_and(|at| now >= at);
        if self.views == 0 && self.stream_open && due {
            self.stream_open = false;
            self.close_at = None;
            self.phase = if self.cursor.is_some() {
                CatalogPhase::Held
            } else {
                CatalogPhase::Empty
            };
            return CatalogAction::Close;
        }
        CatalogAction::None
    }

    fn on_snapshot(
        &mut self,
        snapshot: CatalogSnapshot,
        server_version: String,
        migration_head: Option<i64>,
        now: Instant,
    ) -> CatalogAction {
        self.projects = snapshot.projects;
        self.threads = snapshot.threads;
        self.retired_threads = snapshot.retired_threads;
        self.cursor = Some(snapshot.cursor);
        self.stamp = if server_version.trim().is_empty() {
            None
        } else {
            Some(SnapshotStamp {
                server_version,
                migration_head,
                loaded_at: now,
            })
        };
        self.awaiting_snapshot = false;
        self.phase = CatalogPhase::Synchronizing;
        CatalogAction::None
    }

    fn on_marker(&mut self, marker_cursor: Option<u64>) -> CatalogAction {
        if self.awaiting_snapshot || self.cursor.is_none() {
            return CatalogAction::None;
        }
        if let Some(marker) = marker_cursor {
            self.cursor = Some(self.cursor.map_or(marker, |old| old.max(marker)));
        }
        self.phase = CatalogPhase::Live;
        CatalogAction::None
    }

    fn on_stream_closed(&mut self) -> CatalogAction {
        self.stream_open = false;
        self.close_at = None;
        self.phase = if self.cursor.is_some() {
            CatalogPhase::Held
        } else {
            CatalogPhase::Empty
        };
        CatalogAction::None
    }

    fn on_reconnect(
        &mut self,
        now: Instant,
        server_version: &str,
        migration_head: Option<i64>,
    ) -> CatalogAction {
        self.stream_open = true;
        self.close_at = None;
        self.phase = CatalogPhase::Synchronizing;
        if !self.awaiting_snapshot
            && self.can_resume(now, server_version, migration_head)
            && let Some(cursor) = self.cursor
        {
            return CatalogAction::Open(Some(cursor));
        }
        self.awaiting_snapshot = true;
        CatalogAction::Open(None)
    }

    fn can_resume(&self, now: Instant, server_version: &str, migration_head: Option<i64>) -> bool {
        if server_version.trim().is_empty() {
            return false;
        }
        let Some(stamp) = &self.stamp else {
            return false;
        };
        if stamp.server_version != server_version || stamp.migration_head != migration_head {
            return false;
        }
        now.saturating_duration_since(stamp.loaded_at) < SNAPSHOT_RESUME_MAX_AGE
    }

    /// A failed replay keeps the rows and loads a fresh snapshot. Spec 14 B16.
    fn on_replay_failed(&mut self) -> CatalogAction {
        self.awaiting_snapshot = true;
        self.phase = CatalogPhase::Synchronizing;
        CatalogAction::Reload
    }

    fn on_update(&mut self, update: CatalogUpdate) -> CatalogAction {
        if self.awaiting_snapshot {
            return CatalogAction::None;
        }
        let Some(current) = self.cursor else {
            self.awaiting_snapshot = true;
            self.phase = CatalogPhase::Synchronizing;
            return CatalogAction::Reload;
        };
        if update.cursor <= current {
            return CatalogAction::None;
        }
        if let Some(change) = update.change {
            self.apply_change(change);
        }
        self.cursor = Some(update.cursor);
        CatalogAction::None
    }

    fn apply_change(&mut self, change: CatalogChange) {
        match change.change_type.as_str() {
            CATALOG_CHANGE_PROJECT_CHANGED => self.upsert_project(&change),
            // Spec 14 B153: a removal of an unknown project changes no row.
            CATALOG_CHANGE_PROJECT_REMOVED => {
                if let Some(id) = row_id(&change) {
                    remove_row(&mut self.projects, &id);
                }
            }
            CATALOG_CHANGE_THREAD_CHANGED => self.upsert_thread(&change),
            // Spec 14 B153: a removal of an unknown thread changes no row.
            CATALOG_CHANGE_THREAD_REMOVED => {
                if let Some(id) = row_id(&change) {
                    remove_row(&mut self.threads, &id);
                    remove_row(&mut self.retired_threads, &id);
                }
            }
            // An unknown change type advances the cursor and changes no row.
            _ => {}
        }
    }

    fn upsert_project(&mut self, change: &CatalogChange) {
        let Some(record) = change.record.as_ref() else {
            return;
        };
        let Some(id) = row_id(change) else {
            return;
        };
        // Spec 14 B152: a full row of a missing project inserts it.
        replace_or_push(&mut self.projects, &id, record.clone());
    }

    fn upsert_thread(&mut self, change: &CatalogChange) {
        let Some(record) = change.record.as_ref() else {
            return;
        };
        let Some(id) = row_id(change) else {
            return;
        };
        match change.location {
            Some(CatalogLocation::Retired) => self.move_thread_to_retired(&id, record.clone()),
            Some(CatalogLocation::Archived) => {
                remove_row(&mut self.threads, &id);
                remove_row(&mut self.retired_threads, &id);
            }
            Some(CatalogLocation::Active) | None => {
                // Spec 14 B152: a full row of a missing thread inserts it.
                remove_row(&mut self.retired_threads, &id);
                replace_or_push(&mut self.threads, &id, record.clone());
            }
        }
    }

    fn move_thread_to_retired(&mut self, id: &str, record: Value) {
        // Spec 14 B153: a retired update also adds a thread that the view lacks.
        remove_row(&mut self.threads, id);
        replace_or_push(&mut self.retired_threads, id, record);
    }
}

impl Default for CatalogView {
    fn default() -> Self {
        Self::new()
    }
}

fn row_id(change: &CatalogChange) -> Option<String> {
    change.id.clone().or_else(|| {
        change
            .record
            .as_ref()
            .and_then(|record| record.get(CATALOG_ROW_ID_FIELD))
            .and_then(Value::as_str)
            .map(str::to_string)
    })
}

fn row_position(rows: &[Value], id: &str) -> Option<usize> {
    rows.iter().position(|row| {
        row.get(CATALOG_ROW_ID_FIELD)
            .and_then(Value::as_str)
            .is_some_and(|value| value == id)
    })
}

fn replace_or_push(rows: &mut Vec<Value>, id: &str, record: Value) {
    let position = row_position(rows, id);
    if let Some(index) = position
        && let Some(existing) = rows.get_mut(index)
    {
        *existing = record;
        return;
    }
    rows.push(record);
}

fn remove_row(rows: &mut Vec<Value>, id: &str) {
    rows.retain(|row| {
        row.get(CATALOG_ROW_ID_FIELD)
            .and_then(Value::as_str)
            .is_none_or(|value| value != id)
    });
}
