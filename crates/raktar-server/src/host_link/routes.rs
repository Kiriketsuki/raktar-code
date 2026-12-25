use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard};

use raktar_host::{HostEvent, OutputStream, ProcessId};
use tokio::sync::mpsc;

pub(super) const PENDING_EVENT_LIMIT: usize = 256;
pub(super) const CLOSED_ROUTE_LIMIT: usize = 256;
pub(super) const EVENT_HOST_EVENT_DROPPED: &str = "provider_worker_host_event_dropped";
pub(super) const DROP_PENDING_LIMIT: &str = "pending-event-limit";
pub(super) const DROP_NO_ROUTE: &str = "no-route";
pub(super) const DROP_ROUTE_CLOSED: &str = "route-closed";
pub(super) const DROP_NORMAL_END: &str = "normal-end";

#[derive(Default)]
pub(super) struct RoutesInner {
    pub(super) active: HashMap<ProcessId, mpsc::UnboundedSender<HostEvent>>,
    pub(super) pending: HashMap<ProcessId, Vec<HostEvent>>,
    pub(super) closed: HashSet<ProcessId>,
    pub(super) closed_order: VecDeque<ProcessId>,
    pub(super) starts_in_flight: usize,
    pub(super) shutting_down: bool,
}

impl RoutesInner {
    fn record_closed(&mut self, process_id: ProcessId) {
        if !self.closed.insert(process_id) {
            return;
        }
        self.closed_order.push_back(process_id);
        if self.closed_order.len() > CLOSED_ROUTE_LIMIT
            && let Some(oldest) = self.closed_order.pop_front()
        {
            self.closed.remove(&oldest);
        }
    }

    fn is_expected_drop(&self, process_id: ProcessId) -> bool {
        self.shutting_down || self.closed.contains(&process_id)
    }
}

pub(super) type Routes = Arc<Mutex<RoutesInner>>;

pub(super) fn route_event(routes: &Routes, event: HostEvent) {
    // Drop agent stderr before routing so pipe draining never queues or warns.
    if matches!(
        event,
        HostEvent::Output {
            stream: OutputStream::StandardError,
            ..
        }
    ) {
        return;
    }
    let process_id = event_process_id(&event);
    let mut inner = lock_routes(routes);
    if let Some(sender) = inner.active.get(&process_id) {
        let send_failed = sender.send(event).is_err();
        let expected = inner.is_expected_drop(process_id);
        drop(inner);
        if send_failed {
            log_send_failure(expected);
        }
        return;
    }
    if inner.is_expected_drop(process_id) {
        if inner.starts_in_flight == 0 {
            inner.pending.clear();
        }
        drop(inner);
        log_expected_dropped_event(DROP_NORMAL_END);
        return;
    }
    if inner.starts_in_flight == 0 {
        inner.pending.clear();
        drop(inner);
        log_dropped_event(DROP_NO_ROUTE);
        return;
    }
    let at_limit = inner
        .pending
        .get(&process_id)
        .is_some_and(|buffered| buffered.len() >= PENDING_EVENT_LIMIT);
    if at_limit {
        drop(inner);
        log_dropped_event(DROP_PENDING_LIMIT);
        return;
    }
    inner.pending.entry(process_id).or_default().push(event);
}

fn log_send_failure(expected: bool) {
    if expected {
        log_expected_dropped_event(DROP_NORMAL_END);
    } else {
        log_dropped_event(DROP_ROUTE_CLOSED);
    }
}

pub(super) fn log_dropped_event(reason: &'static str) {
    tracing::warn!(
        component = crate::logging::COMPONENT,
        event = EVENT_HOST_EVENT_DROPPED,
        reason = reason,
        message = "a host event was dropped"
    );
}

fn log_expected_dropped_event(reason: &'static str) {
    tracing::debug!(
        component = crate::logging::COMPONENT,
        event = EVENT_HOST_EVENT_DROPPED,
        reason = reason,
        message = "a host event arrived after normal end"
    );
}

fn event_process_id(event: &HostEvent) -> ProcessId {
    match event {
        HostEvent::Output { process_id, .. } | HostEvent::Exited { process_id, .. } => *process_id,
    }
}

pub(super) fn lock_routes(routes: &Routes) -> MutexGuard<'_, RoutesInner> {
    match routes.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

pub(super) fn register_route(
    inner: &mut RoutesInner,
    process_id: ProcessId,
    sender: mpsc::UnboundedSender<HostEvent>,
) {
    inner.closed.remove(&process_id);
    let buffered = inner.pending.remove(&process_id).unwrap_or_default();
    for event in buffered {
        if sender.send(event).is_err() {
            break;
        }
    }
    inner.active.insert(process_id, sender);
}

pub(super) fn close_route(routes: &Routes, process_id: ProcessId) {
    let mut inner = lock_routes(routes);
    inner.active.remove(&process_id);
    inner.pending.remove(&process_id);
    inner.record_closed(process_id);
}

pub(super) fn begin_shutdown(routes: &Routes) {
    let mut inner = lock_routes(routes);
    inner.shutting_down = true;
}

#[cfg(test)]
pub(super) fn remove_route(routes: &Routes, process_id: ProcessId) {
    let mut inner = lock_routes(routes);
    inner.active.remove(&process_id);
    inner.pending.remove(&process_id);
}

pub(super) struct StartGuard {
    routes: Routes,
    armed: bool,
}

impl StartGuard {
    pub(super) fn begin(routes: &Routes) -> Self {
        let mut inner = lock_routes(routes);
        inner.starts_in_flight = inner.starts_in_flight.saturating_add(1);
        Self {
            routes: Arc::clone(routes),
            armed: true,
        }
    }

    pub(super) fn register(
        mut self,
        process_id: ProcessId,
        sender: mpsc::UnboundedSender<HostEvent>,
    ) {
        let mut inner = lock_routes(&self.routes);
        register_route(&mut inner, process_id, sender);
        finish_start(&mut inner);
        self.armed = false;
    }
}

impl Drop for StartGuard {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let mut inner = lock_routes(&self.routes);
        finish_start(&mut inner);
    }
}

fn finish_start(inner: &mut RoutesInner) {
    inner.starts_in_flight = inner.starts_in_flight.saturating_sub(1);
    if inner.starts_in_flight == 0 {
        inner.pending.clear();
    }
}
