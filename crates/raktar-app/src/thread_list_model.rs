//! Pure thread list model of spec 09 B1 to B18, E13 to E15, A1 to A12.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use jiff::Timestamp;
use raktar_client::ConnectionState;

use crate::catalog_data::{PresentedRunRow, ServerVisitTime, ThreadRow};
use crate::texts;

pub const STATUS_QUEUED: &str = "queued";
pub const STATUS_PREPARING: &str = "preparing";
pub const STATUS_STARTING: &str = "starting";
pub const STATUS_RUNNING: &str = "running";
pub const STATUS_COMPLETED: &str = "completed";
pub const STATUS_FAILED: &str = "failed";
const MILLIS_PER_SECOND: i64 = 1_000;
const SECONDS_PER_MINUTE: i64 = 60;
const SECONDS_PER_HOUR: i64 = 3_600;
const SECONDS_PER_DAY: i64 = 86_400;
const MILLIS_PER_MINUTE: i64 = 60_000;
pub const EVERY_SECOND: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnreadState {
    None,
    Completion,
    Failure,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ThreadRowMark {
    pub pending_request: bool,
    pub open: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadListRow {
    pub thread_id: String,
    pub title: String,
    pub label: Option<String>,
    pub time_text: Option<String>,
    pub mark: ThreadRowMark,
    pub screen_reader_name: String,
    work_tick: bool,
    relative_at: Option<Timestamp>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThreadListTick {
    None,
    EverySecond,
    Minute { due_ms: i64 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadList {
    pub rows: Vec<ThreadListRow>,
    pub tick: ThreadListTick,
}

pub struct ThreadListInput<'a> {
    pub rows: &'a [ThreadRow],
    pub connection: ConnectionState,
    pub open_thread: Option<&'a str>,
    pub saved_visits: &'a BTreeMap<String, i64>,
    pub now: Timestamp,
}

#[derive(Debug, Clone)]
pub struct ThreadListKey {
    pub rows: Arc<Vec<ThreadRow>>,
    pub connection: ConnectionState,
    pub open_thread: Option<String>,
    pub visits_revision: u64,
    pub tick_revision: u64,
    pub drafts_revision: u64,
}

impl PartialEq for ThreadListKey {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.rows, &other.rows)
            && self.connection == other.connection
            && self.open_thread == other.open_thread
            && self.visits_revision == other.visits_revision
            && self.tick_revision == other.tick_revision
            && self.drafts_revision == other.drafts_revision
    }
}

impl Eq for ThreadListKey {}

pub fn build_thread_list(input: ThreadListInput<'_>) -> ThreadList {
    let mut rows: Vec<&ThreadRow> = input.rows.iter().filter(|row| !row.retired).collect();
    rows.sort_by(|left, right| {
        order_time(right)
            .cmp(&order_time(left))
            .then_with(|| left.thread_id.cmp(&right.thread_id))
    });
    let finished: Vec<ThreadListRow> = rows.iter().map(|row| build_row(&input, row)).collect();
    let tick = thread_list_tick(&finished, input.now);
    ThreadList {
        rows: finished,
        tick,
    }
}

pub fn effective_last_visit(
    row: &ThreadRow,
    saved_visits: &BTreeMap<String, i64>,
) -> Option<Timestamp> {
    let server = match row.last_visited_at {
        ServerVisitTime::Value(value) => value,
        ServerVisitTime::Absent => None,
    };
    let saved = saved_visits
        .get(&row.thread_id)
        .and_then(|millis| Timestamp::from_millisecond(*millis).ok());
    server.max(saved)
}

pub fn saved_visit_covered(row: &ThreadRow, saved_ms: i64) -> bool {
    let ServerVisitTime::Value(Some(server)) = row.last_visited_at else {
        return false;
    };
    Timestamp::from_millisecond(saved_ms).is_ok_and(|saved| server >= saved)
}

pub fn remove_server_covered_visit(
    row: &ThreadRow,
    saved_visits: &mut BTreeMap<String, i64>,
) -> bool {
    let Some(saved_ms) = saved_visits.get(&row.thread_id).copied() else {
        return false;
    };
    if !saved_visit_covered(row, saved_ms) {
        return false;
    }
    saved_visits.remove(&row.thread_id);
    true
}

pub fn unread_state(
    presented_run: Option<&PresentedRunRow>,
    last_visit: Option<Timestamp>,
) -> UnreadState {
    let Some(run) = presented_run else {
        return UnreadState::None;
    };
    let Some(finish) = run.completed_at else {
        return UnreadState::None;
    };
    match run.status.as_str() {
        STATUS_COMPLETED => match last_visit {
            Some(visit) if finish > visit => UnreadState::Completion,
            _ => UnreadState::None,
        },
        STATUS_FAILED => match last_visit {
            Some(visit) if finish > visit => UnreadState::Failure,
            None => UnreadState::Failure,
            _ => UnreadState::None,
        },
        _ => UnreadState::None,
    }
}

pub fn format_work_time(now: Timestamp, start: Timestamp) -> String {
    let millis = (now.as_millisecond() - start.as_millisecond()).max(0);
    let seconds = millis / MILLIS_PER_SECOND;
    if seconds < SECONDS_PER_MINUTE {
        return format!("{seconds}s");
    }
    if seconds < SECONDS_PER_HOUR {
        return format!("{}m", seconds / SECONDS_PER_MINUTE);
    }
    let minutes = seconds / SECONDS_PER_MINUTE;
    format!(
        "{}h {}m",
        minutes / SECONDS_PER_MINUTE,
        minutes % SECONDS_PER_MINUTE
    )
}

pub fn format_relative_time(now: Timestamp, at: Timestamp) -> String {
    let millis = (now.as_millisecond() - at.as_millisecond()).max(0);
    let seconds = millis / MILLIS_PER_SECOND;
    if seconds < SECONDS_PER_MINUTE {
        return texts::THREAD_TIME_NOW.to_string();
    }
    if seconds < SECONDS_PER_HOUR {
        return format!("{}m", seconds / SECONDS_PER_MINUTE);
    }
    if seconds < SECONDS_PER_DAY {
        return format!("{}h", seconds / SECONDS_PER_HOUR);
    }
    format!("{}d", seconds / SECONDS_PER_DAY)
}

pub fn thread_list_tick(rows: &[ThreadListRow], now: Timestamp) -> ThreadListTick {
    if rows.iter().any(|row| row.work_tick) {
        return ThreadListTick::EverySecond;
    }
    let now_ms = now.as_millisecond();
    let mut due: Option<i64> = None;
    for row in rows {
        let Some(at) = row.relative_at else {
            continue;
        };
        let row_due = next_minute_tick(now_ms, at.as_millisecond());
        due = Some(due.map_or(row_due, |current| current.min(row_due)));
    }
    match due {
        Some(due_ms) => ThreadListTick::Minute { due_ms },
        None => ThreadListTick::None,
    }
}

struct RowContent {
    label: Option<String>,
    time_text: Option<String>,
    work_tick: bool,
    relative_at: Option<Timestamp>,
}

fn build_row(input: &ThreadListInput<'_>, row: &ThreadRow) -> ThreadListRow {
    let last_visit = effective_last_visit(row, input.saved_visits);
    let content = row_content(row, input.connection, input.now, last_visit);
    let mark = ThreadRowMark {
        pending_request: row.pending_request.is_some()
            && input.connection == ConnectionState::Connected,
        open: input.open_thread == Some(row.thread_id.as_str()),
    };
    let screen_reader_name = screen_reader_name(
        &row.title,
        content.label.as_deref(),
        content.time_text.as_deref(),
        mark,
    );
    ThreadListRow {
        thread_id: row.thread_id.clone(),
        title: row.title.clone(),
        label: content.label,
        time_text: content.time_text,
        mark,
        screen_reader_name,
        work_tick: content.work_tick,
        relative_at: content.relative_at,
    }
}

fn row_content(
    row: &ThreadRow,
    connection: ConnectionState,
    now: Timestamp,
    last_visit: Option<Timestamp>,
) -> RowContent {
    let active = active_run(row);
    if connection != ConnectionState::Connected
        && (active.is_some() || row.pending_request.is_some())
    {
        return RowContent {
            label: Some(texts::thread_row_connection_label(connection).to_string()),
            time_text: None,
            work_tick: false,
            relative_at: None,
        };
    }
    if row.pending_request.is_some() {
        return RowContent {
            label: None,
            time_text: None,
            work_tick: false,
            relative_at: None,
        };
    }
    if let Some(run) = active {
        return active_content(run, now);
    }
    match unread_state(row.presented_run.as_ref(), last_visit) {
        UnreadState::Failure => RowContent {
            label: Some(texts::THREAD_ROW_LABEL_FAILED.to_string()),
            time_text: None,
            work_tick: false,
            relative_at: None,
        },
        UnreadState::Completion => RowContent {
            label: Some(texts::THREAD_ROW_LABEL_DONE.to_string()),
            time_text: None,
            work_tick: false,
            relative_at: None,
        },
        UnreadState::None => activity_content(row, now),
    }
}

fn active_content(run: &PresentedRunRow, now: Timestamp) -> RowContent {
    let label = if run.status == STATUS_PREPARING {
        texts::THREAD_ROW_LABEL_SETTING_UP
    } else {
        texts::THREAD_ROW_LABEL_WORKING
    };
    RowContent {
        label: Some(label.to_string()),
        time_text: run.started_at.map(|start| format_work_time(now, start)),
        work_tick: run.started_at.is_some(),
        relative_at: None,
    }
}

fn activity_content(row: &ThreadRow, now: Timestamp) -> RowContent {
    let at = latest_activity_time(row);
    RowContent {
        label: None,
        time_text: at.map(|time| format_relative_time(now, time)),
        work_tick: false,
        relative_at: at,
    }
}

fn active_run(row: &ThreadRow) -> Option<&PresentedRunRow> {
    row.presented_run
        .as_ref()
        .filter(|run| is_active_status(&run.status))
}

fn is_active_status(status: &str) -> bool {
    matches!(
        status,
        STATUS_QUEUED | STATUS_PREPARING | STATUS_STARTING | STATUS_RUNNING
    )
}

fn order_time(row: &ThreadRow) -> Option<Timestamp> {
    row.created_at.max(row.revived_at)
}

fn latest_activity_time(row: &ThreadRow) -> Option<Timestamp> {
    let run = row.presented_run.as_ref();
    [
        row.last_person_message_at,
        run.and_then(|run| run.requested_at),
        run.and_then(|run| run.started_at),
        run.and_then(|run| run.completed_at),
    ]
    .into_iter()
    .flatten()
    .max()
    .or(row.updated_at)
}

fn screen_reader_name(
    title: &str,
    label: Option<&str>,
    time_text: Option<&str>,
    mark: ThreadRowMark,
) -> String {
    let mut parts = vec![title.to_string()];
    if let Some(label) = label {
        parts.push(label.to_string());
    }
    if let Some(time_text) = time_text {
        parts.push(time_text.to_string());
    }
    if mark.pending_request {
        parts.push(texts::THREAD_ROW_PENDING_REQUEST.to_string());
    }
    if mark.open {
        parts.push(texts::THREAD_ROW_OPEN_MARK.to_string());
    }
    parts.join(", ")
}

fn next_minute_tick(now_ms: i64, at_ms: i64) -> i64 {
    let delay = if at_ms > now_ms {
        (at_ms - now_ms).saturating_add(MILLIS_PER_MINUTE)
    } else {
        let elapsed = now_ms - at_ms;
        let remainder = elapsed % MILLIS_PER_MINUTE;
        if remainder == 0 {
            MILLIS_PER_MINUTE
        } else {
            MILLIS_PER_MINUTE - remainder
        }
    };
    now_ms.saturating_add(delay)
}

#[cfg(test)]
#[path = "thread_list_model_tests.rs"]
mod tests;
