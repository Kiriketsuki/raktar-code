use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;

use raktar_core::ActionQueue;
use raktar_store::ActionRecord;

use crate::command_task::CommandHandle;
use crate::logging::COMPONENT;
use crate::store_task::StoreHandle;

use super::config::FollowUpConfig;
use super::error::FollowUpTaskError;
use super::task_loop::run_task;

pub(super) enum FollowUpControl {
    // Wake rechecks the queue after an injected test clock moves.
    #[cfg(feature = "test-support")]
    Wake,
    CommittedActions {
        actions: Vec<ActionRecord>,
    },
    Cancel {
        action_id: String,
        reason: String,
    },
}

#[derive(Clone)]
pub struct FollowUpHandle {
    control: mpsc::UnboundedSender<FollowUpControl>,
}

impl FollowUpHandle {
    #[cfg(feature = "test-support")]
    pub fn wake(&self) -> Result<(), FollowUpTaskError> {
        self.control
            .send(FollowUpControl::Wake)
            .map_err(|_| FollowUpTaskError::Closed)
    }

    pub fn enqueue_actions(&self, actions: Vec<ActionRecord>) -> Result<(), FollowUpTaskError> {
        if actions.is_empty() {
            return Ok(());
        }
        self.control
            .send(FollowUpControl::CommittedActions { actions })
            .map_err(|_| FollowUpTaskError::Closed)
    }

    pub fn cancel(&self, action_id: &str, reason: &str) -> Result<(), FollowUpTaskError> {
        self.control
            .send(FollowUpControl::Cancel {
                action_id: action_id.to_string(),
                reason: reason.to_string(),
            })
            .map_err(|_| FollowUpTaskError::Closed)
    }
}

pub struct FollowUpSystem {
    handle: FollowUpHandle,
    shutdown: Option<oneshot::Sender<()>>,
    join: Option<JoinHandle<Result<(), FollowUpTaskError>>>,
}

impl FollowUpSystem {
    pub(crate) fn spawn(
        queue: ActionQueue,
        store: StoreHandle,
        command: CommandHandle,
        config: FollowUpConfig,
    ) -> Self {
        let (control_tx, control_rx) = mpsc::unbounded_channel();
        let (shutdown_tx, shutdown_rx) = oneshot::channel();
        let join = tokio::spawn(run_task(
            queue,
            store,
            command,
            config,
            control_rx,
            shutdown_rx,
        ));
        Self {
            handle: FollowUpHandle {
                control: control_tx,
            },
            shutdown: Some(shutdown_tx),
            join: Some(join),
        }
    }

    pub fn handle(&self) -> FollowUpHandle {
        self.handle.clone()
    }

    pub async fn shutdown(&mut self) {
        if let Some(sender) = self.shutdown.take()
            && sender.send(()).is_err()
        {
            tracing::debug!(
                component = COMPONENT,
                event = "follow_up_shutdown_channel_closed",
                message = "follow-up task already stopped"
            );
        }
        if let Some(join) = self.join.take() {
            match join.await {
                Ok(Ok(())) => {}
                Ok(Err(error)) => {
                    tracing::debug!(
                        component = COMPONENT,
                        event = "follow_up_task_join_error",
                        error_tag = error.tag(),
                        message = error.message()
                    );
                }
                Err(_) => {
                    tracing::warn!(
                        component = COMPONENT,
                        event = "follow_up_task_join_failed",
                        message = "follow-up task did not exit cleanly"
                    );
                }
            }
        }
    }
}
