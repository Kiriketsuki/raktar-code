//! Main window wiring of thread visits, retry waits and the visit timer.

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{App, Context, Task, Window};
use jiff::Timestamp;
use raktar_client::{ClientError, ConnectionState, VisitThreadInput, VisitThreadReply};

use crate::app_lifecycle::{
    has_shell, record_thread_visit, start_thread_visit, with_sidebar_visits,
};
use crate::catalog_data::{ServerVisitTime, ThreadRow};
use crate::client_ids::{new_command_id, random_id_source};
use crate::main_window::MainWindow;
use crate::thread_list_model::effective_last_visit;
use crate::thread_visits::{
    PendingVisit, ThreadVisitMarker, ThreadVisits, VisitDelivery, VisitOutbox, next_visit_deadline,
    visit_millis_ceil, visit_time_text,
};

const VISIT_FAILED_LOG_EVENT: &str = "thread_visit_failed";
const VISIT_ERROR_START: &str = "start";
const VISIT_ERROR_TIME: &str = "visit-time";
const MIN_TIMER_DELAY: Duration = Duration::from_millis(1);

pub trait VisitCall: Send + Sync + 'static {
    fn start_visit(&self, command_id: String, input: VisitThreadInput);
}

pub(crate) struct VisitHost {
    thread_id: Option<String>,
    machine: ThreadVisits,
    seen: Option<ThreadVisitMarker>,
    outbox: VisitOutbox,
    focused: bool,
    connection: ConnectionState,
    clock_start: Instant,
    timer: Option<Task<()>>,
    timer_due: Option<Duration>,
    timer_generation: u64,
    visit_call: Option<Arc<dyn VisitCall>>,
}

impl VisitHost {
    pub(crate) fn new(cx: &mut Context<MainWindow>) -> Self {
        Self {
            thread_id: None,
            machine: ThreadVisits::new(),
            seen: None,
            outbox: VisitOutbox::new(),
            focused: false,
            connection: ConnectionState::Connecting,
            clock_start: cx.background_executor().now(),
            timer: None,
            timer_due: None,
            timer_generation: 0,
            visit_call: None,
        }
    }
}

impl MainWindow {
    pub fn set_visit_call(&mut self, call: Arc<dyn VisitCall>) {
        self.visits.visit_call = Some(call);
    }

    pub fn visit_timer_running(&self) -> bool {
        self.visits.timer.is_some()
    }

    fn visit_now(&self, cx: &Context<Self>) -> Duration {
        cx.background_executor()
            .now()
            .saturating_duration_since(self.visits.clock_start)
    }

    pub(crate) fn reset_visits_for_environment_change(&mut self) {
        self.visits.thread_id = None;
        self.visits.machine = ThreadVisits::new();
        self.visits.seen = None;
        self.visits.outbox = VisitOutbox::new();
        self.visits.timer = None;
        self.visits.timer_due = None;
        self.visits.timer_generation = self.visits.timer_generation.wrapping_add(1);
    }

    pub(crate) fn sync_thread_visit_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let focused = window.is_window_active();
        self.apply_visit_focus(focused, cx);
        cx.notify();
    }

    pub(crate) fn sync_thread_visit(&mut self, focused: Option<bool>, cx: &mut Context<Self>) {
        let unblocked_open = self.observe_server_visit_times();
        if let Some(focused) = focused {
            self.apply_visit_focus(focused, cx);
        }
        let next_thread = self.view.route().thread_id().map(str::to_string);
        if next_thread != self.visits.thread_id {
            self.open_visit_thread(next_thread, cx);
            return;
        }
        if unblocked_open {
            self.visits.seen = None;
        }
        self.observe_visit_row(cx);
    }

    fn observe_server_visit_times(&mut self) -> bool {
        if !self.visits.outbox.has_blocks() {
            return false;
        }
        let open_id = self.visits.thread_id.as_deref();
        let mut unblocked_open = false;
        for row in self.view.catalog().threads.iter() {
            if let ServerVisitTime::Value(Some(server_visit)) = row.last_visited_at
                && self
                    .visits
                    .outbox
                    .observe_server_visit(&row.thread_id, server_visit)
                && open_id == Some(row.thread_id.as_str())
            {
                unblocked_open = true;
            }
        }
        unblocked_open
    }

    fn apply_visit_focus(&mut self, focused: bool, cx: &mut Context<Self>) {
        if self.visits.focused == focused {
            return;
        }
        self.visits.focused = focused;
        let Some(thread_id) = self.visits.thread_id.clone() else {
            return;
        };
        if !focused {
            self.visits.machine = self.visits.machine.clone().focus_lost();
            self.reschedule_visit_timer(cx);
            return;
        }
        let last_visit = self.open_row_last_visit(cx);
        let at = self.visit_now(cx);
        let prior = self.visits.machine.clone();
        let (next, visit) = prior.clone().focus_gained(at, last_visit);
        self.commit_visit_step(&thread_id, &prior, next, visit, at, cx);
    }

    fn open_visit_thread(&mut self, next_thread: Option<String>, cx: &mut Context<Self>) {
        self.visits.thread_id = next_thread;
        self.visits.seen = None;
        self.visits.machine = ThreadVisits::new();
        let Some(thread_id) = self.visits.thread_id.clone() else {
            self.reschedule_visit_timer(cx);
            return;
        };
        let Some(row) = self.view.catalog().thread(&thread_id).cloned() else {
            self.reschedule_visit_timer(cx);
            return;
        };
        self.visits.outbox.reopen_thread(&thread_id);
        self.open_visit_row(&thread_id, &row, cx);
    }

    fn open_visit_row(&mut self, thread_id: &str, row: &ThreadRow, cx: &mut Context<Self>) {
        let last_visit = visit_last_visit(cx, row);
        let at = self.visit_now(cx);
        let focused = self.visits.focused;
        let marker = ThreadVisitMarker::from_row(row);
        let prior = ThreadVisits::new();
        let (next, visit) = prior
            .clone()
            .opened(at, marker.change_time, last_visit, focused);
        self.visits.seen = Some(marker);
        self.commit_visit_step(thread_id, &prior, next, visit, at, cx);
    }

    fn observe_visit_row(&mut self, cx: &mut Context<Self>) {
        let Some(thread_id) = self.visits.thread_id.clone() else {
            return;
        };
        let Some(row) = self.view.catalog().thread(&thread_id).cloned() else {
            return;
        };
        if !self.visits.machine.is_open() {
            self.visits.outbox.reopen_thread(&thread_id);
            self.open_visit_row(&thread_id, &row, cx);
            return;
        }
        let marker = ThreadVisitMarker::from_row(&row);
        if self.visits.seen.as_ref() == Some(&marker) {
            self.reschedule_visit_timer(cx);
            return;
        }
        let previous = self.visits.seen.replace(marker.clone());
        let last_visit = visit_last_visit(cx, &row);
        let at = self.visit_now(cx);
        let finish_time = marker.run.as_ref().and_then(|run| run.finish_time);
        let prior = self.visits.machine.clone();
        let (next, visit) = if ThreadVisitMarker::run_ended(previous.as_ref(), &marker) {
            prior
                .clone()
                .run_ended(at, marker.change_time, finish_time, last_visit)
        } else {
            prior
                .clone()
                .record_changed(at, marker.change_time, last_visit)
        };
        self.commit_visit_step(&thread_id, &prior, next, visit, at, cx);
    }

    fn open_row_last_visit(&self, cx: &App) -> Option<Timestamp> {
        let thread_id = self.visits.thread_id.as_deref()?;
        let row = self.view.catalog().thread(thread_id)?;
        visit_last_visit(cx, row)
    }

    fn commit_visit_step(
        &mut self,
        thread_id: &str,
        prior: &ThreadVisits,
        next: ThreadVisits,
        visit: Option<Timestamp>,
        at: Duration,
        cx: &mut Context<Self>,
    ) {
        let Some(visit) = visit else {
            self.visits.machine = next;
            self.reschedule_visit_timer(cx);
            return;
        };
        let visit_ms = visit_millis_ceil(visit);
        let connected = self.state.connection.state == ConnectionState::Connected;
        match self
            .visits
            .outbox
            .deliver(connected, thread_id, visit_ms, at)
        {
            VisitDelivery::Send(pending) => {
                record_thread_visit(cx, thread_id, visit_ms);
                self.visits.machine = next;
                self.start_visit_call(pending, at, cx);
            }
            VisitDelivery::QueuedOffline | VisitDelivery::Duplicate => {
                record_thread_visit(cx, thread_id, visit_ms);
                self.visits.machine = next;
            }
            VisitDelivery::Blocked | VisitDelivery::RetryAt(_) => {
                self.visits.machine = next.defer_unsent(prior, visit);
            }
        }
        self.thread_list.bump_visits_revision();
        self.reschedule_visit_timer(cx);
        cx.notify();
    }

    pub(crate) fn sync_pending_thread_visits(&mut self, cx: &mut Context<Self>) {
        let connection = self.state.connection.state;
        let connected = connection == ConnectionState::Connected;
        let new_connection = connected && self.visits.connection != ConnectionState::Connected;
        self.visits.connection = connection;
        if new_connection {
            self.visits.outbox.on_new_connection();
            self.visits.machine = self.visits.machine.clone().clear_reported_change();
            self.visits.seen = None;
            self.observe_visit_row(cx);
        }
        let at = self.visit_now(cx);
        let pending = self.visits.outbox.take_pending(connected, at);
        for visit in pending {
            self.start_visit_call(visit, at, cx);
        }
        self.reschedule_visit_timer(cx);
    }

    pub(crate) fn apply_visit_thread_result(
        &mut self,
        command_id: &str,
        result: Result<VisitThreadReply, ClientError>,
        cx: &mut Context<Self>,
    ) {
        let error = result.as_ref().err().map(ClientError::tag);
        if let Some(failure) = self.visits.outbox.finished(command_id, error) {
            log_visit_failure(&failure.thread_id, failure.error);
            if self.observe_server_visit_times() {
                self.visits.seen = None;
                self.observe_visit_row(cx);
                return;
            }
        }
        self.reschedule_visit_timer(cx);
    }

    fn start_visit_call(&mut self, visit: PendingVisit, at: Duration, cx: &mut Context<Self>) {
        let Some(visit_time) = visit_time_text(visit.visit_ms) else {
            log_visit_failure(&visit.thread_id, VISIT_ERROR_TIME);
            return;
        };
        let command_id = match new_command_id(random_id_source) {
            Ok(command_id) => command_id,
            Err(error) => {
                log_visit_failure(&visit.thread_id, error.tag());
                return;
            }
        };
        let input = VisitThreadInput {
            thread_id: visit.thread_id.clone(),
            visit_time,
        };
        let started = if has_shell(cx) {
            start_thread_visit(cx, command_id.clone(), input)
        } else if let Some(call) = self.visits.visit_call.clone() {
            call.start_visit(command_id.clone(), input);
            true
        } else {
            false
        };
        if started {
            self.visits.outbox.started(command_id, visit, at);
        } else {
            log_visit_failure(&visit.thread_id, VISIT_ERROR_START);
        }
    }

    fn reschedule_visit_timer(&mut self, cx: &mut Context<Self>) {
        let connected = self.state.connection.state == ConnectionState::Connected;
        let desired = next_visit_deadline(
            &self.visits.machine,
            &self.visits.outbox,
            self.visits.thread_id.as_deref(),
            connected,
        );
        let Some(due) = desired else {
            self.visits.timer = None;
            self.visits.timer_due = None;
            self.visits.timer_generation = self.visits.timer_generation.wrapping_add(1);
            return;
        };
        if self.visits.timer_due == Some(due) && self.visits.timer.is_some() {
            return;
        }
        self.start_visit_timer(due, cx);
    }

    fn start_visit_timer(&mut self, due: Duration, cx: &mut Context<Self>) {
        self.visits.timer_due = Some(due);
        self.visits.timer_generation = self.visits.timer_generation.wrapping_add(1);
        let generation = self.visits.timer_generation;
        let delay = visit_timer_delay(due, self.visit_now(cx));
        self.visits.timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            if this
                .update(cx, |view, cx| {
                    if view.visits.timer_generation != generation {
                        return;
                    }
                    view.visits.timer = None;
                    view.visits.timer_due = None;
                    view.advance_visit_tick(cx);
                })
                .is_err()
            {
                // The main window closed before the visit timer fired.
            }
        }));
    }

    fn advance_visit_tick(&mut self, cx: &mut Context<Self>) {
        let Some(thread_id) = self.visits.thread_id.clone() else {
            return;
        };
        let Some(row) = self.view.catalog().thread(&thread_id).cloned() else {
            return;
        };
        let last_visit = visit_last_visit(cx, &row);
        let at = self.visit_now(cx);
        let prior = self.visits.machine.clone();
        let (next, visit) = prior.clone().tick(at, last_visit);
        self.commit_visit_step(&thread_id, &prior, next, visit, at, cx);
    }
}

fn visit_last_visit(cx: &App, row: &ThreadRow) -> Option<Timestamp> {
    with_sidebar_visits(cx, |saved| effective_last_visit(row, saved)).flatten()
}

fn log_visit_failure(thread_id: &str, error: &'static str) {
    crate::app_log_writer::log_event(
        VISIT_FAILED_LOG_EVENT,
        &[("thread_id", thread_id), ("error", error)],
    );
}

fn visit_timer_delay(due: Duration, now: Duration) -> Duration {
    let remaining = due.saturating_sub(now);
    if remaining.is_zero() {
        MIN_TIMER_DELAY
    } else {
        remaining
    }
}
