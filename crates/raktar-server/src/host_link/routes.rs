use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard};

use raktar_host::{HostEvent, ProcessId};
use tokio::sync::mpsc;

pub(super) const PENDING_EVENT_LIMIT: usize = 256;
const RETIRED_ROUTE_LIMIT: usize = 256;
pub(super) const EVENT_HOST_EVENT_DROPPED: &str = "provider_worker_host_event_dropped";
pub(super) const DROP_PENDING_LIMIT: &str = "pending-event-limit";
const DROP_ROUTE_CLOSED: &str = "route-closed";
const DROP_ROUTE_RETIRED: &str = "route-retired";

#[derive(Default)]
pub(super) struct RoutesInner {
    pub(super) active: HashMap<ProcessId, mpsc::UnboundedSender<HostEvent>>,
    pub(super) pending: HashMap<ProcessId, Vec<HostEvent>>,
    pub(super) retired: HashSet<ProcessId>,
    pub(super) retired_order: VecDeque<ProcessId>,
}

pub(super) type Routes = Arc<Mutex<RoutesInner>>;

pub(super) fn route_event(routes: &Routes, event: HostEvent) {
    let process_id = event_process_id(&event);
    let mut inner = lock_routes(routes);
    if let Some(sender) = inner.active.get(&process_id).cloned() {
        drop(inner);
        if sender.send(event).is_err() {
            log_dropped_event(DROP_ROUTE_CLOSED);
        }
        return;
    }
    if inner.retired.contains(&process_id)
        || inner
            .retired_order
            .back()
            .is_some_and(|newest| process_id.0 <= newest.0)
    {
        drop(inner);
        log_dropped_event(DROP_ROUTE_RETIRED);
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

pub(super) fn log_dropped_event(reason: &'static str) {
    tracing::warn!(
        component = crate::logging::COMPONENT,
        event = EVENT_HOST_EVENT_DROPPED,
        reason = reason,
        message = "a host event was dropped"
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
    unretire(inner, process_id);
    let buffered = inner.pending.remove(&process_id).unwrap_or_default();
    for event in buffered {
        if sender.send(event).is_err() {
            break;
        }
    }
    inner.active.insert(process_id, sender);
}

pub(super) fn remove_route(routes: &Routes, process_id: ProcessId) {
    let mut inner = lock_routes(routes);
    inner.active.remove(&process_id);
    inner.pending.remove(&process_id);
    mark_retired(&mut inner, process_id);
}

fn unretire(inner: &mut RoutesInner, process_id: ProcessId) {
    if inner.retired.remove(&process_id) {
        inner.retired_order.retain(|id| *id != process_id);
    }
}

fn mark_retired(inner: &mut RoutesInner, process_id: ProcessId) {
    if !inner.retired.insert(process_id) {
        return;
    }
    inner.retired_order.push_back(process_id);
    while inner.retired.len() > RETIRED_ROUTE_LIMIT {
        let Some(oldest) = inner.retired_order.pop_front() else {
            break;
        };
        inner.retired.remove(&oldest);
    }
}
