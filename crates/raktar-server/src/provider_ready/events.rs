//! Wait for ready task events and dispatch them.

use tokio::sync::{broadcast, oneshot};

use super::requests::{ReadyTrigger, TriggerInbox};
use super::{
    ReadyState, handle_live_event, handle_periodic_tick, handle_retry_tick, sleep_until_optional,
};
use crate::command_task::{CommandHandle, LiveEvent};
use crate::host_link::HostLink;
use crate::store_task::StoreHandle;

pub(super) enum ReadyTaskEvent {
    Shutdown,
    Trigger(Option<ReadyTrigger>),
    Live(Box<Result<LiveEvent, broadcast::error::RecvError>>),
    Periodic,
    Retry,
}

pub(super) async fn wait_for_event(
    state: &ReadyState,
    inbox: &mut TriggerInbox,
    live: &mut broadcast::Receiver<LiveEvent>,
    live_open: bool,
    periodic: &mut tokio::time::Interval,
    shutdown: &mut oneshot::Receiver<()>,
) -> ReadyTaskEvent {
    let retry_deadline = state.next_periodic_tick();
    let next = inbox.next_trigger();
    tokio::pin!(next);
    tokio::select! {
        biased;
        _ = &mut *shutdown => ReadyTaskEvent::Shutdown,
        trigger = &mut next => ReadyTaskEvent::Trigger(trigger),
        event = live.recv(), if live_open => ReadyTaskEvent::Live(Box::new(event)),
        _ = periodic.tick() => ReadyTaskEvent::Periodic,
        _ = sleep_until_optional(retry_deadline), if retry_deadline.is_some() => {
            ReadyTaskEvent::Retry
        }
    }
}

pub(super) async fn handle_ready_event(
    event: ReadyTaskEvent,
    state: &mut ReadyState,
    live_open: &mut bool,
    commands: &CommandHandle,
    store: &StoreHandle,
    links: &HostLink,
    inbox: &mut TriggerInbox,
) -> bool {
    match event {
        ReadyTaskEvent::Shutdown | ReadyTaskEvent::Trigger(None) => false,
        ReadyTaskEvent::Trigger(Some(trigger)) => {
            inbox
                .run_request_check(state, commands, store, links, trigger)
                .await;
            true
        }
        ReadyTaskEvent::Live(event) => {
            handle_live_event(*event, live_open, state, commands, store, links, inbox).await;
            true
        }
        ReadyTaskEvent::Periodic => {
            handle_periodic_tick(state, commands, store, links, inbox).await;
            true
        }
        ReadyTaskEvent::Retry => {
            handle_retry_tick(state, commands, store, links, inbox).await;
            true
        }
    }
}
