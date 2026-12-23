use std::collections::HashMap;
use std::time::Duration;

use raktar_core::{ActionQueue, QueuedAction};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;

use crate::command_task::CommandHandle;
use crate::logging::COMPONENT;
use crate::store_task::StoreHandle;

use super::config::FollowUpConfig;
use super::error::FollowUpTaskError;
use super::process::{
    cancel_queued_action, claim_for_run, enqueue_actions, fail_unreadable_action, finish_running,
};
use super::select::{next_wait_ms, select_eligible};
use super::system::FollowUpControl;

const TASK_DONE_CAPACITY: usize = 64;

struct InFlight {
    handle: JoinHandle<()>,
    action: QueuedAction,
}

struct ActionDone {
    action_id: String,
    outcome: Result<(), String>,
}

pub(super) async fn run_task(
    queue: ActionQueue,
    store: StoreHandle,
    command: CommandHandle,
    config: FollowUpConfig,
    control: mpsc::UnboundedReceiver<FollowUpControl>,
    shutdown: oneshot::Receiver<()>,
) -> Result<(), FollowUpTaskError> {
    let result = run_follow_up(queue, store, command, config, control, shutdown).await;
    if let Err(error) = &result {
        tracing::error!(
            component = COMPONENT,
            event = "follow_up_task_failed",
            error_tag = error.tag(),
            message = error.message()
        );
    }
    result
}

async fn run_follow_up(
    mut queue: ActionQueue,
    store: StoreHandle,
    command: CommandHandle,
    config: FollowUpConfig,
    mut control: mpsc::UnboundedReceiver<FollowUpControl>,
    shutdown: oneshot::Receiver<()>,
) -> Result<(), FollowUpTaskError> {
    let mut shutdown = Box::pin(shutdown);
    let (done_tx, mut done_rx) = mpsc::channel(TASK_DONE_CAPACITY);
    let mut inflight: HashMap<String, InFlight> = HashMap::new();
    loop {
        queue = drain_control(
            queue,
            &mut control,
            &store,
            &command,
            &config,
            &mut inflight,
        )
        .await?;
        queue = spawn_eligible(queue, &store, &command, &config, &mut inflight, &done_tx).await?;
        let now_ms = config
            .clock
            .now()
            .map_err(FollowUpTaskError::Clock)?
            .unix_millis;
        let wait_ms = next_wait_ms(&queue, now_ms);
        match wait_next_step(&mut shutdown, &mut done_rx, &mut control, wait_ms).await {
            LoopStep::Shutdown(result) => {
                abort_all(&mut inflight);
                return finish_on_shutdown(result);
            }
            LoopStep::Done(done) => {
                queue = handle_done(queue, done, &store, &command, &config, &mut inflight).await?;
            }
            LoopStep::Control(None) => {
                abort_all(&mut inflight);
                return Ok(());
            }
            LoopStep::Control(Some(message)) => {
                let current = config
                    .clock
                    .now()
                    .map_err(FollowUpTaskError::Clock)?
                    .unix_millis;
                queue = handle_control_message(
                    queue,
                    message,
                    &store,
                    &command,
                    &config,
                    current,
                    &mut inflight,
                )
                .await?;
            }
            LoopStep::Sleep => {}
        }
    }
}

enum LoopStep {
    Shutdown(Result<(), oneshot::error::RecvError>),
    Done(ActionDone),
    Control(Option<FollowUpControl>),
    Sleep,
}

async fn wait_next_step(
    shutdown: &mut std::pin::Pin<Box<oneshot::Receiver<()>>>,
    done_rx: &mut mpsc::Receiver<ActionDone>,
    control: &mut mpsc::UnboundedReceiver<FollowUpControl>,
    wait_ms: Option<i64>,
) -> LoopStep {
    tokio::select! {
        result = shutdown.as_mut() => LoopStep::Shutdown(result),
        Some(done) = done_rx.recv() => LoopStep::Done(done),
        message = control.recv() => LoopStep::Control(message),
        _ = sleep_ms(wait_ms), if wait_ms.is_some() => LoopStep::Sleep,
    }
}

async fn drain_control(
    mut queue: ActionQueue,
    control: &mut mpsc::UnboundedReceiver<FollowUpControl>,
    store: &StoreHandle,
    command: &CommandHandle,
    config: &FollowUpConfig,
    inflight: &mut HashMap<String, InFlight>,
) -> Result<ActionQueue, FollowUpTaskError> {
    while let Ok(message) = control.try_recv() {
        let now_ms = config
            .clock
            .now()
            .map_err(FollowUpTaskError::Clock)?
            .unix_millis;
        queue = handle_control_message(queue, message, store, command, config, now_ms, inflight)
            .await?;
    }
    Ok(queue)
}

async fn handle_control_message(
    queue: ActionQueue,
    message: FollowUpControl,
    store: &StoreHandle,
    command: &CommandHandle,
    config: &FollowUpConfig,
    now_ms: i64,
    inflight: &mut HashMap<String, InFlight>,
) -> Result<ActionQueue, FollowUpTaskError> {
    match message {
        #[cfg(feature = "test-support")]
        FollowUpControl::Wake => Ok(queue),
        FollowUpControl::CommittedActions { actions } => enqueue_actions(queue, &actions),
        FollowUpControl::Cancel { action_id, reason } => {
            let (next, cancelled) =
                cancel_queued_action(queue, &action_id, &reason, now_ms, store, command).await?;
            if cancelled && let Some(entry) = inflight.remove(&action_id) {
                entry.handle.abort();
                // An aborted task gives a join error. That is the expected value here.
                let _ = entry.handle.await;
                config.executor.cancel(&entry.action).await;
            }
            Ok(next)
        }
    }
}

async fn spawn_eligible(
    mut queue: ActionQueue,
    store: &StoreHandle,
    command: &CommandHandle,
    config: &FollowUpConfig,
    inflight: &mut HashMap<String, InFlight>,
    done_tx: &mpsc::Sender<ActionDone>,
) -> Result<ActionQueue, FollowUpTaskError> {
    loop {
        let now_ms = config
            .clock
            .now()
            .map_err(FollowUpTaskError::Clock)?
            .unix_millis;
        let (next_queue, candidate) = select_eligible(queue, now_ms);
        queue = next_queue;
        let Some(action) = candidate else {
            break;
        };
        if !config.executor.can_run(&action.kind) {
            queue =
                fail_unreadable_action(queue, &action.action_id, now_ms, store, command).await?;
            continue;
        }
        let (claimed_state, claimed) =
            claim_for_run(queue, &action.action_id, config, now_ms, store).await?;
        queue = claimed_state;
        let executor = config.executor.clone();
        let task_action = claimed.clone();
        let action_id = claimed.action_id.clone();
        let sender = done_tx.clone();
        let handle = tokio::spawn(async move {
            let outcome = executor.execute(&task_action).await;
            if sender
                .send(ActionDone { action_id, outcome })
                .await
                .is_err()
            {
                // The follow-up task stopped, so no receiver needs the outcome.
            }
        });
        inflight.insert(
            claimed.action_id.clone(),
            InFlight {
                handle,
                action: claimed,
            },
        );
    }
    Ok(queue)
}

async fn handle_done(
    queue: ActionQueue,
    done: ActionDone,
    store: &StoreHandle,
    command: &CommandHandle,
    config: &FollowUpConfig,
    inflight: &mut HashMap<String, InFlight>,
) -> Result<ActionQueue, FollowUpTaskError> {
    let Some(entry) = inflight.remove(&done.action_id) else {
        return Ok(queue);
    };
    drop(entry.handle);
    let still_running = queue.action(&done.action_id).is_some_and(|action| {
        action.status == raktar_messages::ActionStatus::Running
            && action.owner.as_deref() == Some(config.owner_id.as_str())
    });
    if !still_running {
        return Ok(queue);
    }
    finish_running(queue, &done.action_id, done.outcome, config, store, command).await
}

fn abort_all(inflight: &mut HashMap<String, InFlight>) {
    for (_, entry) in inflight.drain() {
        entry.handle.abort();
    }
}

fn finish_on_shutdown(
    result: Result<(), oneshot::error::RecvError>,
) -> Result<(), FollowUpTaskError> {
    if result.is_err() {
        log_shutdown_sender_dropped();
    }
    Ok(())
}

fn log_shutdown_sender_dropped() {
    tracing::debug!(
        component = COMPONENT,
        event = "follow_up_shutdown_sender_dropped",
        message = "shutdown sender dropped"
    );
}

async fn sleep_ms(wait_ms: Option<i64>) {
    let millis = wait_ms.unwrap_or_default();
    if let Ok(duration) = u64::try_from(millis) {
        tokio::time::sleep(Duration::from_millis(duration)).await;
    }
}
