//! Pure visit state machine of spec 13 B35, B39, B53 and A19.

use std::collections::BTreeMap;
use std::time::Duration;

use jiff::Timestamp;

use crate::catalog_data::ThreadRow;

pub const VISIT_MIN_INTERVAL: Duration = Duration::from_secs(60);
pub const VISIT_RETRY_DELAY: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisitRunMarker {
    pub run_id: String,
    pub status: String,
    pub finish_time: Option<Timestamp>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadVisitMarker {
    pub change_time: Option<Timestamp>,
    pub run: Option<VisitRunMarker>,
}

impl ThreadVisitMarker {
    pub fn from_row(row: &ThreadRow) -> Self {
        Self {
            change_time: visit_change_time(row),
            run: row.presented_run.as_ref().map(|run| VisitRunMarker {
                run_id: run.run_id.clone(),
                status: run.status.clone(),
                finish_time: run.completed_at,
            }),
        }
    }

    pub fn run_ended(previous: Option<&Self>, next: &Self) -> bool {
        let Some(run) = next.run.as_ref() else {
            return false;
        };
        if !is_terminal_status(&run.status) {
            return false;
        }
        match previous.and_then(|value| value.run.as_ref()) {
            Some(previous_run) => {
                previous_run.run_id != run.run_id || !is_terminal_status(&previous_run.status)
            }
            None => true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadVisits {
    open: bool,
    focused: bool,
    reported_change: Option<Timestamp>,
    last_sent_at: Option<Duration>,
    pending: Option<Timestamp>,
}

impl Default for ThreadVisits {
    fn default() -> Self {
        Self::new()
    }
}

impl ThreadVisits {
    pub fn new() -> Self {
        Self {
            open: false,
            focused: false,
            reported_change: None,
            last_sent_at: None,
            pending: None,
        }
    }

    pub fn opened(
        mut self,
        at: Duration,
        change_time: Option<Timestamp>,
        last_visit: Option<Timestamp>,
        focused: bool,
    ) -> (Self, Option<Timestamp>) {
        self.open = true;
        self.focused = focused;
        self.reported_change = None;
        self.last_sent_at = None;
        self.pending = None;
        let Some(change_time) = change_time else {
            return (self, None);
        };
        if is_covered(last_visit, change_time) {
            self.reported_change = Some(change_time);
            self.pending = None;
            return (self, None);
        }
        if focused {
            (self.emit(at, change_time), Some(change_time))
        } else {
            self.pending = Some(change_time);
            (self, None)
        }
    }

    pub fn focus_gained(
        mut self,
        at: Duration,
        last_visit: Option<Timestamp>,
    ) -> (Self, Option<Timestamp>) {
        self.focused = true;
        if !self.open {
            return (self, None);
        }
        let Some(change_time) = self.pending.take() else {
            return (self, None);
        };
        if self.is_reported(change_time) || is_covered(last_visit, change_time) {
            self.reported_change = Some(change_time);
            return (self, None);
        }
        (self.emit(at, change_time), Some(change_time))
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn has_unreported_pending(&self) -> bool {
        if !self.open || !self.focused {
            return false;
        }
        let Some(pending) = self.pending else {
            return false;
        };
        !self.is_reported(pending)
    }

    pub fn defer_unsent(mut self, prior: &Self, change_time: Timestamp) -> Self {
        self.reported_change = prior.reported_change;
        self.last_sent_at = prior.last_sent_at;
        self.pending = match self.pending {
            Some(current) if current >= change_time => Some(current),
            _ => Some(change_time),
        };
        self
    }

    pub fn pending_deadline(&self) -> Option<Duration> {
        if !self.open || !self.focused {
            return None;
        }
        let pending = self.pending?;
        if self.is_reported(pending) {
            return None;
        }
        self.last_sent_at?.checked_add(VISIT_MIN_INTERVAL)
    }

    pub fn tick(
        mut self,
        at: Duration,
        last_visit: Option<Timestamp>,
    ) -> (Self, Option<Timestamp>) {
        if !self.open || !self.focused {
            return (self, None);
        }
        let Some(change_time) = self.pending else {
            return (self, None);
        };
        if self.is_reported(change_time) {
            self.pending = None;
            return (self, None);
        }
        if is_covered(last_visit, change_time) {
            self.reported_change = Some(change_time);
            self.pending = None;
            return (self, None);
        }
        if self.is_due(at) {
            (self.emit(at, change_time), Some(change_time))
        } else {
            (self, None)
        }
    }

    pub fn focus_lost(mut self) -> Self {
        self.focused = false;
        self
    }

    pub fn clear_reported_change(mut self) -> Self {
        self.reported_change = None;
        self.last_sent_at = None;
        self
    }

    pub fn record_changed(
        mut self,
        at: Duration,
        change_time: Option<Timestamp>,
        last_visit: Option<Timestamp>,
    ) -> (Self, Option<Timestamp>) {
        let Some(change_time) = change_time else {
            return (self, None);
        };
        if self.is_reported(change_time) {
            return (self, None);
        }
        if is_covered(last_visit, change_time) {
            self.reported_change = Some(change_time);
            self.pending = None;
            return (self, None);
        }
        if !self.open {
            return (self, None);
        }
        if !self.focused {
            self.pending = Some(change_time);
            return (self, None);
        }
        if self.is_due(at) {
            (self.emit(at, change_time), Some(change_time))
        } else {
            self.pending = Some(change_time);
            (self, None)
        }
    }

    pub fn run_ended(
        mut self,
        at: Duration,
        change_time: Option<Timestamp>,
        finish_time: Option<Timestamp>,
        last_visit: Option<Timestamp>,
    ) -> (Self, Option<Timestamp>) {
        let Some(change_time) = change_time else {
            return (self, None);
        };
        if self.is_reported(change_time) || is_covered(last_visit, change_time) {
            self.reported_change = Some(change_time);
            self.pending = None;
            return (self, None);
        }
        let unseen =
            finish_time.is_some_and(|finish| last_visit.is_none_or(|visit| finish > visit));
        if !unseen {
            return self.record_changed(at, Some(change_time), last_visit);
        }
        if !self.open {
            return (self, None);
        }
        if !self.focused {
            self.pending = Some(change_time);
            return (self, None);
        }
        (self.emit(at, change_time), Some(change_time))
    }

    fn emit(mut self, at: Duration, change_time: Timestamp) -> Self {
        self.reported_change = Some(change_time);
        self.last_sent_at = Some(at);
        self.pending = None;
        self
    }

    fn is_reported(&self, change_time: Timestamp) -> bool {
        self.reported_change
            .is_some_and(|reported| change_time <= reported)
    }

    fn is_due(&self, at: Duration) -> bool {
        match self.last_sent_at {
            Some(sent) => at.saturating_sub(sent) >= VISIT_MIN_INTERVAL,
            None => true,
        }
    }
}

fn is_terminal_status(status: &str) -> bool {
    matches!(status, "completed" | "failed" | "interrupted" | "cancelled")
}

fn is_covered(last_visit: Option<Timestamp>, change_time: Timestamp) -> bool {
    last_visit.is_some_and(|visit| change_time <= visit)
}

pub fn visit_change_time(row: &ThreadRow) -> Option<Timestamp> {
    let run = row.presented_run.as_ref();
    [
        row.updated_at,
        row.revived_at,
        row.last_person_message_at,
        run.and_then(|run| run.requested_at),
        run.and_then(|run| run.started_at),
        run.and_then(|run| run.completed_at),
    ]
    .into_iter()
    .flatten()
    .max()
}

pub fn visit_millis_ceil(time: Timestamp) -> i64 {
    let millis = time.as_millisecond();
    if time.subsec_nanosecond().rem_euclid(1_000_000) == 0 {
        millis
    } else {
        millis.saturating_add(1)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingVisit {
    pub thread_id: String,
    pub visit_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisitFailure {
    pub thread_id: String,
    pub error: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VisitDelivery {
    Send(PendingVisit),
    QueuedOffline,
    Blocked,
    RetryAt(Duration),
    Duplicate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VisitRetryState {
    Ready,
    BlockedOnConnection,
    RetryAt(Duration),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VisitOutbox {
    last_delivered: BTreeMap<String, i64>,
    pending: BTreeMap<String, PendingVisit>,
    in_flight: BTreeMap<String, InFlightVisit>,
    blocks: BTreeMap<String, ThreadRetryBlock>,
    latest_call: BTreeMap<String, u64>,
    next_call: u64,
    connection_epoch: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct InFlightVisit {
    thread_id: String,
    visit_ms: i64,
    sequence: u64,
    sent_at: Duration,
    connection_epoch: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ThreadRetryBlock {
    refused_visit_ms: i64,
    retry_at: Duration,
    blocked_on_connection: bool,
}

impl VisitOutbox {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn has_blocks(&self) -> bool {
        !self.blocks.is_empty()
    }

    pub fn retry_state(&self, thread_id: &str) -> VisitRetryState {
        match self.blocks.get(thread_id) {
            None => VisitRetryState::Ready,
            Some(block) if block.blocked_on_connection => VisitRetryState::BlockedOnConnection,
            Some(block) => VisitRetryState::RetryAt(block.retry_at),
        }
    }

    pub fn deliver(
        &mut self,
        connected: bool,
        thread_id: &str,
        visit_ms: i64,
        at: Duration,
    ) -> VisitDelivery {
        if let Some(block) = self.blocks.get(thread_id).copied() {
            if block.blocked_on_connection {
                return VisitDelivery::Blocked;
            }
            if at < block.retry_at {
                return VisitDelivery::RetryAt(block.retry_at);
            }
            self.blocks.remove(thread_id);
        }
        if self
            .last_delivered
            .get(thread_id)
            .is_some_and(|last| visit_ms <= *last)
        {
            return VisitDelivery::Duplicate;
        }
        self.last_delivered.insert(thread_id.to_string(), visit_ms);
        let visit = PendingVisit {
            thread_id: thread_id.to_string(),
            visit_ms,
        };
        if connected {
            self.pending.remove(thread_id);
            VisitDelivery::Send(visit)
        } else {
            self.pending.insert(thread_id.to_string(), visit);
            VisitDelivery::QueuedOffline
        }
    }

    pub fn take_pending(&mut self, connected: bool, at: Duration) -> Vec<PendingVisit> {
        if !connected {
            return Vec::new();
        }
        let mut ready = Vec::new();
        let mut kept = BTreeMap::new();
        for (thread_id, visit) in std::mem::take(&mut self.pending) {
            if let Some(block) = self.blocks.get(&thread_id).copied() {
                if block.blocked_on_connection || at < block.retry_at {
                    kept.insert(thread_id, visit);
                    continue;
                }
                self.blocks.remove(&thread_id);
            }
            self.last_delivered
                .insert(visit.thread_id.clone(), visit.visit_ms);
            ready.push(visit);
        }
        self.pending = kept;
        ready
    }

    pub fn on_new_connection(&mut self) {
        self.connection_epoch = self.connection_epoch.wrapping_add(1);
        self.last_delivered.clear();
        for block in self.blocks.values_mut() {
            block.blocked_on_connection = false;
        }
        for call in self.in_flight.values() {
            if call.connection_epoch == self.connection_epoch {
                continue;
            }
            if self.latest_call.get(&call.thread_id) != Some(&call.sequence) {
                continue;
            }
            let retry_at = call.sent_at.saturating_add(VISIT_RETRY_DELAY);
            self.blocks
                .entry(call.thread_id.clone())
                .and_modify(|block| {
                    block.retry_at = block.retry_at.max(retry_at);
                    block.refused_visit_ms = block.refused_visit_ms.max(call.visit_ms);
                    block.blocked_on_connection = false;
                })
                .or_insert(ThreadRetryBlock {
                    refused_visit_ms: call.visit_ms,
                    retry_at,
                    blocked_on_connection: false,
                });
        }
    }

    pub fn reopen_thread(&mut self, thread_id: &str) {
        self.last_delivered.remove(thread_id);
        self.pending.remove(thread_id);
        self.blocks.remove(thread_id);
        self.latest_call.remove(thread_id);
    }

    pub fn observe_server_visit(&mut self, thread_id: &str, server_visit: Timestamp) -> bool {
        let Some(block) = self.blocks.get(thread_id).copied() else {
            return false;
        };
        let covered = Timestamp::from_millisecond(block.refused_visit_ms)
            .is_ok_and(|refused| server_visit >= refused);
        if covered {
            self.blocks.remove(thread_id);
            true
        } else {
            false
        }
    }

    pub fn started(&mut self, command_id: String, visit: PendingVisit, at: Duration) {
        self.next_call = self.next_call.wrapping_add(1);
        let sequence = self.next_call;
        self.blocks.remove(&visit.thread_id);
        self.latest_call.insert(visit.thread_id.clone(), sequence);
        self.in_flight.insert(
            command_id,
            InFlightVisit {
                thread_id: visit.thread_id,
                visit_ms: visit.visit_ms,
                sequence,
                sent_at: at,
                connection_epoch: self.connection_epoch,
            },
        );
    }

    pub fn finished(
        &mut self,
        command_id: &str,
        error: Option<&'static str>,
    ) -> Option<VisitFailure> {
        let call = self.in_flight.remove(command_id)?;
        let latest = self.latest_call.get(&call.thread_id) == Some(&call.sequence);
        let Some(error) = error else {
            if latest {
                self.blocks.remove(&call.thread_id);
            }
            self.last_delivered
                .entry(call.thread_id)
                .and_modify(|last| *last = (*last).max(call.visit_ms))
                .or_insert(call.visit_ms);
            return None;
        };
        if latest {
            let retry_at = call.sent_at.saturating_add(VISIT_RETRY_DELAY);
            let same_connection = call.connection_epoch == self.connection_epoch;
            self.blocks.insert(
                call.thread_id.clone(),
                ThreadRetryBlock {
                    refused_visit_ms: call.visit_ms,
                    retry_at,
                    blocked_on_connection: same_connection,
                },
            );
            self.pending.remove(&call.thread_id);
        }
        Some(VisitFailure {
            thread_id: call.thread_id,
            error,
        })
    }
}

pub fn next_visit_deadline(
    machine: &ThreadVisits,
    outbox: &VisitOutbox,
    thread_id: Option<&str>,
    connected: bool,
) -> Option<Duration> {
    if !connected {
        return None;
    }
    let thread_id = thread_id?;
    if !machine.has_unreported_pending() {
        return None;
    }
    let min_interval_due = machine.pending_deadline();
    match outbox.retry_state(thread_id) {
        VisitRetryState::BlockedOnConnection => None,
        VisitRetryState::Ready => min_interval_due,
        VisitRetryState::RetryAt(retry_at) => Some(match min_interval_due {
            Some(due) => due.max(retry_at),
            None => retry_at,
        }),
    }
}

pub fn visit_time_text(visit_ms: i64) -> Option<String> {
    Timestamp::from_millisecond(visit_ms)
        .ok()
        .map(|time| time.to_string())
}

#[cfg(test)]
#[path = "thread_visits_tests.rs"]
mod tests;
