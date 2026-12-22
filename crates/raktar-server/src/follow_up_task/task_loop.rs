use std::time::Duration;

use raktar_core::ActionQueue;
use tokio::sync::{mpsc, oneshot};

use crate::command_task::CommandHandle;
use crate::logging::COMPONENT;
use crate::store_task::StoreHandle;

use super::config::FollowUpConfig;
use super::error::FollowUpTaskError;
use super::process::{apply_control, process_action};
use super::select::{next_wait_ms, select_eligible};
use super::system::FollowUpControl;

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
    loop {
        queue = drain_control(queue, &mut control, &store, &command, &config).await?;
        let now = config.clock.now().map_err(FollowUpTaskError::Clock)?;
        let (next_queue, candidate) = select_eligible(queue, now.unix_millis);
        queue = next_queue;
        match candidate {
            Some(action) => {
                queue = process_action(
                    queue,
                    action,
                    &store,
                    &command,
                    &config,
                    now.unix_millis,
                    &mut control,
                )
                .await?;
            }
            None => {
                let wait_ms = next_wait_ms(&queue, now.unix_millis);
                tokio::select! {
                    result = &mut shutdown => return finish_on_shutdown(result),
                    message = control.recv() => {
                        let Some(message) = message else { return Ok(()); };
                        let current = config.clock.now().map_err(FollowUpTaskError::Clock)?.unix_millis;
                        let (next, _) =
                            apply_control(queue, message, &store, &command, current).await?;
                        queue = next;
                    }
                    _ = sleep_ms(wait_ms), if wait_ms.is_some() => {}
                }
            }
        }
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

async fn drain_control(
    mut queue: ActionQueue,
    control: &mut mpsc::UnboundedReceiver<FollowUpControl>,
    store: &StoreHandle,
    command: &CommandHandle,
    config: &FollowUpConfig,
) -> Result<ActionQueue, FollowUpTaskError> {
    while let Ok(message) = control.try_recv() {
        let now_ms = config
            .clock
            .now()
            .map_err(FollowUpTaskError::Clock)?
            .unix_millis;
        let (next, _) = apply_control(queue, message, store, command, now_ms).await?;
        queue = next;
    }
    Ok(queue)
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
