//! Wait for ready task events and dispatch them.

use tokio::sync::{broadcast, oneshot};
use tokio::task::JoinError;

use super::requests::{ReadyTrigger, TriggerInbox};
use super::{
    CheckCompletion, ReadyState, handle_check_finished, handle_live_event, handle_periodic_tick,
    handle_retry_tick, sleep_until_optional, stop_running_check,
};
use crate::command_task::{CommandHandle, LiveEvent};
use crate::host_link::HostLink;
use crate::store_task::StoreHandle;

pub(super) enum ReadyTaskEvent {
    Shutdown,
    Trigger(Option<ReadyTrigger>),
    Live(Box<Result<LiveEvent, broadcast::error::RecvError>>),
    CheckFinished(Result<CheckCompletion, JoinError>),
    Periodic,
    Retry,
}

pub(super) async fn wait_for_event(
    state: &mut ReadyState,
    inbox: &mut TriggerInbox,
    live: &mut broadcast::Receiver<LiveEvent>,
    live_open: bool,
    periodic: &mut tokio::time::Interval,
    shutdown: &mut oneshot::Receiver<()>,
) -> ReadyTaskEvent {
    let retry_deadline = state.next_periodic_tick();
    let allow_deferred = state.running_check.is_none();
    let next = inbox.next_trigger(allow_deferred);
    tokio::pin!(next);
    let check_done = wait_check_completion(state);
    tokio::pin!(check_done);
    tokio::select! {
        biased;
        _ = &mut *shutdown => ReadyTaskEvent::Shutdown,
        trigger = &mut next => ReadyTaskEvent::Trigger(trigger),
        event = live.recv(), if live_open => ReadyTaskEvent::Live(Box::new(event)),
        outcome = &mut check_done => ReadyTaskEvent::CheckFinished(outcome),
        _ = periodic.tick() => ReadyTaskEvent::Periodic,
        _ = sleep_until_optional(retry_deadline), if retry_deadline.is_some() => {
            ReadyTaskEvent::Retry
        }
    }
}

async fn wait_check_completion(state: &mut ReadyState) -> Result<CheckCompletion, JoinError> {
    let Some(running) = state.running_check.as_mut() else {
        return std::future::pending::<Result<CheckCompletion, JoinError>>().await;
    };
    (&mut running.handle).await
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
        ReadyTaskEvent::Shutdown => {
            let _ = stop_running_check(state);
            false
        }
        ReadyTaskEvent::Trigger(None) => false,
        ReadyTaskEvent::Trigger(Some(trigger)) => {
            inbox.handle_trigger(trigger, state, store, links);
            true
        }
        ReadyTaskEvent::Live(event) => {
            handle_live_event(*event, live_open, state, commands, store, links).await;
            true
        }
        ReadyTaskEvent::CheckFinished(outcome) => {
            handle_check_finished(outcome, state, commands).await;
            true
        }
        ReadyTaskEvent::Periodic => {
            handle_periodic_tick(state, store, links).await;
            true
        }
        ReadyTaskEvent::Retry => {
            handle_retry_tick(state, store, links).await;
            true
        }
    }
}
